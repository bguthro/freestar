//! The view's state and its JSON, in the shape stock's `get_view_state` and `View` events have (observed on the unit).

use serde_json::{json, Value};

pub const MODE_STAR: &str = "star";
pub const MODE_SCENERY: &str = "scenery";
/// The planet and Moon view: a star view's frames at a short exposure.
pub const MODE_SOLAR_SYS: &str = "solar_sys";
/// The stream's port as clients see it (the redirect sends it to ours).
pub const RTSP_PORT: u16 = 4554;
/// Stock's default gain value in a star view (our sensor gain for it is `sensor_gain_for_stock(80)`).
pub const STOCK_GAIN: u32 = 80;

#[derive(Debug, Clone, PartialEq)]
enum Phase {
    Idle,
    Working { frames: u64, first_frame_ms: Option<u64> },
    Cancelled { lapse_ms: u64, ce_lapse_ms: u64, fps: f64 },
    /// The camera stopped giving frames; a new start is allowed.
    Failed { lapse_ms: u64 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    phase: Phase,
    /// Time (ms, from the caller's clock) the view started.
    started_ms: u64,
    scenery: bool,
    /// A star-style view started as `solar_sys`, and what it points at (`moon`).
    solar: bool,
    target_type: String,
    /// `rtsp_roi_index` and the exposure in ms, as a scenery view reports them.
    roi_index: u32,
    exp_ms: f64,
    manual: bool,
    /// The last autofocus of this scenery view: when it began, where its box sits, and how and when it ended.
    focus: Option<Focus>,
}

#[derive(Debug, Clone, PartialEq)]
struct Focus {
    began_ms: u64,
    centre: [u32; 2],
    end: Option<(&'static str, u64)>,
}

impl Default for View {
    fn default() -> Self {
        View { phase: Phase::Idle, started_ms: 0, scenery: false, solar: false, target_type: String::new(), roi_index: 0, exp_ms: 0.0, manual: false, focus: None }
    }
}

impl View {
    pub fn is_working(&self) -> bool {
        matches!(self.phase, Phase::Working { .. })
    }

    pub fn mode(&self) -> &'static str {
        if self.scenery {
            self.video_mode()
        } else {
            self.star_mode()
        }
    }

    /// The mode a video view (scenery, or `solar_sys`, which is the same stream with the Moon's fields) names in its events.
    fn video_mode(&self) -> &'static str {
        if self.solar {
            MODE_SOLAR_SYS
        } else {
            MODE_SCENERY
        }
    }

    /// The mode the star view names in its events.
    fn star_mode(&self) -> &'static str {
        MODE_STAR
    }

    /// A scenery view's `View` object without its state: stock's members.
    fn scenery_view(&self, state: &str, lapse_ms: u64, mode: &str) -> Value {
        let mut view = json!({"state": state, "lapse_ms": lapse_ms, "mode": mode, "cam_id": 0, "manual_exp": self.manual,
            "timelapse": {"enable": false, "delay_sec": 1.0, "src_dura_min": -1}});
        if self.solar {
            // what stock's state held after a Moon goto; `planet_correction` and `scan_planet_tip` are reported, their meaning is not known
            view["target_type"] = json!(self.target_type);
            view["planet_correction"] = json!(false);
            view["scan_planet_tip"] = json!(true);
        }
        view
    }

    fn rtsp(&self, state: &str, lapse_ms: u64) -> Value {
        json!({"state": state, "lapse_ms": lapse_ms, "roi_index": self.roi_index, "port": RTSP_PORT})
    }

    fn event(name: &str, mut body: Value, route: Value) -> Value {
        body["Event"] = json!(name);
        body["route"] = route;
        body
    }

    /// Whether the app has the exposure, which a scenery view reports.
    pub fn set_manual(&mut self, manual: bool) {
        self.manual = manual;
    }

    /// The exposure a working scenery view is using now.
    pub fn set_exposure(&mut self, exp_ms: f64) {
        self.exp_ms = exp_ms;
    }

    /// Starts a scenery view at `now_ms`; the events stock sends. `None` when a view is already working.
    pub fn start_scenery(&mut self, now_ms: u64, roi_index: u32, exp_ms: f64) -> Option<Vec<Value>> {
        if self.is_working() {
            return None;
        }
        self.phase = Phase::Working { frames: 0, first_frame_ms: None };
        (self.started_ms, self.scenery, self.solar, self.roi_index, self.exp_ms) = (now_ms, true, false, roi_index, exp_ms);
        self.manual = false;
        self.focus = None;
        let mut view = self.scenery_view("working", 0, MODE_SCENERY);
        view["exp_ms"] = json!(exp_ms);
        view["port"] = json!(4700);
        Some(vec![Self::event("View", view, json!([])), Self::event("RTSP", self.rtsp("working", 0), json!(["View"]))])
    }

    /// The zoom changed under a working scenery view: stock restarts the stream; its events.
    /// An autofocus began at `now_ms`: from now the state carries an `AutoFocus` member, which the app draws its focus box from.
    pub fn focus_start(&mut self, now_ms: u64, centre: [u32; 2]) {
        self.focus = Some(Focus { began_ms: now_ms, centre, end: None });
    }

    /// The autofocus ended (`complete`, `fail` or `cancel`); the member stays, as stock's does.
    pub fn focus_end(&mut self, now_ms: u64, state: &'static str) {
        if let Some(f) = self.focus.as_mut() {
            f.end = Some((state, now_ms.saturating_sub(f.began_ms)));
        }
    }

    pub fn roi(&self) -> u32 {
        self.roi_index
    }

    pub fn zoom(&mut self, now_ms: u64, roi_index: u32) -> Vec<Value> {
        if !(self.is_working() && self.scenery) {
            return vec![];
        }
        let lapse = now_ms.saturating_sub(self.started_ms);
        let cancel = Self::event("RTSP", self.rtsp("cancel", lapse), json!(["View"]));
        self.roi_index = roi_index;
        let mut view = self.scenery_view("working", lapse, self.video_mode());
        view["exp_ms"] = json!(self.exp_ms);
        view["port"] = json!(4700);
        vec![cancel, Self::event("View", view, json!([])), Self::event("RTSP", self.rtsp("working", 0), json!(["View"]))]
    }

    /// Starts a star view at `now_ms`; the events stock sends. `None` when one is already working.
    pub fn start(&mut self, now_ms: u64) -> Option<Vec<Value>> {
        self.start_star_style(now_ms)
    }

    /// Starts a `solar_sys` view at `now_ms`: stock's Moon view is an RTSP video like the scenery one, with the Moon's fields in its state.
    pub fn start_solar_sys(&mut self, now_ms: u64, target_type: &str, roi_index: u32, exp_ms: f64) -> Option<Vec<Value>> {
        let events = self.start_scenery(now_ms, roi_index, exp_ms)?;
        self.solar = true;
        self.target_type = target_type.to_owned();
        // the events were built before the Moon's fields were known: build them again
        let mut view = self.scenery_view("working", 0, MODE_SOLAR_SYS);
        view["exp_ms"] = json!(exp_ms);
        view["port"] = json!(4700);
        Some(vec![Self::event("View", view, json!([])), events[1].clone()])
    }

    /// Starts a star view's state at `now_ms`; the events stock sends. `None` when one is already working.
    fn start_star_style(&mut self, now_ms: u64) -> Option<Vec<Value>> {
        if self.is_working() {
            return None;
        }
        self.phase = Phase::Working { frames: 0, first_frame_ms: None };
        (self.started_ms, self.scenery, self.solar) = (now_ms, false, false);
        self.manual = false;
        Some(vec![
            json!({"Event": "View", "state": "working", "lapse_ms": 0, "mode": self.star_mode(), "cam_id": 0, "lp_filter": false, "gain": 0, "route": []}),
            json!({"Event": "ContinuousExposure", "state": "working", "lapse_ms": 0, "fps": 0.0, "route": ["View"]}),
        ])
    }

    /// A frame was sent to the hub at `now_ms`.
    pub fn frame(&mut self, now_ms: u64) {
        if let Phase::Working { frames, first_frame_ms } = &mut self.phase {
            *frames += 1;
            first_frame_ms.get_or_insert(now_ms);
        }
    }

    fn fps(frames: u64, first: Option<u64>, now_ms: u64) -> f64 {
        match first {
            Some(f) if frames > 1 && now_ms > f => (frames - 1) as f64 * 1000.0 / (now_ms - f) as f64,
            _ => 0.0,
        }
    }

    /// Stops the view at `now_ms`; the events stock sends. With none working only `View none` goes, so an app left on a live screen
    /// (the view ended by a restart or a stop it never saw) hears that it is over; that event is our guess, stock's idle stop is not recorded.
    pub fn stop(&mut self, now_ms: u64) -> Vec<Value> {
        let Phase::Working { frames, first_frame_ms } = self.phase.clone() else {
            let lapse = now_ms.saturating_sub(self.started_ms);
            return if self.scenery {
                vec![Self::event("View", self.scenery_view("cancel", lapse, "none"), json!([]))]
            } else {
                vec![json!({"Event": "View", "state": "cancel", "lapse_ms": lapse, "mode": "none", "cam_id": 0, "lp_filter": false, "gain": STOCK_GAIN, "route": []})]
            };
        };
        let lapse = now_ms.saturating_sub(self.started_ms);
        let fps = Self::fps(frames, first_frame_ms, now_ms);
        self.phase = Phase::Cancelled { lapse_ms: lapse, ce_lapse_ms: lapse, fps };
        if self.scenery {
            return vec![
                Self::event("RTSP", self.rtsp("cancel", lapse), json!(["View"])),
                Self::event("View", self.scenery_view("cancel", lapse, self.video_mode()), json!([])),
                Self::event("View", self.scenery_view("cancel", lapse, "none"), json!([])),
            ];
        }
        vec![
            json!({"Event": "ContinuousExposure", "state": "cancel", "lapse_ms": lapse, "fps": fps, "route": ["View"]}),
            json!({"Event": "View", "state": "cancel", "lapse_ms": lapse, "mode": self.star_mode(), "cam_id": 0, "lp_filter": false, "gain": STOCK_GAIN, "route": []}),
            json!({"Event": "View", "state": "cancel", "lapse_ms": lapse, "mode": "none", "cam_id": 0, "lp_filter": false, "gain": STOCK_GAIN, "route": []}),
        ]
    }

    /// The camera failed while working at `now_ms`: the events (ours; stock's failure shape is not known), or empty when not working.
    pub fn fail(&mut self, now_ms: u64) -> Vec<Value> {
        if !self.is_working() {
            return vec![];
        }
        let lapse = now_ms.saturating_sub(self.started_ms);
        self.phase = Phase::Failed { lapse_ms: lapse };
        if self.scenery {
            return [("RTSP", self.rtsp("fail", lapse), json!(["View"])), ("View", self.scenery_view("fail", lapse, self.video_mode()), json!([]))]
                .into_iter()
                .map(|(name, mut body, route)| {
                    body["error"] = json!("camera failed");
                    body["code"] = json!(207);
                    Self::event(name, body, route)
                })
                .collect();
        }
        vec![
            json!({"Event": "ContinuousExposure", "state": "fail", "error": "camera failed", "code": 207, "lapse_ms": lapse, "route": ["View"]}),
            json!({"Event": "View", "state": "fail", "error": "camera failed", "code": 207, "lapse_ms": lapse, "mode": self.star_mode(), "cam_id": 0,
                "lp_filter": false, "gain": STOCK_GAIN, "route": []}),
        ]
    }

    /// The result of `get_view_state` at `now_ms`: `{}` when no view has run.
    pub fn json(&self, now_ms: u64) -> Value {
        if self.scenery {
            let (state, lapse) = match &self.phase {
                Phase::Idle => return json!({}),
                Phase::Working { .. } => ("working", now_ms.saturating_sub(self.started_ms)),
                Phase::Failed { lapse_ms } => ("fail", *lapse_ms),
                Phase::Cancelled { lapse_ms, .. } => ("cancel", *lapse_ms),
            };
            let working = state == "working";
            let mut view = self.scenery_view(state, lapse, if working { self.video_mode() } else { "none" });
            if working {
                view["exp_ms"] = json!(self.exp_ms);
                view["port"] = json!(4700);
            }
            view["RTSP"] = self.rtsp(state, lapse);
            view["stage"] = json!("RTSP");
            if let (true, Some(f)) = (working, &self.focus) {
                let (state, lapse) = f.end.unwrap_or(("working", now_ms.saturating_sub(f.began_ms)));
                view["AutoFocus"] = json!({"state": state, "lapse_ms": lapse, "center_xy": f.centre});
            }
            return json!({"View": view});
        }
        match &self.phase {
            Phase::Idle => json!({}),
            Phase::Working { frames, first_frame_ms } => {
                let lapse = now_ms.saturating_sub(self.started_ms);
                let state = json!({"View": {"state": "working", "lapse_ms": lapse, "mode": self.star_mode(), "cam_id": 0, "lp_filter": false, "gain": STOCK_GAIN,
                    "ContinuousExposure": {"state": "working", "lapse_ms": lapse, "fps": Self::fps(*frames, *first_frame_ms, now_ms)},
                    "stage": "ContinuousExposure"}});
                state
            }
            Phase::Failed { lapse_ms } => json!({"View": {"state": "fail", "error": "camera failed", "code": 207, "lapse_ms": lapse_ms, "mode": "none",
                "cam_id": 0, "lp_filter": false, "gain": STOCK_GAIN,
                "ContinuousExposure": {"state": "fail", "error": "camera failed", "code": 207, "lapse_ms": lapse_ms}, "stage": "ContinuousExposure"}}),
            Phase::Cancelled { lapse_ms, ce_lapse_ms, fps } => json!({"View": {"state": "cancel", "lapse_ms": lapse_ms, "mode": "none", "cam_id": 0,
                "lp_filter": false, "gain": STOCK_GAIN,
                "ContinuousExposure": {"state": "cancel", "lapse_ms": ce_lapse_ms, "fps": fps}, "stage": "ContinuousExposure"}}),
        }
    }
}

#[cfg(test)]
mod tests {
    fn modes(events: &[Value]) -> Vec<String> {
        events.iter().filter(|e| e["Event"] == "View").map(|e| e["mode"].to_string().replace('"', "")).collect()
    }

    #[test]
    fn a_solar_sys_view_is_a_video_view_that_reports_its_mode_in_start_cancel_and_state() {
        let mut v = View::default();
        let start = v.start_solar_sys(0, "moon", 0, 3.0).unwrap();
        // stock's Moon view is an RTSP video (2026-12-18: `stage` RTSP, port 4554, 1080 x 1920 H.264), so it starts as a scenery view does
        assert_eq!(start.iter().map(|e| e["Event"].to_string()).collect::<Vec<_>>(), ["\"View\"", "\"RTSP\""]);
        assert_eq!(modes(&start), vec!["solar_sys"]);
        assert_eq!(v.mode(), MODE_SOLAR_SYS);
        let state = v.json(10)["View"].clone();
        assert_eq!((state["mode"].clone(), state["stage"].clone(), state["RTSP"]["state"].clone()), (json!("solar_sys"), json!("RTSP"), json!("working")));
        // stock's cancel: the stream, then the mode, then `none`
        let stop = v.stop(20);
        assert_eq!(stop.iter().map(|e| e["Event"].to_string()).collect::<Vec<_>>(), ["\"RTSP\"", "\"View\"", "\"View\""]);
        assert_eq!(modes(&stop), vec!["solar_sys", "none"]);
        let mut v = View::default();
        v.start_solar_sys(0, "moon", 0, 3.0);
        assert_eq!(modes(&v.fail(5)), vec!["solar_sys"]);
    }

    #[test]
    fn a_working_solar_sys_state_carries_the_moon_fields_stocks_has() {
        let mut v = View::default();
        let start = v.start_solar_sys(0, "moon", 0, 3.0).unwrap();
        for view in [start[0].clone(), v.json(10)["View"].clone()] {
            assert_eq!(
                (view["target_type"].clone(), view["planet_correction"].clone(), view["scan_planet_tip"].clone(), view["manual_exp"].clone(), view["exp_ms"].clone()),
                (json!("moon"), json!(false), json!(true), json!(false), json!(3.0)),
                "{view}"
            );
        }
        // a star view and a scenery view have none of them
        let mut star = View::default();
        star.start(0);
        assert!(star.json(10)["View"].get("target_type").is_none());
        let mut scenery = View::default();
        scenery.start_scenery(0, 0, 20.0);
        assert!(scenery.json(10)["View"].get("target_type").is_none());
    }

    #[test]
    fn a_scenery_state_holds_an_autofocus_block_from_the_first_focus_on_as_stocks_does() {
        let mut v = View::default();
        v.start_scenery(0, 0, 0.02);
        assert!(v.json(500)["View"].get("AutoFocus").is_none(), "none before a focus");
        v.focus_start(1000, [540, 960]);
        assert_eq!(v.json(2500)["View"]["AutoFocus"], json!({"state": "working", "lapse_ms": 1500, "center_xy": [540, 960]}));
        assert_eq!(v.json(2500)["View"]["stage"], "RTSP", "the stage stays RTSP");
        v.focus_end(3000, "complete");
        assert_eq!(v.json(9000)["View"]["AutoFocus"], json!({"state": "complete", "lapse_ms": 2000, "center_xy": [540, 960]}), "it stays, with its final lapse");
        v.stop(9500);
        v.start_scenery(10_000, 0, 0.02);
        assert!(v.json(10_500)["View"].get("AutoFocus").is_none(), "a new view has none");
    }

    #[test]
    fn a_new_solar_sys_view_starts_with_manual_exposure_off() {
        let mut v = View::default();
        v.start_solar_sys(0, "moon", 0, 3.0);
        v.set_manual(true);
        v.stop(1);
        v.start_solar_sys(2, "moon", 0, 3.0);
        assert_eq!(v.json(3)["View"]["manual_exp"], false);
    }

    #[test]
    fn a_stop_with_nothing_working_still_tells_the_app_the_view_is_none() {
        // the app stays on its live screen until it hears `View none`; a stop after the view ended another way (a restart, a direct stop) sent nothing (2026-12-20)
        for stopped in [View::default(), {
            let mut v = View::default();
            v.start_solar_sys(0, "moon", 0, 3.0);
            v.stop(1);
            v
        }] {
            let mut v = stopped;
            let e = v.stop(5);
            assert_eq!(e.len(), 1, "{e:?}");
            assert_eq!((modes(&e), e[0]["state"].clone()), (vec!["none".to_string()], json!("cancel")), "{e:?}");
        }
    }

    #[test]
    fn a_star_view_still_says_star_after_a_solar_sys_one() {
        let mut v = View::default();
        v.start_solar_sys(0, "moon", 0, 3.0);
        v.stop(1);
        assert_eq!(modes(&v.start(2).unwrap()), vec!["star"]);
        assert_eq!(v.mode(), MODE_STAR);
        assert_eq!(v.json(3)["View"]["mode"], "star");
        assert_eq!(modes(&v.stop(4)), vec!["star", "none"]);
    }

    use super::*;

    #[test]
    fn a_new_view_is_empty_json_like_stock() {
        assert_eq!(View::default().json(5), json!({}));
    }

    #[test]
    fn start_emits_the_two_working_events_and_a_second_start_is_refused() {
        let mut v = View::default();
        let ev = v.start(1000).unwrap();
        assert_eq!(ev[0]["Event"], "View");
        assert_eq!(ev[0]["state"], "working");
        assert_eq!(ev[1]["route"], json!(["View"]));
        assert!(v.start(1100).is_none());
        assert!(v.is_working());
    }

    #[test]
    fn working_json_has_stocks_shape_and_a_measured_fps() {
        let mut v = View::default();
        v.start(0);
        for t in [500, 1000, 1500, 2000, 2500] {
            v.frame(t);
        }
        let j = v.json(2600);
        assert_eq!(j["View"]["state"], "working");
        assert_eq!(j["View"]["mode"], "star");
        assert_eq!(j["View"]["lapse_ms"], 2600);
        assert_eq!(j["View"]["stage"], "ContinuousExposure");
        let fps = j["View"]["ContinuousExposure"]["fps"].as_f64().unwrap();
        assert!((fps - 2.0).abs() < 0.2, "{fps}");
    }

    #[test]
    fn a_camera_failure_ends_the_view_with_fail_events_and_allows_a_restart() {
        let mut v = View::default();
        assert!(v.fail(5).is_empty(), "nothing working, nothing to fail");
        v.start(0);
        let ev = v.fail(700);
        assert_eq!((ev.len(), ev[1]["Event"].clone(), ev[1]["state"].clone()), (2, json!("View"), json!("fail")));
        assert!(!v.is_working());
        assert_eq!(v.json(900)["View"]["state"], "fail");
        assert_eq!(modes(&v.stop(1000)), vec!["none"], "a stop after a failure only says none");
        assert!(v.start(1200).is_some());
    }

    #[test]
    fn stop_cancels_and_keeps_the_last_numbers() {
        let mut v = View::default();
        assert_eq!(modes(&v.stop(10)), vec!["none"], "nothing to stop: only none");
        v.start(0);
        v.frame(500);
        v.frame(1000);
        let ev = v.stop(1200);
        assert_eq!(ev.len(), 3);
        assert_eq!(ev[2]["mode"], "none");
        let j = v.json(9999);
        assert_eq!(j["View"]["state"], "cancel");
        assert_eq!(j["View"]["lapse_ms"], 1200);
        assert!(!v.is_working());
        assert!(v.start(2000).is_some(), "a view can start again");
    }
}
