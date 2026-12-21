// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::io::BufRead;

fn cfg() -> SimCfg {
    SimCfg { frame: Duration::ZERO, ..SimCfg::default() }
}

struct Rig {
    e: Arc<Engine>,
    r: std::io::BufReader<std::net::TcpStream>,
}

fn rig(cfg: SimCfg) -> Rig {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let c = std::net::TcpStream::connect(l.local_addr().unwrap()).unwrap();
    let (srv, _) = l.accept().unwrap();
    c.set_read_timeout(Some(Duration::from_millis(60))).unwrap();
    let hub = Hub::new();
    hub.add_for_test(srv);
    let e = Engine::new(cfg, hub);
    e.set_camera_connected(true);
    Rig { e, r: std::io::BufReader::new(c) }
}

impl Rig {
    /// Every event line available now.
    fn lines(&mut self) -> Vec<String> {
        let mut v = Vec::new();
        loop {
            let mut l = String::new();
            match self.r.read_line(&mut l) {
                Ok(n) if n > 0 => v.push(l),
                _ => return v,
            }
        }
    }
    fn names(&mut self) -> Vec<String> {
        self.lines().iter().map(|l| name(l)).collect()
    }
    /// Step the engine `n` frames and return the names of the events.
    fn steps(&mut self, n: usize) -> Vec<String> {
        for _ in 0..n {
            self.e.step();
        }
        self.names()
    }
    /// Start looping, take a frame, pick the star.
    fn selected(&mut self) {
        self.e.r#loop().unwrap();
        self.steps(1);
        self.e.find_star().unwrap();
        self.lines();
    }
}

fn name(line: &str) -> String {
    line.split("\"Event\":\"").nth(1).and_then(|r| r.split('"').next()).unwrap_or("").to_owned()
}

fn member(line: &str, key: &str) -> f64 {
    let pat = format!("\"{key}\":");
    let r = line.split(&pat).nth(1).unwrap_or_else(|| panic!("no {key} in {line}"));
    r.split([',', '}']).next().unwrap().trim_matches('"').parse().unwrap()
}

const SETTLE: SettleSpec = SettleSpec { arcsec: 3.75, time: 3.0, timeout: 60.0 };

// ---- task 1: state machine and events ----------------------------------------------------------------------------------

#[test]
fn loop_needs_the_camera_and_is_idempotent() {
    let mut r = rig(cfg());
    r.e.set_camera_connected(false);
    assert_eq!(r.e.r#loop().unwrap_err().0, 303);
    r.e.set_camera_connected(true);
    r.e.r#loop().unwrap();
    r.e.r#loop().unwrap();
    assert_eq!(r.steps(2), vec!["LoopingExposures", "LoopingExposures"]);
}

#[test]
fn guide_before_a_star_is_selected_or_without_the_camera_is_refused() {
    let r = rig(cfg());
    assert_eq!(r.e.guide(false, SETTLE).unwrap_err().0, 316);
    r.e.set_camera_connected(false);
    assert_eq!(r.e.guide(false, SETTLE).unwrap_err().0, 318);
}

#[test]
fn find_star_needs_a_frame_and_emits_star_selected_then_lock_position_set() {
    let mut r = rig(cfg());
    assert_eq!(r.e.find_star().unwrap_err().0, 316, "no frame yet");
    r.e.r#loop().unwrap();
    r.steps(1);
    let (x, y) = r.e.find_star().unwrap();
    assert_eq!(r.names(), vec!["StarSelected", "LockPositionSet"]);
    assert_eq!(r.e.lock_position(), Some((x, y)));
    r.e.deselect_star();
    assert_eq!(r.e.lock_position(), None);
}

#[test]
fn nothing_can_move_the_lock_or_find_a_star_while_calibrating_or_guiding() {
    let mut r = rig(cfg());
    r.selected();
    r.e.guide(false, SETTLE).unwrap();
    assert_eq!(r.e.find_star().unwrap_err().0, 304);
    assert_eq!(r.e.set_lock_position(1.0, 2.0).unwrap_err().0, 304);
    assert_eq!(r.e.guide(false, SETTLE).unwrap_err().0, 300, "already calibrating");
    r.steps(2 * CAL_STEPS + 1);
    assert_eq!(r.e.set_lock_position(1.0, 2.0).unwrap_err().0, 304, "guiding");
    assert_eq!(r.e.guide(false, SETTLE).unwrap_err().0, 300, "already guiding");
}

#[test]
fn dither_is_refused_unless_guiding() {
    let mut r = rig(cfg());
    assert_eq!(r.e.dither(1.0, SETTLE).unwrap_err().0, 300);
    r.selected();
    assert_eq!(r.e.dither(1.0, SETTLE).unwrap_err().0, 300, "looping only");
    r.e.guide(false, SETTLE).unwrap();
    assert_eq!(r.e.dither(1.0, SETTLE).unwrap_err().0, 300, "calibrating");
}

#[test]
fn stopping_twice_is_quiet_the_second_time_and_a_looping_stop_has_one_event() {
    let mut r = rig(cfg());
    r.selected();
    r.e.guide(false, SETTLE).unwrap();
    r.steps(2 * CAL_STEPS + 1);
    r.names();
    r.e.stop_capture();
    assert_eq!(r.names(), vec!["GuidingStopped", "LoopingExposuresStopped"]);
    r.e.stop_capture();
    assert!(r.names().is_empty());
    assert!(r.steps(3).is_empty(), "no frames once stopped");
    r.e.r#loop().unwrap();
    r.steps(1);
    r.names();
    r.e.stop_capture();
    assert_eq!(r.names(), vec!["LoopingExposuresStopped"]);
}

#[test]
fn pausing_stops_corrections_but_frames_keep_flowing_and_each_change_is_announced_once() {
    let mut r = rig(cfg());
    r.selected();
    r.e.guide(true, SETTLE).unwrap();
    r.steps(2 * CAL_STEPS + 1);
    r.names();
    r.e.set_paused(true, false);
    r.e.set_paused(true, false);
    assert!(r.e.paused());
    assert_eq!(r.steps(2), vec!["Paused", "LoopingExposures", "LoopingExposures"]);
    r.e.set_paused(false, false);
    r.e.set_paused(false, false);
    let n = r.steps(1);
    assert_eq!(n[0], "Resumed");
    assert!(n.contains(&"GuideStep".to_owned()));
}

#[test]
fn a_lost_star_while_only_selected_clears_the_lock_then_reports_the_loss() {
    let mut r = rig(SimCfg { lost: vec![2], ..cfg() });
    r.selected();
    assert_eq!(r.steps(1), vec!["LockPositionLost", "StarLost"]);
    assert_eq!(r.e.lock_position(), None);
}

#[test]
fn star_loss_while_guiding_does_not_stop_it_and_too_much_loss_is_reported_once_not_in_a_loop() {
    let lost: Vec<u64> = (10..40).collect();
    let mut r = rig(SimCfg { lost, ..cfg() });
    r.selected();
    r.e.guide(false, SETTLE).unwrap();
    r.steps(2 * CAL_STEPS + 2);
    r.names();
    let ev = r.steps(25);
    assert_eq!(ev.iter().filter(|n| *n == "StarLost").count(), 25, "one per lost frame (frames 10 to 34)");
    assert_eq!(ev.iter().filter(|n| *n == "GuideStarLostTooMuch").count(), 1, "once, then latched");
    assert!(!ev.contains(&"GuidingStopped".to_owned()));
    assert!(r.steps(8).contains(&"GuideStep".to_owned()), "guiding resumes when the star returns");
}

// ---- task 2: simulated star and calibration ---------------------------------------------------------------------------

#[test]
fn calibration_converges_on_the_simulated_response_and_hands_over_to_guiding() {
    let mut r = rig(cfg());
    r.selected();
    r.e.guide(false, SETTLE).unwrap();
    assert!(!r.e.calibrated());
    let mut ev = r.names();
    ev.extend(r.steps(2 * CAL_STEPS + 1));
    let want: Vec<&str> = std::iter::once("StartCalibration").chain(std::iter::repeat_n("Calibrating", 2 * CAL_STEPS)).chain(["CalibrationComplete", "StartGuiding", "SettleBegin"]).collect();
    assert_eq!(ev[..want.len()], want[..]);
    assert!(r.e.calibrated());
    assert!((r.e.st().rate.0 - 0.002).abs() < 1e-9 && (r.e.st().rate.1 - 0.002).abs() < 1e-9);
}

#[test]
fn calibration_fails_when_the_star_does_not_respond() {
    let mut r = rig(SimCfg { rate: (0.0, 0.0), ..cfg() });
    r.selected();
    r.e.guide(false, SETTLE).unwrap();
    let ev = r.steps(2 * CAL_STEPS);
    assert_eq!(ev.last().map(|s| s.as_str()), Some("CalibrationFailed"));
    assert!(!r.e.calibrated());
    assert!(r.e.dither(1.0, SETTLE).is_err(), "back to looping, not guiding");
}

#[test]
fn clear_and_flip_calibration() {
    let mut r = rig(cfg());
    // the imager's polar alignment sends this with nothing calibrated yet and fails on an error: a no-op that answers 0
    r.e.flip_calibration().unwrap();
    assert!(r.names().is_empty() && !r.e.calibrated());
    r.selected();
    r.e.guide(false, SETTLE).unwrap();
    r.steps(2 * CAL_STEPS + 1);
    r.names();
    r.e.stop_capture();
    r.names();
    r.e.flip_calibration().unwrap();
    assert_eq!(r.names(), vec!["CalibrationDataFlipped"]);
    assert!(r.e.st().rate.0 < 0.0);
    r.e.clear_calibration();
    assert!(!r.e.calibrated());
    // an already calibrated guide goes straight to guiding
    let mut r2 = rig(cfg());
    r2.selected();
    r2.e.guide(false, SETTLE).unwrap();
    r2.steps(2 * CAL_STEPS + 1);
    r2.e.stop_capture();
    r2.names();
    r2.e.r#loop().unwrap();
    r2.e.guide(false, SETTLE).unwrap();
    assert_eq!(r2.names(), vec!["StartGuiding", "SettleBegin"]);
    r2.e.stop_capture();
    r2.names();
    r2.e.r#loop().unwrap();
    r2.e.guide(true, SETTLE).unwrap();
    assert_eq!(r2.names(), vec!["StartCalibration"], "recalibrate forces calibration");
}

// ---- task 3: algorithms and parameters ---------------------------------------------------------------------------------

#[test]
fn each_algorithm_has_the_spec_names() {
    assert_eq!(Algo::new(Kind::Hysteresis).names(), vec!["minMove", "hysteresis", "aggression"]);
    assert_eq!(Algo::new(Kind::Lowpass).names(), vec!["slopeWeight", "minMove"]);
    assert_eq!(Algo::new(Kind::Lowpass2).names(), vec!["aggressiveness", "minMove"]);
    assert_eq!(Algo::new(Kind::ResistSwitch).names(), vec!["minMove", "fastSwitch", "aggression"]);
}

fn set(k: Kind, name: &str, v: f64) -> (Result<(), SetError>, f64) {
    let mut a = Algo::new(k);
    let r = a.set(name, v);
    (r, a.get(name).unwrap())
}

#[test]
fn out_of_range_values_apply_the_r34a_substitute_and_still_report_322() {
    use Kind::*;
    assert_eq!(set(Hysteresis, "hysteresis", 1.5), (oor_clone(), 1.0));
    assert_eq!(set(Hysteresis, "hysteresis", -0.5), (oor_clone(), 0.0));
    assert_eq!(set(Hysteresis, "hysteresis", 0.0), (Ok(()), 0.0));
    assert_eq!(set(Hysteresis, "aggression", 0.0), (oor_clone(), 0.1));
    assert_eq!(set(Hysteresis, "aggression", -1.0), (oor_clone(), 0.1));
    assert_eq!(set(Hysteresis, "aggression", 2.5), (oor_clone(), 2.0));
    assert_eq!(set(Hysteresis, "aggression", 2.0), (Ok(()), 2.0));
    assert_eq!(set(Hysteresis, "minMove", -1.0), (oor_clone(), 0.1));
    assert_eq!(set(Lowpass, "slopeWeight", -1.0), (oor_clone(), 5.0));
    assert_eq!(set(Lowpass, "minMove", -1.0), (oor_clone(), 0.2));
    assert_eq!(set(Lowpass2, "minMove", -1.0), (oor_clone(), 0.2));
    assert_eq!(set(ResistSwitch, "aggression", 1.5), (oor_clone(), 1.0));
    assert_eq!(set(ResistSwitch, "aggression", 0.0), (oor_clone(), 1.0));
    assert_eq!(set(ResistSwitch, "aggression", 1.0), (Ok(()), 1.0));
    assert_eq!(set(ResistSwitch, "minMove", 0.0), (oor_clone(), 0.1));
    assert_eq!(set(ResistSwitch, "fastSwitch", 7.0), (Ok(()), 7.0), "never rejected");
    assert_eq!(set(ResistSwitch, "fastSwitch", -7.0), (Ok(()), -7.0));
}

fn oor_clone() -> Result<(), SetError> {
    Err(SetError::OutOfRange)
}

#[test]
fn lowpass2_aggressiveness_keeps_the_live_value_and_persists_80_when_rejected() {
    let mut a = Algo::new(Kind::Lowpass2);
    a.set("aggressiveness", 55.0).unwrap();
    assert_eq!((a.get("aggressiveness"), a.persisted_aggressiveness()), (Some(55.0), 55.0));
    assert_eq!(a.set("aggressiveness", -3.0), Err(SetError::OutOfRange));
    assert_eq!((a.get("aggressiveness"), a.persisted_aggressiveness()), (Some(55.0), 80.0));
    assert_eq!(a.set("aggressiveness", 500.0), Ok(()), "no upper limit");
}

#[test]
fn an_unknown_name_is_unknown_and_changes_nothing() {
    let mut a = Algo::new(Kind::Hysteresis);
    assert_eq!(a.set("slopeWeight", 1.0), Err(SetError::Unknown));
    assert_eq!(a.get("slopeWeight"), None);
}

#[test]
fn min_move_suppresses_small_errors_and_aggression_scales_the_correction() {
    let mut a = Algo::new(Kind::Hysteresis);
    a.set("hysteresis", 0.0).unwrap();
    a.set("aggression", 0.5).unwrap();
    a.set("minMove", 0.3).unwrap();
    assert_eq!(a.correct(0.29), 0.0);
    assert!((a.correct(1.0) - 0.5).abs() < 1e-12);
    let mut r = Algo::new(Kind::ResistSwitch);
    r.set("fastSwitch", 0.0).unwrap();
    r.set("minMove", 0.2).unwrap(); // the test's own value, not the default
    assert!(r.correct(1.0) > 0.0);
    assert_eq!(r.correct(-0.3), 0.0, "a small reversal is resisted without fast switching");
    assert!(r.correct(-2.0) < 0.0, "a large one is not");
}

#[test]
fn the_engine_addresses_algorithms_by_axis_name() {
    let r = rig(cfg());
    assert_eq!(r.e.algo_names("RA").unwrap(), vec!["minMove", "hysteresis", "aggression"]);
    assert_eq!(r.e.algo_names("y").unwrap(), vec!["minMove", "fastSwitch", "aggression"]);
    assert!(r.e.algo_names("z").is_none());
    assert_eq!(r.e.algo_get("dec", "nope"), Err(Some(())));
    assert_eq!(r.e.algo_get("z", "x"), Err(None));
    assert_eq!(r.e.algo_set("ra", "aggression", 9.0), Err(Some(SetError::OutOfRange)));
    assert_eq!(r.e.algo_get("ra", "aggression"), Ok(2.0), "the substitute persisted");
}

// ---- task 4: dither and settle ------------------------------------------------------------------------------------------

fn guiding(cfg: SimCfg, settle: SettleSpec) -> Rig {
    let mut r = rig(cfg);
    r.selected();
    r.e.guide(false, settle).unwrap();
    r.steps(2 * CAL_STEPS);
    r
}

#[test]
fn guiding_pulls_the_drifting_star_back_and_settles_with_status_zero() {
    let mut r = guiding(cfg(), SETTLE);
    let mut all = Vec::new();
    for _ in 0..60 {
        r.e.step();
        all.extend(r.lines());
        if all.iter().any(|l| name(l) == "SettleDone") {
            break;
        }
    }
    let done = all.iter().find(|l| name(l) == "SettleDone").expect("settled").clone();
    assert_eq!(member(&done, "Status"), 0.0);
    assert!(!done.contains("\"Error\""));
    assert!(all.iter().any(|l| name(l) == "Settling"));
    let last_step = all.iter().rev().find(|l| name(l) == "GuideStep").unwrap();
    assert!(member(last_step, "dx").abs() < 1.0 && member(last_step, "dy").abs() < 1.0);
    assert!(last_step.contains("\"IsSettle\":"));
}

#[test]
fn settle_times_out_with_a_nonzero_status_when_the_star_never_gets_inside_the_distance() {
    let tight = SettleSpec { arcsec: 1e-9, time: 3.0, timeout: 8.0 };
    let mut r = guiding(SimCfg { drift: (0.3, 0.3), ..cfg() }, tight);
    let mut all = Vec::new();
    for _ in 0..12 {
        r.e.step();
        all.extend(r.lines());
    }
    let dones: Vec<_> = all.iter().filter(|l| name(l) == "SettleDone").collect();
    assert_eq!(dones.len(), 1, "exactly one SettleDone per settle");
    assert_eq!(member(dones[0], "Status"), 1.0);
    assert!(dones[0].contains("\"Error\":\"timeout\""));
    let begin = all.iter().position(|l| name(l) == "SettleDone").unwrap();
    assert!(all[..begin].iter().filter(|l| name(l) == "GuideStep").count() >= 7, "it waited for the timeout");
}

#[test]
fn dither_moves_the_lock_by_a_seeded_amount_then_settles_again() {
    let mut r = guiding(cfg(), SETTLE);
    for _ in 0..40 {
        r.e.step();
    }
    r.lines();
    let before = r.e.lock_position().unwrap();
    r.e.dither(-4.0, SETTLE).unwrap();
    let ev = r.lines();
    assert_eq!(ev.iter().map(|l| name(l)).collect::<Vec<_>>(), vec!["GuidingDithered", "SettleBegin"]);
    let (dx, dy) = (member(&ev[0], "dx"), member(&ev[0], "dy"));
    assert!(dx.abs() <= 4.0 && dy.abs() <= 4.0 && (dx != 0.0 || dy != 0.0), "amplitude is |amount|: {dx} {dy}");
    let after = r.e.lock_position().unwrap();
    assert!((after.0 - before.0 - dx).abs() < 1e-9 && (after.1 - before.1 - dy).abs() < 1e-9);
    let mut done = None;
    for _ in 0..80 {
        r.e.step();
        if let Some(l) = r.lines().into_iter().find(|l| name(l) == "SettleDone") {
            done = Some(l);
            break;
        }
    }
    assert_eq!(member(&done.expect("settled after the dither"), "Status"), 0.0);
}

#[test]
fn the_same_seed_gives_the_same_dither_and_a_spiral_grows() {
    let amounts = |seed| {
        let mut r = guiding(SimCfg { seed, ..cfg() }, SETTLE);
        let mut v = Vec::new();
        for _ in 0..3 {
            r.e.dither(3.0, SETTLE).unwrap();
            let l = r.lines().into_iter().find(|l| name(l) == "GuidingDithered").unwrap();
            v.push((member(&l, "dx"), member(&l, "dy")));
            r.e.st().settle = None;
        }
        v
    };
    assert_eq!(amounts(7), amounts(7));
    assert_ne!(amounts(7), amounts(8));
    let mut r = guiding(cfg(), SETTLE);
    r.e.set_dither_spiral(true);
    let mut radii = Vec::new();
    for _ in 0..6 {
        r.e.dither(4.0, SETTLE).unwrap();
        let l = r.lines().into_iter().find(|l| name(l) == "GuidingDithered").unwrap();
        radii.push((member(&l, "dx").powi(2) + member(&l, "dy").powi(2)).sqrt());
        r.e.st().settle = None;
    }
    assert!(radii[5] > radii[0], "the spiral widens: {radii:?}");
}

#[test]
fn guide_steps_carry_the_spec_member_order() {
    let mut r = guiding(cfg(), SETTLE);
    r.e.step();
    let line = r.lines().into_iter().find(|l| name(l) == "GuideStep").unwrap();
    let order = ["Frame", "Time", "Mount", "dx", "dy", "RADistanceRaw", "DECDistanceRaw", "RADistanceGuide", "DECDistanceGuide", "IsSettle", "IsDither", "StarMass", "SNR", "AvgDist"];
    let mut at = 0;
    for k in order {
        let i = line.find(&format!("\"{k}\":")).unwrap_or_else(|| panic!("{k} missing in {line}"));
        assert!(i >= at, "{k} out of order in {line}");
        at = i;
    }
}

#[test]
fn the_defaults_of_the_two_observed_algorithms_are_the_stock_ones() {
    // read from the stock guider on firmware 10.03 (docs/validation/guider-on-unit.md): RA hysteresis, Dec resist-switch
    let h = Algo::new(Kind::Hysteresis);
    assert_eq!((h.get("minMove"), h.get("hysteresis"), h.get("aggression")), (Some(0.1), Some(0.1), Some(0.7)));
    let r = Algo::new(Kind::ResistSwitch);
    assert_eq!((r.get("minMove"), r.get("fastSwitch"), r.get("aggression")), (Some(0.1), Some(1.0), Some(1.0)));
}

#[test]
fn a_number_that_is_not_finite_prints_as_zero_so_the_json_stays_valid() {
    // JSON has no NaN or infinity: `{}` would print them as text and break the reply for the whole client
    let line = |x: f64, y: f64| crate::protocol::event_value(&freestar_events::guiding::lock_position_set(x, y));
    for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(line(v, 1.0).ends_with(",\"X\":0,\"Y\":1}\r\n"), "{}", line(v, 1.0));
    }
    assert!(line(2.0, 0.25).ends_with(",\"X\":2,\"Y\":0.25}\r\n"));
}
