//! The scenery view's brightness, exposure and gain as the app sets them. Stock's gain runs 0 to 400 in tenths of a dB;
//! the sensor's steps are three of those, and stock 80 is sensor 28 (`sensor::STOCK_GAIN_TABLE`).

use super::expose::SCENERY_BRIGHTNESS;
use serde_json::{json, Value};

/// The highest gain whose black level is held (`sensor::BLACK_OK_MAX_GAIN`); stock's 400 is under it.
const MAX_GAIN: f64 = 150.0;

pub struct Controls {
    /// `ae_bri_percent`, 0 to 100.
    pub brightness: f64,
    pub manual: bool,
    /// The exposure (us) and sensor gain in use: the automatic ones, or the app's while manual.
    pub now: (u64, u32),
    /// The app's exposure or gain that the camera has not been given yet.
    pub change: bool,
}

impl Default for Controls {
    fn default() -> Controls {
        Controls { brightness: SCENERY_BRIGHTNESS, manual: false, now: super::control::SCENERY_START, change: false }
    }
}

impl Controls {
    /// Takes the app's `set_setting`; the reply's result and events, or stock's failure code.
    pub fn set(&mut self, params: &Value) -> Result<(Value, Vec<Value>), i64> {
        if let Some(percent) = params.get("ae_bri_percent").and_then(Value::as_f64) {
            self.brightness = percent.clamp(0.0, 100.0);
            return Ok((json!(0), vec![json!({"Event": "Setting", "wide_cam": false, "ae_bri_percent": self.brightness})]));
        }
        if let Some(on) = params.get("manual_exp").and_then(Value::as_bool) {
            self.manual = on;
            // turning it on answers with what is in use, for the app's sliders
            let result = if on {
                json!({"isp_exp_ms": self.now.0 as f64 / 1000.0, "isp_gain": (3 * i64::from(self.now.1) - 4).clamp(0, 400)})
            } else {
                json!(0)
            };
            return Ok((result, vec![]));
        }
        if !self.manual {
            return Err(207);
        }
        if let Some(ms) = params.get("isp_exp_ms").and_then(Value::as_f64) {
            self.now.0 = (ms * 1000.0).round().clamp(30.0, 1_000_000.0) as u64;
        } else if let Some(gain) = params.get("isp_gain").and_then(Value::as_f64) {
            self.now.1 = (28.0 + (gain - 80.0) / 3.0).round().clamp(0.0, MAX_GAIN) as u32;
        } else {
            return Err(207);
        }
        self.change = true;
        Ok((json!(0), vec![]))
    }
}
