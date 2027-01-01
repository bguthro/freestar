// SPDX-License-Identifier: GPL-3.0-or-later
//! The S50's focuser on the open `eaf` driver (`docs/specs/drivers/eaf.md`): a stepper behind GPIO channels. The driver only makes pulse
//! trains; position, direction, limits, homing and the power-down are ours. The position lives in stock's own file, `~/.ZWO/eaf.xml`, so a
//! move made here is seen by stock afterwards and the other way round (never both at once: under the hand-over stock gets no node).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const STEP: u32 = 3;
pub const DIR: u32 = 6;
pub const ENABLE: u32 = 10;
/// Travel limits, in steps (stock's imager clamps to the same).
pub const MIN_POSITION: i64 = 0;
pub const MAX_POSITION: i64 = 2600;
/// Speed mode 0: 1.5 ms per step, 50 percent duty. It needs no ramp, and is the one seen moving the unit.
pub const PERIOD_NS: u32 = 1_500_000;
/// Speed mode 2, stock's for the two homing passes.
pub const HOMING_PERIOD_NS: u32 = 500_000;
pub const DUTY: u32 = 50;
/// DIR level for moving toward higher positions; the other level moves toward lower ones.
const DIR_HIGHER: u32 = 0;

/// The driver's channels, as its ioctls give them.
pub trait Eaf {
    fn input(&mut self, channel: u32) -> Result<(), &'static str>;
    /// A channel as an output driven low.
    fn output(&mut self, channel: u32) -> Result<(), &'static str>;
    fn set_level(&mut self, channel: u32, level: u32) -> Result<(), &'static str>;
    /// A pulse train of `count` pulses (SET_PWM) after `backlash` uncounted ones, not yet started.
    fn set_pwm(&mut self, channel: u32, period_ns: u32, duty: u32, count: u32, backlash: u32) -> Result<(), &'static str>;
    fn start(&mut self, channel: u32) -> Result<(), &'static str>;
    /// Pulses still to go in the current or last train.
    fn remaining(&mut self, channel: u32) -> Result<u32, &'static str>;
    /// Stops the train; returns the counted pulses completed.
    fn stop(&mut self, channel: u32) -> Result<u32, &'static str>;
}

/// Where the position and last direction are kept.
pub trait PositionStore {
    fn load(&mut self) -> Option<i64>;
    /// Extra steps a change of direction takes up; none if unset.
    fn backlash(&mut self) -> u32 {
        0
    }
    /// The DIR level of the last move.
    fn direction(&mut self) -> Option<u32> {
        None
    }
    fn save(&mut self, position: i64, direction: u32) -> Result<(), &'static str>;
}

pub struct EafFocuser<E: Eaf, S: PositionStore> {
    eaf: E,
    store: S,
    /// How long a move may run past its own length before it is given up.
    pub slack: Duration,
    /// How long ENABLE stays asserted after the train ends (stock holds it about 0.85 s).
    pub settle: Duration,
    /// Set by another thread to end the move in progress. The owner clears it before it starts one.
    pub cancel: Arc<AtomicBool>,
    /// Set when the train of a move has ended; the hold follows.
    pub arrived: Arc<AtomicBool>,
    /// Set by another thread whose move waits: the hold ends.
    pub hurry: Arc<AtomicBool>,
    /// Holds "from to" while a train runs, so that a daemon that dies then can put the position right. Under `/run`: after a reboot the
    /// driver has forgotten the train.
    pub marker: Option<PathBuf>,
}

impl<E: Eaf, S: PositionStore> EafFocuser<E, S> {
    pub fn new(eaf: E, store: S) -> Self {
        EafFocuser { eaf, store, slack: Duration::from_secs(2), settle: Duration::from_millis(850), cancel: Arc::default(), arrived: Arc::default(), hurry: Arc::default(), marker: None }
    }

    /// Stock's stored backlash, in steps.
    pub fn backlash(&mut self) -> u32 {
        self.store.backlash()
    }

    /// The setting-up of `eaf.md`, "Open": the driver chip's control lines, with ENABLE (10) high so the motor is off. Stock does it once
    /// it opens the node; with stock locked out nobody else does.
    pub fn open(&mut self) -> Result<(), &'static str> {
        self.finish_cut_move();
        self.eaf.input(8)?;
        for channel in [2, 4, 5, 6, 7, 9, 10, 11, 12] {
            self.eaf.output(channel)?;
            self.eaf.set_level(channel, u32::from(matches!(channel, 9 | 10 | 12)))?;
        }
        Ok(())
    }

    /// A train the last run of this daemon started and never saved: stop it and keep the steps it took.
    fn finish_cut_move(&mut self) {
        let Some(marker) = &self.marker else { return };
        let Ok(text) = std::fs::read_to_string(marker) else { return };
        let mut n = text.split_whitespace().filter_map(|w| w.parse::<i64>().ok());
        if let (Some(from), Some(to)) = (n.next(), n.next()) {
            let done = (self.eaf.stop(STEP).unwrap_or(0) as i64).min((to - from).abs());
            let (at, level) = if to > from { (from + done, DIR_HIGHER) } else { (from - done, 1 - DIR_HIGHER) };
            if self.store.save(at.clamp(MIN_POSITION, MAX_POSITION), level).is_err() {
                return;
            }
        }
        let _ = std::fs::remove_file(marker);
    }

    /// Runs one train; the caller powers the stepper down afterwards whatever happened.
    fn run(&mut self, level: u32, count: u32, period_ns: u32, backlash: u32) -> Result<(), &'static str> {
        self.eaf.output(DIR)?;
        self.eaf.set_level(DIR, level)?;
        self.eaf.output(ENABLE)?;
        self.eaf.set_level(ENABLE, 0)?;
        self.eaf.set_pwm(STEP, period_ns, DUTY, count, backlash)?;
        self.eaf.start(STEP)?;
        let budget = Duration::from_nanos(period_ns as u64 * (count as u64 + backlash as u64)) + self.slack;
        let began = Instant::now();
        loop {
            if self.eaf.remaining(STEP)? == 0 {
                break;
            }
            if self.cancel.load(Ordering::SeqCst) {
                return Err("focuser stopped");
            }
            if began.elapsed() > budget {
                return Err("focuser move timed out");
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        self.arrived.store(true, Ordering::SeqCst);
        let held = Instant::now();
        while held.elapsed() < self.settle && !self.hurry.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    }

    /// Steps from `from` to `to`, saving where it got to. `at` is where the motor really is, when that is not `from` (homing).
    fn travel(&mut self, from: i64, to: i64, at: i64, period_ns: u32) -> Result<(), &'static str> {
        let higher = to > from;
        let level = if higher { DIR_HIGHER } else { 1 - DIR_HIGHER };
        let backlash = if self.store.direction().is_some_and(|last| last != level) { self.store.backlash() } else { 0 };
        if let Some(marker) = &self.marker {
            let end = (at + to - from).clamp(MIN_POSITION, MAX_POSITION);
            let _ = std::fs::write(marker, format!("{at} {end}"));
        }
        let result = self.run(level, from.abs_diff(to) as u32, period_ns, backlash);
        // Whatever happened, stop the train and power the stepper down; the steps really taken are what the position becomes.
        let done = self.eaf.stop(STEP).unwrap_or(0) as i64;
        let _ = self.eaf.set_level(ENABLE, 1);
        let reached = match &result {
            Ok(()) => to,
            Err(_) => (at + if higher { done } else { -done }).clamp(MIN_POSITION, MAX_POSITION),
        };
        // stopped before a counted step: the gears' play was not crossed, so the next move this way takes it up again
        let last = if result.is_err() && done == 0 && backlash > 0 { 1 - level } else { level };
        let saved = self.store.save(reached, last);
        if let (Some(marker), Ok(())) = (&self.marker, &saved) {
            let _ = std::fs::remove_file(marker);
        }
        result?;
        saved
    }
}

impl<E: Eaf, S: PositionStore> EafFocuser<E, S> {
    pub fn position(&mut self) -> Result<i64, &'static str> {
        self.store.load().ok_or("focuser position unknown")
    }

    pub fn move_to(&mut self, position: i64) -> Result<(), &'static str> {
        if !(MIN_POSITION..=MAX_POSITION).contains(&position) {
            return Err("focuser position outside its travel");
        }
        let from = self.position()?;
        if from == position {
            return Ok(());
        }
        self.travel(from, position, from, PERIOD_NS)
    }

    /// Finds zero against the end stop, as stock does once a boot (`eaf.md`, "Homing"): the whole travel downward twice, then back to
    /// `focus` (stock's stored focus position), or to where it was when there is none.
    pub fn home(&mut self, focus: Option<i64>) -> Result<(), &'static str> {
        let back = focus
            .filter(|p| (MIN_POSITION..=MAX_POSITION).contains(p))
            .or_else(|| self.store.load())
            .ok_or("focuser position unknown")?;
        let was = self.store.load().unwrap_or(MAX_POSITION);
        for at in [was, MIN_POSITION] {
            self.travel(MAX_POSITION, MIN_POSITION, at, HOMING_PERIOD_NS)?;
        }
        self.travel(MIN_POSITION, back.clamp(MIN_POSITION, MAX_POSITION), MIN_POSITION, PERIOD_NS)
    }
}

/// Stock's position file, `~/.ZWO/eaf.xml`: `<position ...>N</position>` and `<direction ...>D</direction>` in a `<config>`.
pub struct EafXml(pub PathBuf);

fn field<'a>(text: &'a str, tag: &str) -> Option<(usize, usize, &'a str)> {
    let open = text.find(&format!("<{tag} "))?;
    let start = open + text[open..].find('>')? + 1;
    let end = start + text[start..].find(&format!("</{tag}>"))?;
    Some((start, end, text[start..end].trim()))
}

/// Stock's factory focus position: `<factory_focal_pos>` in `~/.ZWO/ASIAIR_imager.xml`. None if absent, unreadable, or outside the travel
/// (stock itself refuses a value of zero or less).
pub fn factory_focal_pos(path: &Path) -> Option<i64> {
    let text = std::fs::read_to_string(path).ok()?;
    let v: i64 = field(&text, "factory_focal_pos")?.2.parse().ok()?;
    (v > 0 && (MIN_POSITION..=MAX_POSITION).contains(&v)).then_some(v)
}

/// Stock's stored focus position, where homing returns to: `<focal_pos>` in `~/.ZWO/ASIAIR_imager.xml`.
pub fn focal_pos(path: &Path) -> Option<i64> {
    let text = std::fs::read_to_string(path).ok()?;
    field(&text, "focal_pos")?.2.parse().ok()
}

impl PositionStore for EafXml {
    fn load(&mut self) -> Option<i64> {
        let text = std::fs::read_to_string(&self.0).ok()?;
        field(&text, "position")?.2.parse().ok().filter(|p| (MIN_POSITION..=MAX_POSITION).contains(p))
    }

    fn backlash(&mut self) -> u32 {
        std::fs::read_to_string(&self.0).ok().and_then(|t| field(&t, "backlash")?.2.parse().ok()).unwrap_or(0)
    }

    fn direction(&mut self) -> Option<u32> {
        field(&std::fs::read_to_string(&self.0).ok()?, "direction")?.2.parse().ok()
    }

    fn save(&mut self, position: i64, direction: u32) -> Result<(), &'static str> {
        let text = std::fs::read_to_string(&self.0).map_err(|_| "focuser position file unreadable")?;
        let mut out = text.clone();
        // The later field first, so the earlier one's offsets stay valid.
        let mut spans: Vec<(usize, usize, String)> = vec![];
        for (tag, value) in [("position", position.to_string()), ("direction", direction.to_string())] {
            let (a, b, _) = field(&text, tag).ok_or("focuser position file has no such field")?;
            spans.push((a, b, value));
        }
        spans.sort_by_key(|x| std::cmp::Reverse(x.0));
        for (a, b, v) in spans {
            out.replace_range(a..b, &v);
        }
        // Write beside it and rename over it, so a power cut leaves the old file or the new one, never half of one.
        let tmp = self.0.with_extension("xml.freestar");
        std::fs::write(&tmp, out).map_err(|_| "focuser position file not writable")?;
        if let Ok(meta) = std::fs::metadata(&self.0) {
            // stock runs as pi and writes this file too
            use std::os::unix::fs::MetadataExt;
            let _ = std::os::unix::fs::chown(&tmp, Some(meta.uid()), Some(meta.gid()));
            let _ = std::fs::set_permissions(&tmp, meta.permissions());
        }
        std::fs::rename(&tmp, &self.0).map_err(|_| "focuser position file not writable")
    }
}

/// The open `eaf` driver's device node.
pub struct EafDevice {
    fd: std::os::fd::OwnedFd,
}

// _IOR / _IOW numbers of docs/specs/drivers/eaf.md: magic 'E' (0x45), sizes 12 (work_mode), 20 (pwm_param), 4 (index), 8 (gpio_level).
const GET_MODE: u32 = 0x800C_4501;
const SET_MODE: u32 = 0x400C_4502;
const SET_PWM: u32 = 0x4014_4504;
const START: u32 = 0x4004_4505;
const STOP: u32 = 0x4004_4506;
const SET_LEVEL: u32 = 0x4008_4508;

impl EafDevice {
    pub fn open(path: &str) -> Result<EafDevice, &'static str> {
        use std::os::fd::OwnedFd;
        let f = std::fs::OpenOptions::new().read(true).write(true).open(path).map_err(|_| "eaf device not available")?;
        Ok(EafDevice { fd: OwnedFd::from(f) })
    }

    fn ioctl<T>(&self, request: u32, arg: &mut T) -> Result<i32, &'static str> {
        use std::os::fd::AsRawFd;
        // SAFETY: `arg` is a live, correctly sized repr(C) struct for this request, as the driver's spec lays out.
        let r = unsafe { libc::ioctl(self.fd.as_raw_fd(), request as _, arg as *mut T) };
        if r < 0 {
            Err("eaf ioctl failed")
        } else {
            Ok(r)
        }
    }
}

#[repr(C)]
struct WorkMode {
    index: u32,
    mode: u32,
    cntr: u32,
}
#[repr(C)]
struct GpioLevel {
    index: u32,
    level: u32,
}
#[repr(C)]
struct PwmParam {
    index: u32,
    period_ns: u32,
    duty: u32,
    cntr: u32,
    backlash: u32,
}

impl Eaf for EafDevice {
    fn input(&mut self, channel: u32) -> Result<(), &'static str> {
        self.ioctl(SET_MODE, &mut WorkMode { index: channel, mode: 0, cntr: 0 }).map(|_| ())
    }
    fn output(&mut self, channel: u32) -> Result<(), &'static str> {
        self.ioctl(SET_MODE, &mut WorkMode { index: channel, mode: 1, cntr: 0 }).map(|_| ())
    }
    fn set_level(&mut self, channel: u32, level: u32) -> Result<(), &'static str> {
        self.ioctl(SET_LEVEL, &mut GpioLevel { index: channel, level }).map(|_| ())
    }
    fn set_pwm(&mut self, channel: u32, period_ns: u32, duty: u32, count: u32, backlash: u32) -> Result<(), &'static str> {
        self.ioctl(SET_PWM, &mut PwmParam { index: channel, period_ns, duty, cntr: count, backlash }).map(|_| ())
    }
    fn start(&mut self, channel: u32) -> Result<(), &'static str> {
        self.ioctl(START, &mut { channel }).map(|_| ())
    }
    fn remaining(&mut self, channel: u32) -> Result<u32, &'static str> {
        let mut m = WorkMode { index: channel, mode: 0, cntr: 0 };
        self.ioctl(GET_MODE, &mut m)?;
        Ok(m.cntr)
    }
    fn stop(&mut self, channel: u32) -> Result<u32, &'static str> {
        self.ioctl(STOP, &mut { channel }).map(|n| n as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    type Log = Rc<RefCell<Vec<String>>>;
    type Saved = Rc<RefCell<Vec<(i64, u32)>>>;

    struct Fake {
        log: Log,
        /// Pulses the fake train completes before it stalls; `None` runs to the end.
        stall_at: Option<u32>,
        count: u32,
        fail_start: bool,
    }
    impl Eaf for Fake {
        fn input(&mut self, c: u32) -> Result<(), &'static str> {
            self.log.borrow_mut().push(format!("input {c}"));
            Ok(())
        }
        fn output(&mut self, c: u32) -> Result<(), &'static str> {
            self.log.borrow_mut().push(format!("output {c}"));
            Ok(())
        }
        fn set_level(&mut self, c: u32, l: u32) -> Result<(), &'static str> {
            self.log.borrow_mut().push(format!("level {c} {l}"));
            Ok(())
        }
        fn set_pwm(&mut self, c: u32, p: u32, d: u32, n: u32, backlash: u32) -> Result<(), &'static str> {
            self.count = n;
            let extra = if backlash > 0 { format!(" backlash {backlash}") } else { String::new() };
            self.log.borrow_mut().push(format!("pwm {c} {p} {d} {n}{extra}"));
            Ok(())
        }
        fn start(&mut self, c: u32) -> Result<(), &'static str> {
            self.log.borrow_mut().push(format!("start {c}"));
            if self.fail_start {
                Err("start failed")
            } else {
                Ok(())
            }
        }
        fn remaining(&mut self, _: u32) -> Result<u32, &'static str> {
            Ok(match self.stall_at {
                Some(done) => self.count - done,
                None => 0,
            })
        }
        fn stop(&mut self, c: u32) -> Result<u32, &'static str> {
            self.log.borrow_mut().push(format!("stop {c}"));
            Ok(self.stall_at.unwrap_or(if self.fail_start { 0 } else { self.count }))
        }
    }

    struct Mem {
        position: Option<i64>,
        saved: Saved,
        backlash: u32,
        direction: Option<u32>,
    }
    impl PositionStore for Mem {
        fn backlash(&mut self) -> u32 {
            self.backlash
        }
        fn direction(&mut self) -> Option<u32> {
            self.direction
        }
        fn load(&mut self) -> Option<i64> {
            self.position
        }
        fn save(&mut self, p: i64, d: u32) -> Result<(), &'static str> {
            self.position = Some(p);
            self.direction = Some(d);
            self.saved.borrow_mut().push((p, d));
            Ok(())
        }
    }

    fn rig(position: Option<i64>, stall_at: Option<u32>, fail_start: bool) -> (EafFocuser<Fake, Mem>, Log, Saved) {
        let log: Log = Rc::default();
        let saved = Rc::default();
        let mut f = EafFocuser::new(Fake { log: log.clone(), stall_at, count: 0, fail_start }, Mem { position, saved: Rc::clone(&saved), backlash: 0, direction: None });
        f.slack = Duration::ZERO;
        f.settle = Duration::ZERO;
        (f, log, saved)
    }

    #[test]
    fn a_move_up_drives_dir_low_enables_steps_and_powers_down() {
        let (mut f, log, saved) = rig(Some(1563), None, false);
        f.move_to(1663).unwrap();
        assert_eq!(*log.borrow(), ["output 6", "level 6 0", "output 10", "level 10 0", "pwm 3 1500000 50 100", "start 3", "stop 3", "level 10 1"]);
        assert_eq!(*saved.borrow(), [(1663, 0)]);
    }

    #[test]
    fn a_move_down_drives_dir_high() {
        let (mut f, log, saved) = rig(Some(1663), None, false);
        f.move_to(1563).unwrap();
        assert!(log.borrow().contains(&"level 6 1".to_string()));
        assert!(log.borrow().contains(&"pwm 3 1500000 50 100".to_string()));
        assert_eq!(*saved.borrow(), [(1563, 1)]);
    }

    #[test]
    fn a_move_to_where_it_is_touches_nothing() {
        let (mut f, log, saved) = rig(Some(1563), None, false);
        f.move_to(1563).unwrap();
        assert!(log.borrow().is_empty() && saved.borrow().is_empty());
    }

    #[test]
    fn positions_outside_the_travel_are_refused_before_anything_moves() {
        for p in [-1, 2601, 100_000] {
            let (mut f, log, _) = rig(Some(1563), None, false);
            assert_eq!(f.move_to(p), Err("focuser position outside its travel"));
            assert!(log.borrow().is_empty());
        }
        let (mut f, _, _) = rig(Some(1563), None, false);
        assert!(f.move_to(0).is_ok() && f.move_to(2600).is_ok(), "the ends of the travel are allowed");
    }

    #[test]
    fn an_unknown_position_is_never_guessed() {
        let (mut f, log, _) = rig(None, None, false);
        assert_eq!(f.position(), Err("focuser position unknown"));
        assert_eq!(f.move_to(1000), Err("focuser position unknown"));
        assert!(log.borrow().is_empty());
    }

    #[test]
    fn a_stalled_move_stops_powers_down_and_keeps_only_the_steps_taken() {
        let (mut f, log, saved) = rig(Some(1500), Some(40), false);
        assert_eq!(f.move_to(1600), Err("focuser move timed out"));
        assert_eq!(*saved.borrow(), [(1540, 0)]);
        let l = log.borrow();
        assert_eq!(&l[l.len() - 2..], ["stop 3", "level 10 1"]);
    }

    #[test]
    fn a_stalled_move_downward_keeps_the_steps_below() {
        let (mut f, _, saved) = rig(Some(1500), Some(30), false);
        assert!(f.move_to(1400).is_err());
        assert_eq!(*saved.borrow(), [(1470, 1)]);
    }

    #[test]
    fn a_move_stopped_while_still_taking_up_the_backlash_keeps_the_direction_it_came_from() {
        let (mut f, _, saved) = rig(Some(1500), Some(0), false);
        (f.store.backlash, f.store.direction) = (5, Some(0));
        assert!(f.move_to(1400).is_err());
        assert_eq!(*saved.borrow(), [(1500, 0)], "the next move down takes the backlash up again");
    }

    #[test]
    fn a_start_that_fails_still_powers_the_stepper_down_and_leaves_the_position() {
        let (mut f, log, saved) = rig(Some(1500), None, true);
        assert_eq!(f.move_to(1600), Err("start failed"));
        assert_eq!(*saved.borrow(), [(1500, 0)]);
        assert_eq!(log.borrow().last().unwrap(), "level 10 1");
    }

    fn xml(name: &str, body: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("freestar-eafxml-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("eaf.xml");
        std::fs::write(&p, body).unwrap();
        p
    }
    const STOCK: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" ?>\n<config date=\"20190214_181219\">\n    <position type=\"9\" date=\"20190214_181219\">1563</position>\n    <direction type=\"9\" date=\"20190214_181219\">1</direction>\n</config>\n";

    const IMAGER: &str = "<config>\n    <focuser date=\"20190214_181218\">\n        <focal_pos type=\"9\" date=\"x\">1500</focal_pos>\n        <factory_focal_pos type=\"9\" date=\"20240315_130303\">1563</factory_focal_pos>\n    </focuser>\n</config>\n";

    #[test]
    fn the_factory_focus_is_read_from_stocks_imager_config_and_not_confused_with_the_current_one() {
        assert_eq!(factory_focal_pos(&xml("factory", IMAGER)), Some(1563));
        assert_eq!(factory_focal_pos(&xml("nokey", "<config><focal_pos type=\"9\">1500</focal_pos></config>")), None);
        assert_eq!(factory_focal_pos(&xml("zero", &IMAGER.replace(">1563<", ">0<"))), None, "stock refuses a value of zero or less");
        assert_eq!(factory_focal_pos(&xml("big", &IMAGER.replace(">1563<", ">9999<"))), None, "outside the travel");
        assert_eq!(factory_focal_pos(Path::new("/nonexistent/freestar.xml")), None);
    }

    #[test]
    fn the_position_is_read_from_stocks_file() {
        let mut s = EafXml(xml("read", STOCK));
        assert_eq!(s.load(), Some(1563));
    }

    #[test]
    fn saving_changes_the_two_values_and_nothing_else() {
        let p = xml("save", STOCK);
        let mut s = EafXml(p.clone());
        s.save(1663, 0).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), STOCK.replace(">1563<", ">1663<").replace(">1<", ">0<"));
        assert_eq!(s.load(), Some(1663));
        s.save(7, 1).unwrap();
        assert_eq!(s.load(), Some(7), "a shorter number replaces a longer one cleanly");
        assert!(!p.with_extension("xml.freestar").exists(), "no temporary file is left");
    }

    #[test]
    fn a_missing_or_garbled_file_gives_no_position_and_is_never_written() {
        assert_eq!(EafXml(PathBuf::from("/definitely/not/here.xml")).load(), None);
        let p = xml("bad", "<config><position type=\"9\">abc</position></config>");
        assert_eq!(EafXml(p.clone()).load(), None);
        assert!(EafXml(p.clone()).save(5, 0).is_err(), "no direction field: nothing is written");
        assert!(std::fs::read_to_string(&p).unwrap().contains("abc"));
    }

    #[test]
    fn opening_sets_the_drivers_control_lines_with_the_motor_left_off() {
        let (mut f, log, _) = rig(Some(1563), None, false);
        f.open().unwrap();
        let want: Vec<String> = std::iter::once("input 8".to_string())
            .chain([(2, 0), (4, 0), (5, 0), (6, 0), (7, 0), (9, 1), (10, 1), (11, 0), (12, 1)].iter().flat_map(|(c, l)| [format!("output {c}"), format!("level {c} {l}")]))
            .collect();
        assert_eq!(*log.borrow(), want);
    }

    #[test]
    fn stocks_focus_position_is_read_from_its_imager_config() {
        let p = xml("focal", "<config>\n<factory_focal_pos type=\"9\">1563</factory_focal_pos>\n<focal_pos type=\"9\">1601</focal_pos>\n</config>\n");
        assert_eq!(focal_pos(&p), Some(1601));
        std::fs::remove_file(p).unwrap();
    }

    #[test]
    fn the_service_sees_the_stored_backlash() {
        let (mut f, ..) = rig(Some(1000), None, false);
        f.store.backlash = 7;
        assert_eq!(f.backlash(), 7);
    }

    #[test]
    fn backlash_is_added_only_when_the_direction_changes() {
        let (mut f, log, _) = rig(Some(1000), None, false);
        f.store.backlash = 20;
        f.store.direction = Some(0);
        f.move_to(1100).unwrap();
        assert!(log.borrow().contains(&"pwm 3 1500000 50 100".to_string()), "same way: {:?}", log.borrow());
        log.borrow_mut().clear();
        f.move_to(1000).unwrap();
        assert!(log.borrow().contains(&"pwm 3 1500000 50 100 backlash 20".to_string()), "turned: {:?}", log.borrow());
    }

    #[test]
    fn a_stop_ends_the_move_powers_down_and_keeps_the_steps_taken() {
        let (mut f, log, saved) = rig(Some(1000), Some(10), false);
        f.slack = Duration::from_secs(5);
        f.cancel.store(true, Ordering::SeqCst);
        assert_eq!(f.move_to(1100), Err("focuser stopped"));
        assert_eq!(log.borrow().last().unwrap(), "level 10 1");
        assert_eq!(*saved.borrow(), [(1010, 0)]);
    }

    #[test]
    fn homing_runs_the_whole_travel_down_twice_fast_then_goes_to_the_stored_focus() {
        let (mut f, log, saved) = rig(Some(1563), None, false);
        f.home(Some(1600)).unwrap();
        let trains: Vec<String> = log.borrow().iter().filter(|l| l.starts_with("level 6") || l.starts_with("pwm")).cloned().collect();
        assert_eq!(trains, ["level 6 1", "pwm 3 500000 50 2600", "level 6 1", "pwm 3 500000 50 2600", "level 6 0", "pwm 3 1500000 50 1600"]);
        assert_eq!(saved.borrow().last(), Some(&(1600, 0)));
    }

    #[test]
    fn homing_without_a_stored_focus_returns_to_where_it_was_and_is_refused_with_neither() {
        let (mut f, _, saved) = rig(Some(1563), None, false);
        f.home(None).unwrap();
        assert_eq!(saved.borrow().last(), Some(&(1563, 0)));
        let (mut f, log, saved) = rig(None, None, false);
        assert!(f.home(None).is_err());
        assert!(log.borrow().is_empty() && saved.borrow().is_empty());
    }

    #[test]
    fn homing_ignores_a_stored_focus_outside_the_travel() {
        let (mut f, _, saved) = rig(Some(1563), None, false);
        f.home(Some(9000)).unwrap();
        assert_eq!(saved.borrow().last(), Some(&(1563, 0)));
    }

    #[test]
    fn backlash_and_direction_are_read_from_stocks_file() {
        let p = std::env::temp_dir().join(format!("optics-backlash-{}.xml", std::process::id()));
        std::fs::write(&p, "<config>\n<position type=\"9\">1563</position>\n<direction type=\"9\">1</direction>\n<backlash type=\"9\">15</backlash>\n</config>\n").unwrap();
        let mut x = EafXml(p.clone());
        assert_eq!((x.backlash(), x.direction()), (15, Some(1)));
        std::fs::remove_file(p).unwrap();
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("freestar-optics-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_move_cut_short_by_the_daemon_dying_is_corrected_at_the_next_open() {
        // the kernel train outlives the process; STOP says how far it got
        let dir = scratch("unfinished");
        let marker = dir.join("moving");
        std::fs::write(&marker, "500 2600").unwrap();
        let (mut f, log, saved) = rig(Some(500), Some(1300), false);
        f.marker = Some(marker.clone());
        f.open().unwrap();
        assert_eq!(*saved.borrow(), [(1800, 0)]);
        assert!(!marker.exists());
        // stopped before ENABLE goes high: a pulse counted after that would not move the motor
        assert_eq!(log.borrow()[0], "stop 3");
    }

    #[test]
    fn a_move_leaves_no_mark_once_its_position_is_saved() {
        let dir = scratch("mark");
        let marker = dir.join("moving");
        let (mut f, _, _) = rig(Some(1563), None, false);
        f.marker = Some(marker.clone());
        f.move_to(1663).unwrap();
        assert!(!marker.exists());
    }

    #[test]
    fn a_failed_homing_pass_keeps_the_position_the_motor_really_has() {
        // nothing moved: the lens is still at 1563, not at the far end the pass assumes
        let (mut f, _, saved) = rig(Some(1563), None, true);
        assert!(f.home(Some(1563)).is_err());
        assert_eq!(saved.borrow().last(), Some(&(1563, 1)));
        let (mut f, _, saved) = rig(Some(1563), Some(1000), false);
        assert!(f.home(Some(1563)).is_err());
        assert_eq!(saved.borrow().last(), Some(&(563, 1)));
    }

    #[test]
    fn a_position_outside_the_travel_in_the_file_is_not_believed() {
        let dir = scratch("range");
        let file = dir.join("eaf.xml");
        std::fs::write(&file, "<config><position type=\"int\">9999</position></config>").unwrap();
        assert_eq!(EafXml(file).load(), None);
    }

    #[test]
    fn saving_keeps_the_files_owner_so_stock_can_still_write_it() {
        use std::os::unix::fs::MetadataExt;
        let dir = scratch("owner");
        let file = dir.join("eaf.xml");
        std::fs::write(&file, "<config><position type=\"int\">1</position><direction type=\"int\">0</direction></config>").unwrap();
        // a group of ours that is not the folder's: a new file would get the folder's
        let mut groups = [0 as libc::gid_t; 64];
        let n = unsafe { libc::getgroups(64, groups.as_mut_ptr()) };
        let folder = std::fs::metadata(&dir).unwrap().gid();
        let other = *groups[..n as usize].iter().find(|g| **g != folder).expect("a second group");
        std::os::unix::fs::chown(&file, None, Some(other)).unwrap();
        EafXml(file.clone()).save(2, 0).unwrap();
        assert_eq!(std::fs::metadata(&file).unwrap().gid(), other);
    }

    #[test]
    fn the_hold_after_a_move_ends_early_when_the_next_move_waits() {
        let (mut f, _, _) = rig(Some(1500), None, false);
        f.settle = Duration::from_secs(30);
        f.hurry.store(true, Ordering::SeqCst);
        let began = Instant::now();
        f.move_to(1600).unwrap();
        assert!(began.elapsed() < Duration::from_secs(5));
        assert!(f.arrived.load(Ordering::SeqCst));
    }
}
