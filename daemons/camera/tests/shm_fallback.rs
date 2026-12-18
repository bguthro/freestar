//! A client that asks for shared memory when the service cannot make it gets the same frames over the socket. Its own test binary:
//! it sets an environment variable the other tests must not see.

use freestar_camera::device::Device;
use freestar_camera::error::CaptureError;
use freestar_camera::frame::{FrameData, RawFrame, SENSOR_HEIGHT, SENSOR_WIDTH};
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
        Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![9; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
    }
    fn stop(&mut self) {}
}

#[test]
fn without_a_place_for_the_frames_the_stream_goes_over_the_socket() {
    std::env::set_var("FREESTAR_SHM_DIR", "/nonexistent/freestar-no-such-dir");
    let path = std::env::temp_dir().join(format!("freestar-camerad-fallback-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    let server = std::thread::spawn(move || {
        let mut open = || Ok(Fixed);
        service::serve(&listener, &mut open, &|| stop2.load(Ordering::SeqCst));
    });
    let mut s = client::Stream::open_shared(&path, 10_000, 0, Duration::from_secs(10)).unwrap();
    assert!(!s.is_shared());
    let f = s.next_frame().unwrap();
    assert!(matches!(f.data, FrameData::Owned(_)));
    assert!(f.data.iter().all(|&v| v == 9));
    drop((f, s));
    stop.store(true, Ordering::SeqCst);
    server.join().unwrap();
    std::fs::remove_file(&path).unwrap();
}
