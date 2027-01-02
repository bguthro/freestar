// SPDX-License-Identifier: GPL-3.0-or-later
//! The Seestar's right-ascension wobble in EQ mode, cancelled from the stack's own frames.
//!
//! The RA gears move the stars back and forth by tens of arcseconds with a period of two motor turns: 598 s on an S50 (2 x 144 teeth,
//! 200 steps a turn). That the wave follows the gears, and that it can be predicted and cancelled from the main camera's own frames,
//! is the work of Giovanni "iGio90" Rocca and the Seestar community (SeeBetterStar):
//! <https://github.com/iGio90/SeeBetterStar/blob/main/research/RESEARCH.md>. This is our own code on that idea; a freestar unit showed
//! about 50 arcsec at near 10 minutes on 2026-12-26 (`docs/validation/eq-night-2026-12-26.md`). Not yet run on the sky.
//!
//! The stack daemon says how far each stacked frame points from the first in RA. With what has already been corrected taken off, that
//! is the mount's own motion, which is fitted as a steady drift plus a wave of the known period (each stretch between two dithers with
//! its own offset). The fit's rate is then taken out with slow guide pulses.

use crate::mount::Mount;
use std::time::{Duration, Instant};

/// The most correction, arcsec of RA a second: an 80 arcsec wave at 598 s moves at 0.84.
const MAX_RATE: f64 = 1.2;
/// The fit looks this many periods back: the drift is not steady for longer.
const PERIODS_KEPT: f64 = 3.0;
/// A fitted wave larger than this is not the gears.
const MAX_WAVE: f64 = 150.0;

struct Frame {
    t: f64,
    /// Where the frame would have pointed with no correction, arcsec of RA.
    own: f64,
    seg: u64,
}

pub(crate) struct Wobble {
    period: f64,
    frames: Vec<Frame>,
    corrected: f64,
}

impl Wobble {
    pub(crate) fn new(period: f64) -> Wobble {
        Wobble { period, frames: Vec::new(), corrected: 0.0 }
    }

    /// A stacked frame at `t` seconds, pointing `ra` arcsec from the reference; `seg` changes whenever the mount was moved on purpose.
    pub(crate) fn frame(&mut self, t: f64, ra: f64, seg: u64) {
        self.frames.push(Frame { t, own: ra - self.corrected, seg });
        self.frames.retain(|f| t - f.t <= PERIODS_KEPT * self.period);
    }

    /// The mount was sent `arcsec` of correction.
    pub(crate) fn moved(&mut self, arcsec: f64) {
        self.corrected += arcsec;
    }

    /// The correction rate for time `t`, arcsec of RA a second; None until half a period has been seen, or if no fit makes sense.
    pub(crate) fn rate(&self, t: f64) -> Option<f64> {
        let w = std::f64::consts::TAU / self.period;
        // sums of products of (time, sine, cosine, own), each less its mean over its stretch: the stretches' offsets fall out
        let mut s = [[0.0f64; 4]; 3];
        let (mut seen, mut start) = (0.0, 0);
        while start < self.frames.len() {
            let seg = self.frames[start].seg;
            let end = start + self.frames[start..].iter().take_while(|f| f.seg == seg).count();
            let rows: Vec<[f64; 4]> = self.frames[start..end].iter().map(|f| [f.t, (w * f.t).sin(), (w * f.t).cos(), f.own]).collect();
            let mean: [f64; 4] = std::array::from_fn(|k| rows.iter().map(|r| r[k]).sum::<f64>() / rows.len() as f64);
            for r in &rows {
                let d: [f64; 4] = std::array::from_fn(|k| r[k] - mean[k]);
                for (i, row) in s.iter_mut().enumerate() {
                    for (j, v) in row.iter_mut().enumerate() {
                        *v += d[i] * d[j];
                    }
                }
            }
            seen += self.frames[end - 1].t - self.frames[start].t;
            start = end;
        }
        if seen < self.period / 2.0 {
            return None;
        }
        let [drift, sin, cos] = solve(s)?;
        let rate = -(drift + w * (sin * (w * t).cos() - cos * (w * t).sin()));
        (rate.is_finite() && sin.hypot(cos) <= MAX_WAVE).then(|| rate.clamp(-MAX_RATE, MAX_RATE))
    }
}

/// Three linear equations, the fourth column their right-hand side; None if they do not settle it.
fn solve(mut m: [[f64; 4]; 3]) -> Option<[f64; 3]> {
    for c in 0..3 {
        let p = (c..3).max_by(|&a, &b| m[a][c].abs().total_cmp(&m[b][c].abs()))?;
        m.swap(c, p);
        if m[c][c].abs() < 1e-9 {
            return None;
        }
        for r in (0..3).filter(|&r| r != c) {
            let k = m[r][c] / m[c][c];
            let pivot = m[c];
            for (v, p) in m[r].iter_mut().zip(pivot).skip(c) {
                *v -= k * p;
            }
        }
    }
    Some(std::array::from_fn(|i| m[i][3] / m[i][i]))
}

/// A correction goes out this often: small moves, since a jump in the middle of an exposure shows every star twice.
const TICK: Duration = Duration::from_secs(2);
/// The guide rate of the pulses, as a share of sidereal, and the arcsec of RA a second it gives.
const PULSE_RATE: f64 = 0.1;
const PULSE_ARCSEC_S: f64 = PULSE_RATE * 15.041;
/// Gone after this many looks without a running stack.
const GONE_LOOKS: u32 = 5;

/// A correction over one tick as a pulse: the direction, the milliseconds, and the arcsec of RA it moves. None if too small to send.
fn pulse(rate: f64) -> Option<(&'static str, u64, f64)> {
    let ms = (rate.abs() * TICK.as_secs_f64() / PULSE_ARCSEC_S * 1000.0).round() as u64;
    (ms >= 20).then(|| (if rate > 0.0 { "east" } else { "west" }, ms, (ms as f64 / 1000.0 * PULSE_ARCSEC_S).copysign(rate)))
}

/// Watches the stack and corrects, on a thread of its own, until the stack is gone or `canceled`. Only on a wedge: in alt-az the
/// motors' errors are not along RA.
pub(crate) fn watch(period: f64, mount: Mount, stack: std::path::PathBuf, canceled: impl Fn() -> bool + Send + 'static) {
    let work = move || {
        let (mut wobble, mut last, mut gone, began) = (Wobble::new(period), 0u64, 0u32, Instant::now());
        let mut told = false;
        while !canceled() && gone < GONE_LOOKS {
            std::thread::sleep(TICK);
            let state = crate::backend::call(&stack, "get_stack_state", &serde_json::json!({}), crate::backend::CALL_TIMEOUT).ok();
            let Some(s) = state.as_ref().map(|r| &r["result"]).filter(|s| s["stacking"] == true) else {
                gone += 1;
                continue;
            };
            gone = 0;
            // not while a dither moves the mount: a pulse would keep it busy
            if s["sky"]["moving"] == true {
                continue;
            }
            let now = began.elapsed().as_secs_f64();
            let stacked = s["stacked_frame"].as_u64().unwrap_or(0);
            if stacked < last {
                wobble = Wobble::new(period); // the stack started over: a new reference
            }
            if stacked != last {
                last = stacked;
                if let (Some(ra), Some(moves)) = (s["sky"]["ra"].as_f64(), s["sky"]["moves"].as_u64()) {
                    wobble.frame(now, ra, moves);
                }
            }
            let Some((direction, ms, arcsec)) = wobble.rate(now + TICK.as_secs_f64() / 2.0).and_then(pulse) else { continue };
            if canceled() || !mount.equatorial() {
                continue;
            }
            // refused while the mount does something else: nothing moved, and nothing is counted
            if mount.pulse(direction, ms, PULSE_RATE).is_ok() {
                wobble.moved(arcsec);
                if !told {
                    told = true;
                    eprintln!("freestar-front: correcting the RA wobble of this stack");
                }
            }
        }
    };
    if std::thread::Builder::new().name("front-wobble".into()).spawn(work).is_err() {
        crate::warn_once("wobble-thread", "the wobble correction could not start");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: f64 = 598.36;

    /// The mount's own motion: a wave and a slow drift.
    fn own(t: f64) -> f64 {
        50.0 * (std::f64::consts::TAU * t / P + 1.0).sin() + 0.03 * t
    }

    /// An hour of frames every 12 s, a dither every tenth, corrections every 2 s; returns the RMS of the motion left (arcsec in 12 s)
    /// from `from` seconds on.
    fn hour(correct: bool, from: f64) -> f64 {
        let mut w = Wobble::new(P);
        let (mut moved, mut offset, mut seg, mut sum, mut n, mut last) = (0.0, 0.0, 0u64, 0.0, 0, own(0.0));
        for step in 0..1800u32 {
            let t = f64::from(step) * 2.0;
            if step % 6 == 0 {
                if step % 60 == 0 {
                    seg += 1;
                    offset = f64::from(step % 420) - 200.0; // a dither jumps elsewhere
                }
                let noise = (f64::from(step) * 12.9898).sin() * 1.5;
                let now = own(t) + moved;
                w.frame(t, now + offset + noise, seg);
                if t > from {
                    sum += (now - last) * (now - last);
                    n += 1;
                }
                last = now;
            }
            if let Some(rate) = w.rate(t + 1.0).filter(|_| correct) {
                moved += rate * 2.0;
                w.moved(rate * 2.0);
            }
        }
        (sum / f64::from(n)).sqrt()
    }

    #[test]
    fn nothing_is_corrected_before_half_a_period_has_been_seen() {
        let mut w = Wobble::new(P);
        for k in 0..20 {
            w.frame(f64::from(k) * 12.0, own(f64::from(k) * 12.0), 0);
        }
        assert_eq!(w.rate(240.0), None);
    }

    #[test]
    fn the_wave_and_the_drift_are_cancelled_through_dithers_and_noise() {
        let (free, held) = (hour(false, 900.0), hour(true, 900.0));
        assert!(free > 4.0, "uncorrected: {free}");
        assert!(held < 0.8, "corrected: {held} of {free} arcsec a frame");
    }

    #[test]
    fn a_rate_is_never_faster_than_a_guide_can_follow() {
        let mut w = Wobble::new(P);
        for k in 0..60 {
            w.frame(f64::from(k) * 12.0, f64::from(k) * 120.0, 0); // 10 arcsec a second: no wobble, something else
        }
        assert!(w.rate(720.0).is_none_or(|r| r.abs() <= MAX_RATE));
    }

    #[test]
    fn the_watch_sends_pulses_against_the_drift_the_stack_reports() {
        use serde_json::{json, Value};
        use std::io::{BufRead, BufReader, Write};
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Mutex};
        // a guider on a wedge that notes its pulses, and a stack whose frames drift west at half an arcsecond a second
        let pulses = Arc::new(Mutex::new(Vec::new()));
        let seen = pulses.clone();
        let tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let guider = Mount(tcp.local_addr().unwrap(), Duration::from_secs(5));
        std::thread::spawn(move || {
            for c in tcp.incoming().flatten() {
                let mut line = String::new();
                BufReader::new(&c).read_line(&mut line).unwrap();
                let q: Value = serde_json::from_str(&line).unwrap();
                if q["method"] == "scope_pulse_guide" {
                    seen.lock().unwrap().push(q["params"].clone());
                }
                let result = if q["method"] == "scope_get_mode" { json!("eq") } else { json!(0) };
                let _ = writeln!(&c, "{}", json!({"id": q["id"], "code": 0, "result": result}));
            }
        });
        let sock = std::env::temp_dir().join(format!("fs-wobble-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&sock);
        let unix = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        std::thread::spawn(move || {
            let (began, mut n) = (Instant::now(), 0u64);
            for c in unix.incoming().flatten() {
                let mut line = String::new();
                BufReader::new(&c).read_line(&mut line).unwrap();
                n += 1;
                let sky = json!({"ra": -0.5 * began.elapsed().as_secs_f64(), "moves": 0, "moving": false});
                let _ = writeln!(&c, "{}", json!({"code": 0, "result": {"stacking": true, "stacked_frame": n, "sky": sky}}));
            }
        });
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        watch(12.0, guider, sock.clone(), move || s.load(Ordering::SeqCst));
        let end = Instant::now() + Duration::from_secs(20);
        while pulses.lock().unwrap().is_empty() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(100));
        }
        stop.store(true, Ordering::SeqCst);
        let first = pulses.lock().unwrap()[0].clone();
        // 0.5 arcsec a second over a 2 s tick, at a tenth of sidereal
        assert_eq!((first["direction"].as_str(), first["rate"].as_f64()), (Some("east"), Some(PULSE_RATE)), "{first}");
        assert!((first["ms"].as_f64().unwrap() - 665.0).abs() < 40.0, "{first}");
        let _ = std::fs::remove_file(sock);
    }
}
