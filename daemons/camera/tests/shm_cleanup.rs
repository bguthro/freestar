//! The frame file of a shared stream exists while the stream runs and is gone when it ends. Its own test binary and directory: it sets an
//! environment variable, and counts files, that other tests must not disturb.

use freestar_camera::device::Device;
use freestar_camera::error::CaptureError;
use freestar_camera::frame::{RawFrame, SENSOR_HEIGHT, SENSOR_WIDTH};
use freestar_camera::{client, service};
use std::os::unix::net::UnixListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

struct Fixed;
impl Device for Fixed {
    fn set_controls(&mut self, _: u32, _: u32) -> Result<(), CaptureError> {
        Ok(())
    }
    fn start(&mut self) -> Result<(), CaptureError> {
        Ok(())
    }
    fn next_frame(&mut self) -> Result<RawFrame, CaptureError> {
        Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![3; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
    }
    fn stop(&mut self) {}
}

#[test]
fn a_shared_stream_has_its_file_while_it_runs_and_removes_it_when_it_ends() {
    let dir = std::env::temp_dir().join(format!("freestar-shm-cleanup-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).unwrap();
    std::env::set_var("FREESTAR_SHM_DIR", &dir);
    let path = dir.join("camera.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    let server = std::thread::spawn(move || {
        let mut open = || Ok(Fixed);
        service::serve(&listener, &mut open, &|| stop2.load(Ordering::SeqCst));
    });
    let frame_files = || std::fs::read_dir(&dir).unwrap().filter_map(Result::ok).filter(|e| e.file_name().to_string_lossy().starts_with("freestar-frames-")).count();
    let mut s = client::Stream::open_shared(&path, 10_000, 0, Duration::from_secs(10)).unwrap();
    assert!(s.is_shared());
    s.next_frame().unwrap();
    assert_eq!(frame_files(), 1, "one file while the stream runs");
    drop(s);
    // the service sees the client has gone at its next frame, and ends the stream
    let t = std::time::Instant::now();
    while frame_files() > 0 {
        assert!(t.elapsed() < Duration::from_secs(10), "the frame file was never removed");
        std::thread::sleep(Duration::from_millis(20));
    }
    stop.store(true, Ordering::SeqCst);
    server.join().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}
