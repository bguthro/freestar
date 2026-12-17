//! Recording the stream's encoded pictures into an MP4.

use super::photo::{disk, RESERVE};
use super::rtp::nals;
use super::video::{AccessUnit, VideoHub};
use mp4::{AvcConfig, MediaConfig, Mp4Config, Mp4Sample, Mp4Writer, TrackConfig, TrackType};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;

/// What a finished recording holds.
#[derive(Debug, Default, PartialEq)]
pub struct Summary {
    pub frames: u64,
    pub duration_sec: f64,
    pub saved: bool,
}

/// A recording under way, written on a thread of its own so that a slow card never delays the stream.
pub struct Recording {
    stop: Arc<AtomicBool>,
    handle: std::thread::JoinHandle<Summary>,
}

impl Recording {
    /// Records `hub`'s pictures of `size` into `path`, from the next key unit on.
    pub fn start(path: PathBuf, hub: &VideoHub, size: (u32, u32)) -> Recording {
        let dir = path.parent().map(Path::to_path_buf);
        // looked at for every picture: a stack on the shared partition can fill it between two looks of a slower check
        Recording::start_with(path, hub, size, Box::new(move || dir.as_deref().and_then(disk).is_none_or(|d| d.0 >= RESERVE)))
    }

    /// As `start`, with the question of whether there is room left to write a picture given by the caller.
    pub fn start_with(path: PathBuf, hub: &VideoHub, size: (u32, u32), room: Box<dyn Fn() -> bool + Send>) -> Recording {
        let (units, stop) = (hub.subscribe(), Arc::new(AtomicBool::new(false)));
        let flag = stop.clone();
        let handle = std::thread::spawn(move || write(&path, size, &units, &flag, &*room));
        Recording { stop, handle }
    }

    /// True once the writer has given up on its own (the disk filled, the file failed, the stream went).
    pub fn ended(&self) -> bool {
        self.handle.is_finished()
    }

    pub fn finish(self) -> Summary {
        self.stop.store(true, Ordering::SeqCst);
        self.handle.join().unwrap_or_default()
    }
}

type Writer = Mp4Writer<BufWriter<std::fs::File>>;

/// The file, with its one video track, made from the first key unit.
fn open(path: &Path, size: (u32, u32), key: &AccessUnit) -> Option<Writer> {
    let parts = nals(&key.data);
    let of = |kind: u8| parts.iter().find(|n| n.first().is_some_and(|b| b & 0x1f == kind)).map(|n| n.to_vec());
    let (sps, pps) = (of(7)?, of(8)?);
    let brand = |b: &str| b.parse().ok();
    let config = Mp4Config { major_brand: brand("isom")?, minor_version: 512, compatible_brands: vec![brand("isom")?, brand("avc1")?, brand("mp41")?], timescale: 1000 };
    let mut writer = Mp4Writer::write_start(BufWriter::new(std::fs::File::create_new(path).ok()?), &config).ok()?;
    let track = TrackConfig {
        track_type: TrackType::Video,
        timescale: 1000,
        language: "und".into(),
        media_conf: MediaConfig::AvcConfig(AvcConfig { width: size.0 as u16, height: size.1 as u16, seq_param_set: sps, pic_param_set: pps }),
    };
    writer.add_track(&track).ok()?;
    Some(writer)
}

/// Appends one picture, shown for `duration` ms: each unit of the stream becomes its length and its bytes.
fn append(writer: &mut Writer, unit: &AccessUnit, start: u64, duration: u32) -> bool {
    let mut bytes = Vec::with_capacity(unit.data.len() + 8);
    for nal in nals(&unit.data).iter().filter(|n| !matches!(n.first().map(|b| b & 0x1f), Some(7..=9))) {
        bytes.extend((nal.len() as u32).to_be_bytes());
        bytes.extend_from_slice(nal);
    }
    let sample = Mp4Sample { start_time: start, duration, rendering_offset: 0, is_sync: unit.key, bytes: bytes.into() };
    writer.write_sample(1, &sample).is_ok()
}

fn write(path: &Path, size: (u32, u32), units: &Receiver<Arc<AccessUnit>>, stop: &AtomicBool, room: &dyn Fn() -> bool) -> Summary {
    let (mut writer, mut held): (Option<Writer>, Option<Arc<AccessUnit>>) = (None, None);
    let (mut frames, mut ms, mut last) = (0u64, 0u64, 100u32);
    // a picture is written when the next one says how long it lasted
    let mut ok = true;
    while ok {
        match units.recv_timeout(Duration::from_millis(50)) {
            Ok(unit) => {
                if writer.is_none() {
                    writer = open(path, size, &unit);
                    ok = writer.is_some();
                }
                if let (Some(w), Some(before)) = (writer.as_mut(), held.replace(unit.clone())) {
                    last = unit.pts_ms.saturating_sub(before.pts_ms).clamp(1, 10_000) as u32;
                    ok = append(w, &before, ms, last);
                    (frames, ms) = (frames + u64::from(ok), ms + u64::from(last));
                }
                if !room() {
                    break;
                }
            }
            // what is queued is written before a stop is obeyed
            Err(RecvTimeoutError::Timeout) if !stop.load(Ordering::SeqCst) => {}
            Err(_) => break,
        }
    }
    let Some(mut w) = writer else { return Summary::default() };
    if let Some(unit) = held.filter(|_| ok) {
        if append(&mut w, &unit, ms, last) {
            (frames, ms) = (frames + 1, ms + u64::from(last));
        }
    }
    let saved = w.write_end().is_ok() && frames > 0;
    if !saved {
        let _ = std::fs::remove_file(path);
    }
    Summary { frames, duration_sec: ms as f64 / 1000.0, saved }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::video::{AccessUnit, VideoHub};

    fn unit(key: bool, n: u8) -> AccessUnit {
        let mut data = vec![];
        if key {
            data.extend([0, 0, 0, 1, 0x67, 0x64, 0, 0x2a, 9, 0, 0, 0, 1, 0x68, 0xee, 9]);
        }
        data.extend([0, 0, 1, if key { 0x65 } else { 0x41 }, n]);
        AccessUnit { data, key, pts_ms: u64::from(n) * 100 }
    }

    fn file(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("freestar-record-{tag}-{}.mp4", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }

    fn samples(path: &Path) -> (u32, u16, u16) {
        let f = std::fs::File::open(path).unwrap();
        let len = f.metadata().unwrap().len();
        let mp4 = mp4::Mp4Reader::read_header(std::io::BufReader::new(f), len).unwrap();
        let track = mp4.tracks().values().next().unwrap();
        (track.sample_count(), track.width(), track.height())
    }

    #[test]
    fn the_file_starts_at_a_key_unit_and_holds_every_picture_after_it() {
        let (hub, path) = (VideoHub::default(), file("all"));
        let recording = Recording::start(path.clone(), &hub, (536, 960));
        hub.publish(unit(false, 1));
        for n in 2..12 {
            hub.publish(unit(n == 2, n));
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
        let summary = recording.finish();
        assert_eq!((summary.frames, summary.saved), (10, true));
        assert!((summary.duration_sec - 1.0).abs() < 0.05, "{}", summary.duration_sec);
        assert_eq!(samples(&path), (10, 536, 960));
    }

    #[test]
    fn a_disk_that_fills_between_pictures_ends_the_recording_and_keeps_the_file() {
        let (hub, path) = (VideoHub::default(), file("full"));
        let looks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = looks.clone();
        // room for three looks, as a disk being filled by a stack would give
        let recording = Recording::start_with(path.clone(), &hub, (16, 16), Box::new(move || seen.fetch_add(1, Ordering::SeqCst) < 3));
        for n in 1..12 {
            hub.publish(unit(n == 1, n));
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(recording.ended(), "the writer went on with no room");
        let summary = recording.finish();
        assert!(summary.saved && summary.frames >= 1 && summary.frames < 6, "{summary:?}");
        assert_eq!(samples(&path).0 as u64, summary.frames);
    }

    #[test]
    fn a_stream_that_ends_finishes_the_file_and_one_with_no_picture_leaves_none() {
        let (hub, path) = (VideoHub::default(), file("ended"));
        let recording = Recording::start(path.clone(), &hub, (16, 16));
        hub.publish(unit(true, 1));
        hub.clear();
        assert_eq!(recording.finish().frames, 1);
        assert_eq!(samples(&path).0, 1);
        let empty = file("empty");
        let summary = Recording::start(empty.clone(), &hub, (16, 16)).finish();
        assert_eq!((summary.frames, summary.saved), (0, false));
        assert!(!empty.exists());
    }
}
