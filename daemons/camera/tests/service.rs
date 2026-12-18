//! The camera service end to end over a real Unix socket with a fake device: two clients are answered in turn.

use freestar_camera::device::Device;
use freestar_camera::error::CaptureError;
use freestar_camera::frame::{RawFrame, SENSOR_HEIGHT, SENSOR_WIDTH};
use freestar_camera::{client, service};
use std::os::unix::net::UnixListener;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::Arc;
use std::time::Duration;

struct Fake(u16);

struct Counting(std::sync::Arc<AtomicU16>);
impl Device for Counting {
    fn set_controls(&mut self, _: u32, _: u32) -> Result<(), CaptureError> {
        Ok(())
    }
    fn start(&mut self) -> Result<(), CaptureError> {
        Ok(())
    }
    fn next_frame(&mut self) -> Result<RawFrame, CaptureError> {
        let n = self.0.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![n; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
    }
    fn stop(&mut self) {}
}
impl Device for Fake {
    fn set_controls(&mut self, _: u32, _: u32) -> Result<(), CaptureError> {
        Ok(())
    }
    fn start(&mut self) -> Result<(), CaptureError> {
        Ok(())
    }
    fn next_frame(&mut self) -> Result<RawFrame, CaptureError> {
        Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![self.0; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
    }
    fn stop(&mut self) {}
}

#[test]
fn two_clients_are_served_in_turn_then_the_socket_stops() {
    let path = std::env::temp_dir().join(format!("freestar-camerad-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let seen = Arc::new(AtomicU16::new(0));
    let (stop2, seen2) = (stop.clone(), seen.clone());
    let server = std::thread::spawn(move || {
        // Each open gives the next number, so the two clients can be told apart.
        let mut open = || Ok(Fake(seen2.fetch_add(1, Ordering::SeqCst) + 1));
        service::serve(&listener, &mut open, &|| stop2.load(Ordering::SeqCst));
    });
    let wait = Duration::from_secs(10);
    let a = client::capture(&path, 10_000, 0, 2, wait).unwrap();
    let b = client::capture(&path, 10_000, 0, 1, wait).unwrap();
    assert_eq!((a.len(), a[0].data[0]), (2, 1));
    assert_eq!((b.len(), b[0].data[0]), (1, 2));
    assert_eq!(client::capture(&path, 10_000, 241, 1, wait).unwrap_err(), CaptureError::BadGain);
    stop.store(true, Ordering::SeqCst);
    server.join().unwrap();
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn no_service_is_no_node() {
    let path = std::env::temp_dir().join("freestar-camerad-absent.sock");
    assert_eq!(client::capture(&path, 10_000, 0, 1, Duration::from_secs(1)).unwrap_err(), CaptureError::NoNode);
}

#[test]
fn a_stream_delivers_frames_until_the_client_leaves_and_then_the_next_client_is_served() {
    let path = std::env::temp_dir().join(format!("freestar-camerad-stream-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let counter = Arc::new(AtomicU16::new(0));
    let (stop2, c2) = (stop.clone(), counter.clone());
    let server = std::thread::spawn(move || {
        let mut open = || Ok(Counting(c2.clone()));
        service::serve(&listener, &mut open, &|| stop2.load(Ordering::SeqCst));
    });
    let wait = Duration::from_secs(10);
    let mut s = client::Stream::open(&path, 10_000, 0, wait).unwrap();
    let a = s.next_frame().unwrap();
    let b = s.next_frame().unwrap();
    assert_eq!(a.data[0], 2, "the first frame the device gave is dropped");
    assert!(b.data[0] > a.data[0], "frames keep coming in order");
    drop(s);
    // The stream ends when the client leaves; the next client is served.
    let frames = client::capture(&path, 10_000, 0, 1, wait).unwrap();
    assert_eq!(frames.len(), 1);
    assert_eq!(client::Stream::open(&path, 0, 0, wait).err(), Some(CaptureError::BadExposure));
    stop.store(true, Ordering::SeqCst);
    server.join().unwrap();
    std::fs::remove_file(&path).unwrap();
}

struct Dying(u16);
impl Device for Dying {
    fn set_controls(&mut self, _: u32, _: u32) -> Result<(), CaptureError> {
        Ok(())
    }
    fn start(&mut self) -> Result<(), CaptureError> {
        Ok(())
    }
    fn next_frame(&mut self) -> Result<RawFrame, CaptureError> {
        if self.0 == 0 {
            return Err(CaptureError::NoNode);
        }
        self.0 -= 1;
        Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![7; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
    }
    fn stop(&mut self) {}
}

#[test]
fn frames_and_failures_are_counted() {
    let path = std::env::temp_dir().join(format!("freestar-camerad-metrics-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let registry = freestar_telemetry::Registry::new();
    let (stop2, reg2) = (stop.clone(), registry.clone());
    let server = std::thread::spawn(move || {
        let metrics = freestar_camera::metrics::CameraMetrics::new(&reg2);
        // The device gives four frames then fails; the first is the warm-up the stream drops, so three are served.
        let mut open = || Ok(Dying(4));
        service::serve_with_metrics(&listener, &mut open, &|| stop2.load(Ordering::SeqCst), &metrics);
    });
    let mut s = client::Stream::open(&path, 10_000, 0, Duration::from_secs(10)).unwrap();
    for _ in 0..3 {
        s.next_frame().unwrap();
    }
    assert!(s.next_frame().is_err(), "the stream ends when the camera fails");
    let text = registry.render();
    assert!(text.contains("freestar_camera_frames_total{result=\"ok\"} 3\n"), "{text}");
    assert!(text.contains("freestar_camera_frames_total{result=\"failed\"} 1\n"), "{text}");
    assert!(text.contains("freestar_camera_capture_seconds_count 3\n"), "{text}");
    stop.store(true, Ordering::SeqCst);
    server.join().unwrap();
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn a_latest_stream_hands_over_newer_and_newer_frames_takes_controls_and_lets_the_service_go_when_dropped() {
    let path = std::env::temp_dir().join(format!("freestar-camerad-latest-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let counter = Arc::new(AtomicU16::new(0));
    let (stop2, c2) = (stop.clone(), counter.clone());
    let server = std::thread::spawn(move || {
        let mut open = || Ok(Counting(c2.clone()));
        service::serve(&listener, &mut open, &|| stop2.load(Ordering::SeqCst));
    });
    let wait = Duration::from_secs(10);
    let mut latest = client::Latest::new(client::Stream::open(&path, 10_000, 0, wait).unwrap()).unwrap();
    let a = latest.next_frame().unwrap();
    // a slow consumer skips the frames in between and gets the newest, never an older one than it had
    std::thread::sleep(Duration::from_millis(300));
    let b = latest.next_frame().unwrap();
    let c = latest.next_frame().unwrap();
    assert!(b.data[0] > a.data[0] && c.data[0] > b.data[0], "{} {} {}", a.data[0], b.data[0], c.data[0]);
    assert!(b.data[0] > a.data[0] + 1, "the frames made while it slept were skipped");
    latest.set(20_000, 5).unwrap();
    latest.set_period(30_000).unwrap();
    assert!(latest.next_frame().is_ok());
    drop(latest);
    // dropping it ended the stream: the next client is served
    assert_eq!(client::capture(&path, 10_000, 0, 1, wait).unwrap().len(), 1);
    stop.store(true, Ordering::SeqCst);
    server.join().unwrap();
    std::fs::remove_file(&path).unwrap();
}

/// A service with the counting device on a private socket; frame n holds the value n.
fn counting_service(name: &str) -> (std::path::PathBuf, Arc<AtomicBool>, std::thread::JoinHandle<()>) {
    let path = std::env::temp_dir().join(format!("freestar-camerad-{name}-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let counter = Arc::new(AtomicU16::new(0));
    let (stop2, c2) = (stop.clone(), counter);
    let server = std::thread::spawn(move || {
        let mut open = || Ok(Counting(c2.clone()));
        service::serve(&listener, &mut open, &|| stop2.load(Ordering::SeqCst));
    });
    (path, stop, server)
}

#[test]
fn a_shared_stream_gives_frames_in_place_and_keeps_a_held_frame_as_it_was() {
    let (path, stop, server) = counting_service("shared");
    let wait = Duration::from_secs(10);
    let mut s = client::Stream::open_shared(&path, 10_000, 0, wait).unwrap();
    assert!(s.is_shared(), "the service offered shared memory");
    let held = s.next_frame().unwrap();
    assert!(matches!(held.data, freestar_camera::frame::FrameData::Shared(_)));
    let first = held.data[0];
    assert_eq!(first, 2, "the first frame the device gave is dropped");
    assert!(held.data.iter().all(|&v| v == first), "the whole frame is the one value");
    // many more frames come and go while one is held: its place is not reused
    let mut last = first;
    for _ in 0..12 {
        let f = s.next_frame().unwrap();
        assert!(f.data[0] > last, "frames keep coming in order");
        last = f.data[0];
    }
    assert!(held.data.iter().all(|&v| v == first), "a held frame is not overwritten");
    drop(held);
    assert!(s.next_frame().is_ok());
    drop(s);
    stop.store(true, Ordering::SeqCst);
    server.join().unwrap();
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn with_every_place_held_the_service_skips_frames_and_goes_on_when_one_is_given_back() {
    let (path, stop, server) = counting_service("full");
    let wait = Duration::from_secs(10);
    let mut s = client::Stream::open_shared(&path, 10_000, 0, wait).unwrap();
    let mut held: Vec<_> = (0..freestar_camera::shm::SLOTS).map(|_| s.next_frame().unwrap()).collect();
    let values: Vec<u16> = held.iter().map(|f| f.data[0]).collect();
    std::thread::sleep(Duration::from_millis(300));
    let released = held.remove(1);
    let (released_value, newest) = (released.data[0], *values.iter().max().unwrap());
    drop(released);
    let next = s.next_frame().unwrap();
    assert!(next.data[0] > newest, "the frame after the wait is a new one ({} after {released_value}, newest held {newest})", next.data[0]);
    for (f, v) in held.iter().zip(values.iter().enumerate().filter(|(i, _)| *i != 1).map(|(_, v)| v)) {
        assert!(f.data.iter().all(|x| x == v), "the frames still held are as they were");
    }
    drop((held, next, s));
    stop.store(true, Ordering::SeqCst);
    server.join().unwrap();
    std::fs::remove_file(&path).unwrap();
}
