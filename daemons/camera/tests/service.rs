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
impl Device for Fake {
    fn set_controls(&mut self, _: u32, _: u32) -> Result<(), CaptureError> {
        Ok(())
    }
    fn start(&mut self) -> Result<(), CaptureError> {
        Ok(())
    }
    fn next_frame(&mut self) -> Result<RawFrame, CaptureError> {
        Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![self.0; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize] })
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
