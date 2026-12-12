//! The metrics `freestar-camerad` keeps for its frame stream (names in `docs/superpowers/specs/2026-12-12-telemetry-design.md`).

use freestar_telemetry::{Counter, Gauge, Histogram, Registry};
use std::time::{Duration, Instant};

static SECONDS: [f64; 13] = [0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 30.0, 60.0, 120.0, 600.0];

pub struct CameraMetrics {
    ok: Counter,
    failed: Counter,
    capture: Histogram,
    soc: Gauge,
    soc_read: std::sync::Mutex<Option<Instant>>,
}

impl CameraMetrics {
    pub fn new(r: &Registry) -> CameraMetrics {
        const HELP: &str = "Frames from the sensor stream, by result.";
        CameraMetrics {
            ok: r.counter("freestar_camera_frames_total", HELP, &[("result", "ok")]),
            failed: r.counter("freestar_camera_frames_total", HELP, &[("result", "failed")]),
            capture: r.histogram("freestar_camera_capture_seconds", "Seconds to get one frame from the sensor.", &[], &SECONDS),
            soc: r.gauge("freestar_soc_temperature_celsius", "SoC temperature.", &[]),
            soc_read: std::sync::Mutex::new(None),
        }
    }

    pub fn frame(&self, took: Duration) {
        self.ok.inc();
        self.capture.observe(took.as_secs_f64());
        self.read_soc();
    }

    pub fn failed(&self) {
        self.failed.inc();
    }

    /// The SoC thermal zone, read at most every 10 s.
    fn read_soc(&self) {
        let mut last = self.soc_read.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|t| t.elapsed() < Duration::from_secs(10)) {
            return;
        }
        *last = Some(Instant::now());
        if let Some(c) = std::fs::read_to_string("/sys/class/thermal/thermal_zone0/temp").ok().and_then(|t| t.trim().parse::<f64>().ok()) {
            self.soc.set(c / 1000.0);
        }
    }
}
