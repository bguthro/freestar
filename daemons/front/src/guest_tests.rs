use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
struct Peer {
    got: Mutex<Vec<Value>>,
    kicked: AtomicBool,
}

impl Listener for Peer {
    fn deliver(&self, line: &str) -> bool {
        self.got.lock().unwrap().push(serde_json::from_str(line).unwrap());
        true
    }
    fn kick(&self) {
        self.kicked.store(true, Ordering::SeqCst);
    }
}

const PHONE: &str = "192.0.2.10";
const TABLET: &str = "192.0.2.11";

fn roster(name: &str) -> Roster {
    let flag = std::env::temp_dir().join(format!("fs-guest-{name}-{}", std::process::id()));
    let _ = std::fs::remove_file(&flag);
    let fence = flag.with_extension("fence");
    let _ = std::fs::remove_file(&fence);
    Roster::new(flag, fence, false)
}

fn join(r: &Roster, no: u64, ip: &str) -> Arc<Peer> {
    let p = Arc::new(Peer::default());
    let l: Arc<dyn Listener> = p.clone();
    r.join(no, ip.parse().unwrap(), Arc::downgrade(&l));
    p
}

fn send(r: &Roster, no: u64, method: &str, params: Value) -> Verdict {
    r.request(no, &json!({"id": 7, "method": method, "params": params}).to_string())
}

impl Verdict {
    /// A batch's refusal, as its first element's reply.
    fn first_of_batch(self) -> Verdict {
        let Verdict::Reply(line) = self else { panic!("not answered: {self:?}") };
        Verdict::Reply(serde_json::from_str::<Value>(&line).unwrap()[0].to_string())
    }
}

fn code(v: Verdict) -> i64 {
    let Verdict::Reply(line) = v else { panic!("not answered: {v:?}") };
    serde_json::from_str::<Value>(&line).unwrap()["code"].as_i64().unwrap()
}

fn set(r: &Roster, no: u64, params: Value) -> i64 {
    code(send(r, no, "set_setting", params))
}

fn role(p: &Peer) -> (bool, i64) {
    let got = p.got.lock().unwrap();
    let e = got.iter().rev().find(|e| e["Event"] == "Client").expect("a Client event");
    (e["is_master"].as_bool().unwrap(), e["master_index"].as_i64().unwrap())
}

#[test]
fn with_guest_mode_off_requests_pass_and_there_is_no_master_to_claim() {
    let r = roster("off");
    join(&r, 1, PHONE);
    assert_eq!(send(&r, 1, "scope_park", json!({})), Verdict::Pass);
    assert_eq!(send(&r, 1, "set_setting", json!({"lang": "en"})), Verdict::Pass);
    assert_eq!(set(&r, 1, json!({"master_cli": true})), 210);
    assert_eq!(set(&r, 1, json!({"cli_name": "Phone", "cli_uuid": "a"})), 0, "identity is kept, not sent on to stock");
    assert_eq!(set(&r, 1, json!({"guest_mode": false})), 207, "the current value again");
}

#[test]
fn the_client_that_turns_guest_mode_on_is_master_and_a_guest_gets_five_methods() {
    let r = roster("on");
    let phone = join(&r, 1, PHONE);
    let tablet = join(&r, 2, TABLET);
    assert_eq!(set(&r, 1, json!({"guest_mode": true})), 0);
    assert!(r.on());
    assert_eq!((role(&phone), role(&tablet)), ((true, 0), (false, 0)));
    assert_eq!(send(&r, 1, "scope_park", json!({})), Verdict::Pass);
    for m in ["get_device_state", "iscope_get_app_state", "test_connection"] {
        assert_eq!(send(&r, 2, m, json!({})), Verdict::Forward(json!({"id": 7, "method": m, "params": {}}).to_string()), "{m}");
    }
    for m in ["scope_park", "get_setting", "iscope_start_view", "pi_shutdown"] {
        assert_eq!(code(send(&r, 2, m, json!({}))), 103, "{m}");
    }
    assert_eq!(code(r.request(2, r#"[{"id":1,"method":"test_connection"},{"id":2,"method":"scope_park"}]"#).first_of_batch()), 103);
    assert_eq!(set(&r, 2, json!({"guest_mode": false})), 109);
    assert_eq!(set(&r, 2, json!({"lang": "en", "cli_name": "Tablet"})), 109);
    assert_eq!(set(&r, 2, json!({"cli_name": "Tablet"})), 0);
    assert_eq!(set(&r, 2, json!({"master_cli": true})), 300);
}

#[test]
fn the_master_role_is_released_claimed_and_given_back_to_the_address_that_lost_it() {
    let r = roster("claim");
    join(&r, 1, PHONE);
    assert_eq!(set(&r, 1, json!({"guest_mode": true})), 0);
    let tablet = join(&r, 2, TABLET);
    assert_eq!(set(&r, 1, json!({"master_cli": false})), 0);
    assert_eq!(role(&tablet), (false, -1));
    assert_eq!(set(&r, 2, json!({"master_cli": true})), 0);
    assert_eq!(role(&tablet), (true, 1));
    // the master drops; the phone stays a guest, and the tablet gets the role back when it returns
    r.leave(2);
    assert_eq!(code(send(&r, 1, "scope_park", json!({}))), 103);
    let again = join(&r, 3, TABLET);
    assert_eq!(send(&r, 3, "scope_park", json!({})), Verdict::Pass);
    assert_eq!(role(&again), (true, 1));
}

#[test]
fn two_clients_of_one_address_are_told_apart_by_the_uuid_they_send() {
    let r = roster("uuid");
    join(&r, 1, PHONE);
    assert_eq!(set(&r, 1, json!({"guest_mode": true})), 0);
    join(&r, 2, PHONE);
    assert_eq!(send(&r, 2, "scope_park", json!({})), Verdict::Pass, "the same client until it says otherwise");
    assert_eq!(set(&r, 2, json!({"cli_uuid": "b"})), 0);
    assert_eq!(code(send(&r, 2, "scope_park", json!({}))), 103);
    // the only connection of the master takes a uuid: the role goes with it
    assert_eq!(set(&r, 1, json!({"cli_uuid": "a"})), 0);
    assert_eq!(send(&r, 1, "scope_park", json!({})), Verdict::Pass);
}

#[test]
fn turning_guest_mode_off_closes_the_others_and_it_is_kept_across_a_restart() {
    let r = roster("keep");
    join(&r, 1, PHONE);
    assert_eq!(set(&r, 1, json!({"guest_mode": true})), 0);
    let tablet = join(&r, 2, TABLET);
    let flag = r.flag.clone();
    assert!(Roster::new(flag.clone(), r.fence.clone(), false).on());
    assert_eq!(set(&r, 1, json!({"guest_mode": 0})), 0);
    assert!(tablet.kicked.load(Ordering::SeqCst));
    assert!(!Roster::new(flag, r.fence.clone(), false).on());
}

#[test]
fn a_unit_of_this_machine_is_never_a_guest_and_cannot_be_master() {
    let r = roster("local");
    join(&r, 1, PHONE);
    assert_eq!(set(&r, 1, json!({"guest_mode": true})), 0);
    join(&r, 2, "127.0.0.1");
    assert_eq!(send(&r, 2, "scope_park", json!({})), Verdict::Pass);
    assert_eq!(set(&r, 2, json!({"master_cli": true})), 200);
}

#[test]
fn the_front_lists_the_addresses_and_fills_device_state_and_settings() {
    let r = roster("list");
    join(&r, 1, PHONE);
    join(&r, 2, TABLET);
    let Verdict::Reply(line) = send(&r, 1, "get_phone_list", json!({})) else { panic!("not answered") };
    let v: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(v["result"], json!([{"ip": PHONE, "support_socks5": false}, {"ip": TABLET, "support_socks5": false}]));
    let state = r#"{"method":"get_device_state","result":{"ap":1},"code":0,"id":1}"#;
    let add = |line: &str, no| serde_json::from_str::<Value>(&r.reply(no, line).unwrap()).unwrap();
    assert_eq!(add(r#"{"method":"get_device_state","result":{"client":{}},"code":0,"id":1}"#, 1)["result"], json!({"client": {}}), "stock's stays with guest mode off");
    assert_eq!(set(&r, 1, json!({"guest_mode": true})), 0);
    assert_eq!(set(&r, 2, json!({"cli_name": "Tablet"})), 0);
    assert_eq!(add(state, 2)["result"]["client"], json!({"connected": [PHONE, "Tablet"], "master_index": 0, "is_master": false}));
    assert_eq!(add(r#"{"method":"get_setting","result":{"guest_mode":false},"code":0,"id":1}"#, 1)["result"]["guest_mode"], true);
    assert_eq!(r.reply(1, r#"{"method":"scope_park","result":0,"code":0,"id":1}"#), None);
}

#[test]
fn a_guest_cannot_become_master_by_naming_itself_after_an_address_or_with_nothing() {
    let r = roster("spoof");
    join(&r, 1, PHONE);
    assert_eq!(set(&r, 1, json!({"guest_mode": true})), 0);
    join(&r, 2, TABLET);
    assert_eq!(set(&r, 2, json!({"cli_uuid": PHONE})), 0);
    assert_eq!(code(send(&r, 2, "scope_park", json!({}))), 103);
    assert_eq!(set(&r, 2, json!({"cli_uuid": ""})), 209);
}

#[test]
fn nothing_of_a_guests_goes_on_as_it_was_written() {
    let r = roster("raw");
    join(&r, 1, PHONE);
    assert_eq!(set(&r, 1, json!({"guest_mode": true})), 0);
    join(&r, 2, TABLET);
    // stock takes the front for itself: a set_setting without an object must not reach it
    for line in [r#"{"id":1,"method":"set_setting"}"#, r#"{"id":1,"method":"set_setting","params":[1]}"#, r#"{"id":1,"method":"set_setting","params":{"lang":"fr"},"params":0}"#] {
        assert_eq!(code(r.request(2, line)), 107, "{line}");
    }
    let doubled = r#"{"id":1,"method":"test_connection","params":{"a":1},"params":{},"extra":2}"#;
    assert_eq!(r.request(2, doubled), Verdict::Forward(r#"{"id":1,"method":"test_connection","params":{}}"#.to_owned()));
}

#[test]
fn the_master_keeps_the_role_when_it_names_itself_with_a_second_connection_open() {
    let r = roster("second");
    join(&r, 1, PHONE);
    assert_eq!(set(&r, 1, json!({"guest_mode": true})), 0);
    join(&r, 2, PHONE);
    assert_eq!(set(&r, 1, json!({"cli_uuid": "a"})), 0);
    for no in [1, 2] {
        assert_eq!(send(&r, no, "scope_park", json!({})), Verdict::Pass, "connection {no} is the same client");
    }
}

#[test]
fn a_batch_cannot_carry_the_fronts_own_members_past_it() {
    let r = roster("batch");
    join(&r, 1, PHONE);
    let batch = r#"[{"id":1,"method":"set_setting","params":{"guest_mode":true}}]"#;
    assert_eq!(code(r.request(1, batch).first_of_batch()), 109);
    assert!(!r.on());
    assert_eq!(r.request(1, r#"[{"id":1,"method":"scope_park"}]"#), Verdict::Pass);
}

#[test]
fn the_master_s_address_is_written_for_the_fence_while_guest_mode_is_on() {
    let r = roster("fence");
    let fence = || std::fs::read_to_string(&r.fence).ok();
    join(&r, 1, PHONE);
    assert_eq!(fence(), None);
    assert_eq!(set(&r, 1, json!({"guest_mode": true})), 0);
    join(&r, 2, TABLET);
    assert_eq!(fence().as_deref(), Some("192.0.2.10\n"));
    assert_eq!(set(&r, 1, json!({"master_cli": false})), 0);
    assert_eq!(fence().as_deref(), Some(""), "no master: nobody");
    assert_eq!(set(&r, 2, json!({"master_cli": true})), 0);
    assert_eq!(fence().as_deref(), Some("192.0.2.11\n"));
    r.leave(2);
    assert_eq!(fence().as_deref(), Some(""));
    // a front that starts with guest mode kept on has no master yet
    let _ = std::fs::remove_file(&r.fence);
    let again = Roster::new(r.flag.clone(), r.fence.clone(), false);
    assert_eq!(std::fs::read_to_string(&again.fence).ok().as_deref(), Some(""));
    assert_eq!(set(&r, 1, json!({"master_cli": true})), 0);
    assert_eq!(set(&r, 1, json!({"guest_mode": false})), 0);
    assert_eq!(fence(), None);
}
