// SPDX-License-Identifier: GPL-3.0-or-later
//! The guiding workflow over a real 4400 connection with the imager's own request shapes
//! (docs/validation/guider-imager-requests.md): the spec's typical sequence (guiding.md) end to end, with the simulated star.
use freestar_guider::guiding::{Engine, SimCfg};
use freestar_guider::methods::Guider;
use freestar_guider::mount::Mount;
use freestar_guider::server::{bind, spawn, Hub, Options};
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Client {
    w: TcpStream,
    r: BufReader<TcpStream>,
    seen: Vec<String>,
    _srv: freestar_guider::server::Running,
}

fn client() -> Client {
    let hub = Hub::new();
    let engine = Engine::new(SimCfg { frame: Duration::from_millis(4), ..SimCfg::default() }, hub.clone());
    let guider = Arc::new(Guider::new(Arc::new(Mount::new(None)), "Seestar S50").with_engine(engine));
    let srv = spawn(bind("127.0.0.1:0").unwrap(), guider, hub, Options::default()).unwrap();
    let s = TcpStream::connect(srv.addr).unwrap();
    s.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
    Client { r: BufReader::new(s.try_clone().unwrap()), w: s, seen: Vec::new(), _srv: srv }
}

fn name(l: &str) -> String {
    serde_json::from_str::<Value>(l).ok().and_then(|v| v.get("Event").and_then(|e| e.as_str()).map(str::to_owned)).unwrap_or_default()
}

impl Client {
    /// Send a request and return its reply, recording the events that arrive meanwhile.
    fn call(&mut self, req: &str) -> Value {
        self.w.write_all(format!("{req}\n").as_bytes()).unwrap();
        let id = serde_json::from_str::<Value>(req).unwrap()["id"].clone();
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(10) {
            let mut l = String::new();
            if self.r.read_line(&mut l).unwrap_or(0) == 0 {
                continue;
            }
            let v: Value = serde_json::from_str(l.trim()).unwrap();
            if v.get("id") == Some(&id) && v.get("jsonrpc").is_some() {
                return v;
            }
            self.seen.push(l.trim().to_owned());
        }
        panic!("no reply to {req}");
    }

    /// Keep reading until an event of this name (with `pred` true) arrives; returns its line.
    fn until(&mut self, ev: &str, pred: impl Fn(&Value) -> bool) -> Value {
        let t = Instant::now();
        let mut next = 0;
        while t.elapsed() < Duration::from_secs(20) {
            while next < self.seen.len() {
                let l = self.seen[next].clone();
                next += 1;
                if name(&l) == ev {
                    let v: Value = serde_json::from_str(&l).unwrap();
                    if pred(&v) {
                        return v;
                    }
                }
            }
            let mut l = String::new();
            if self.r.read_line(&mut l).unwrap_or(0) > 0 {
                self.seen.push(l.trim().to_owned());
            }
        }
        panic!("no {ev}; saw {:?}", self.seen.iter().map(|l| name(l)).collect::<Vec<_>>());
    }

    fn index_of(&self, ev: &str) -> usize {
        self.seen.iter().position(|l| name(l) == ev).unwrap_or_else(|| panic!("no {ev} seen"))
    }
}

#[test]
fn the_typical_sequence_runs_end_to_end_with_the_imagers_request_shapes() {
    let mut c = client();
    assert_eq!(c.call(r#"{"method":"loop","id":1}"#)["code"], 303, "no camera yet");
    assert_eq!(c.call(r#"{"method":"set_all_connected","params":[true],"id":2}"#)["result"], 0);
    assert_eq!(c.call(r#"{"method":"loop","id":124}"#)["result"], 0);
    c.until("LoopingExposures", |_| true);
    let star = c.call(r#"{"method":"find_star","id":1413}"#);
    assert_eq!(star["result"].as_array().unwrap().len(), 2);
    c.until("LockPositionSet", |_| true);
    // the imager's guide template puts the settle object first
    assert_eq!(c.call(r#"{"method": "guide", "params": [{"pixels": 5, "time": 2, "timeout": 200}, false], "id": 134}"#)["result"], 0);
    let done = c.until("SettleDone", |_| true);
    assert_eq!(done["Status"], 0);
    let order = ["StartCalibration", "Calibrating", "CalibrationComplete", "StartGuiding", "SettleBegin", "Settling", "SettleDone"];
    let idx: Vec<usize> = order.iter().map(|e| c.index_of(e)).collect();
    assert!(idx.windows(2).all(|w| w[0] < w[1]), "typical sequence order: {idx:?}");
    c.until("GuideStep", |_| true);
    // the imager's dither template: [amount, settle]
    assert_eq!(c.call(r#"{"method": "dither", "params": [3, {"pixels": 5, "time": 2, "timeout": 200}], "id": 155}"#)["result"], 0);
    c.until("GuidingDithered", |_| true);
    let after = c.until("SettleDone", |_| true);
    assert!(after["Status"].is_number());
    assert_eq!(c.call(r#"{"method":"stop_capture","id":9}"#)["result"], 0);
    c.until("GuidingStopped", |_| true);
    c.until("LoopingExposuresStopped", |_| true);
    assert_eq!(c.call(r#"{"method":"dither","params":[3,{"pixels":5,"time":2,"timeout":9}],"id":10}"#)["code"], 300, "not guiding after the stop");
}

#[test]
fn guide_and_dither_validate_their_parameters_before_touching_the_engine() {
    let mut c = client();
    c.call(r#"{"method":"set_all_connected","params":[true],"id":2}"#);
    assert_eq!(c.call(r#"{"method":"guide","params":{"settle":{"pixels":1,"time":1}},"id":3}"#)["code"], 102, "all three settle members are required");
    assert_eq!(c.call(r#"{"method":"guide","params":{"recalibrate":"yes","settle":{"pixels":1,"time":1,"timeout":1}},"id":4}"#)["code"], 106);
    assert_eq!(c.call(r#"{"method":"guide","params":{"recalibrate":true},"id":5}"#)["code"], 107, "settle is required");
    assert_eq!(c.call(r#"{"method":"guide","params":{"settle":{"pixels":1,"time":1,"timeout":1}},"id":6}"#)["code"], 316, "no star selected");
    assert_eq!(c.call(r#"{"method":"dither","params":{"settle":{"pixels":1,"time":1,"timeout":1}},"id":7}"#)["code"], 108);
    assert_eq!(c.call(r#"{"method":"dither","params":[1,"x"],"id":8}"#)["code"], 107);
    assert_eq!(c.call(r#"{"method":"set_algo_param","params":{"axis":"ra","name":"aggression","value":9},"id":9}"#)["code"], 322);
    assert_eq!(c.call(r#"{"method":"get_algo_param","params":{"axis":"ra","name":"aggression"},"id":10}"#)["result"], 2.0);
    assert_eq!(c.call(r#"{"method":"get_algo_param","params":{"axis":"ra","name":"zzz"},"id":11}"#)["code"], 323);
    assert_eq!(c.call(r#"{"method":"clear_calibration","params":["sky"],"id":12}"#)["code"], 109);
    assert_eq!(c.call(r#"{"method":"set_paused","params":{"paused":true,"type":3},"id":13}"#)["code"], 105);
    assert_eq!(c.call(r#"{"method":"set_paused","params":{"type":"full"},"id":14}"#)["code"], 106);
    assert_eq!(c.call(r#"{"method":"get_paused","id":15}"#)["result"], false);
    assert_eq!(c.call(r#"{"method":"get_calibrated","id":16}"#)["result"], false);
    assert_eq!(c.call(r#"{"method":"flip_calibration","id":17}"#)["code"], 0); // nothing calibrated: a no-op that succeeds
}
