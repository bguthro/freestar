// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

fn with(text: &str) -> Config {
    // a counter, not the text length: tests run in parallel and two texts may share a length
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("front-config-{}-{n}.json", std::process::id()));
    std::fs::write(&p, text).unwrap();
    let c = read(&p);
    let _ = std::fs::remove_file(&p);
    c
}

#[test]
fn missing_file_and_garbage_give_the_defaults() {
    let d = Config::default();
    assert_eq!((d.listen_port, d.upstream.to_string().as_str(), d.public_key.as_deref(), d.max_clients), (4705, "127.0.0.1:4700", None, 2));
    assert_eq!(read(Path::new("/nonexistent/front.json")), d);
    assert_eq!(with("not json"), d);
    assert_eq!(with("{}"), d);
}

#[test]
fn a_full_valid_file_is_read() {
    let c = with(r#"{"listen_port":4705,"upstream":"127.0.0.1:4701","public_key":"/home/pi/freestar/front.pem","max_clients":8}"#);
    assert_eq!(c.listen_port, 4705);
    assert_eq!(c.upstream, "127.0.0.1:4701".parse::<SocketAddr>().unwrap());
    assert_eq!(c.public_key.as_deref(), Some("/home/pi/freestar/front.pem"));
    assert_eq!(c.max_clients, 8);
}

#[test]
fn listen_port_is_always_4705_because_the_redirect_targets_it() {
    // front-redirect.sh sends outside 4700 to 4705 whatever front.json says; any other value is warned about and ignored
    for text in [r#"{"listen_port":4710}"#, r#"{"listen_port":1}"#, r#"{"listen_port":0}"#, r#"{"listen_port":"4710"}"#,
        r#"{"listen_port":70000}"#, r#"{"listen_port":-1}"#, r#"{"listen_port":4710.5}"#, r#"{"listen_port":4705}"#]
    {
        assert_eq!(with(text).listen_port, 4705, "{text}");
    }
}

#[test]
fn upstream_must_be_an_ip_and_port() {
    let d = Config::default().upstream;
    assert_eq!(with(r#"{"upstream":"localhost:4700"}"#).upstream, d);
    assert_eq!(with(r#"{"upstream":"127.0.0.1"}"#).upstream, d);
    assert_eq!(with(r#"{"upstream":4700}"#).upstream, d);
    assert_eq!(with(r#"{"upstream":"[::1]:4700"}"#).upstream, "[::1]:4700".parse::<SocketAddr>().unwrap());
}

#[test]
fn public_key_must_be_an_absolute_path() {
    assert_eq!(with(r#"{"public_key":"front.pem"}"#).public_key, None);
    assert_eq!(with(r#"{"public_key":5}"#).public_key, None);
    assert_eq!(with(r#"{"public_key":"/k.pem"}"#).public_key.as_deref(), Some("/k.pem"));
}

#[test]
fn max_clients_must_be_one_to_eight() {
    assert_eq!(with(r#"{"max_clients":0}"#).max_clients, 2);
    assert_eq!(with(r#"{"max_clients":9}"#).max_clients, 2);
    assert_eq!(with(r#"{"max_clients":"3"}"#).max_clients, 2);
    assert_eq!(with(r#"{"max_clients":1}"#).max_clients, 1);
}

#[test]
fn routing_members_default_and_are_read() {
    let d = Config::default();
    assert_eq!(d.system, "127.0.0.1:4706".parse::<SocketAddr>().unwrap());
    assert_eq!(d.classification, Path::new("/usr/share/freestar/system-classification.json"));
    assert!(d.to_stock.is_empty());
    let c = with(r#"{"system":"127.0.0.1:4799","classification":"/tmp/c.json","to_stock":["pi_get_time","group:info"]}"#);
    assert_eq!(c.system, "127.0.0.1:4799".parse::<SocketAddr>().unwrap());
    assert_eq!(c.classification, Path::new("/tmp/c.json"));
    assert_eq!(c.to_stock, ["pi_get_time", "group:info"]);
}

#[test]
fn bad_routing_members_keep_their_defaults() {
    let d = Config::default();
    let c = with(r#"{"system":"nowhere","classification":"rel.json","to_stock":"pi_get_time"}"#);
    assert_eq!((c.system, c.classification, c.to_stock), (d.system, d.classification.clone(), d.to_stock.clone()));
    assert!(with(r#"{"to_stock":["ok",5]}"#).to_stock.is_empty());
}

#[test]
fn the_camera_hand_over_paths_have_defaults_and_can_be_set() {
    let d = Config::default();
    assert_eq!(d.stack_routes, PathBuf::from("/usr/share/freestar/stack-routes.json"));
    assert_eq!(d.stack, PathBuf::from("/run/freestar/stack.sock"));
    assert_eq!(d.view, PathBuf::from("/run/freestar/view.sock"));
    assert_eq!(d.optics, PathBuf::from("/run/freestar/optics.sock"));
    assert_eq!(with(r#"{"optics":"/x/o.sock"}"#).optics, PathBuf::from("/x/o.sock"));
    assert_eq!(d.handover_flag, PathBuf::from("/home/pi/freestar/camera-handover"));
    let c = with(r#"{"stack_routes":"/x/r.json","stack":"/x/s.sock","view":"/x/v.sock","handover_flag":"/x/flag"}"#);
    assert_eq!((c.stack_routes, c.stack, c.view, c.handover_flag), (PathBuf::from("/x/r.json"), PathBuf::from("/x/s.sock"), PathBuf::from("/x/v.sock"), PathBuf::from("/x/flag")));
    // a relative path is refused, with the default kept
    assert_eq!(with(r#"{"stack":"s.sock","handover_flag":"flag"}"#), d);
}

#[test]
fn the_recording_flag_and_directory_default_and_can_be_set() {
    let d = Config::default();
    assert_eq!((d.record_flag.clone(), d.record_dir.clone()), (PathBuf::from("/run/freestar/record-session"), PathBuf::from("/home/pi/freestar/recordings")));
    let c = with(r#"{"record_flag":"/x/f","record_dir":"/x/d"}"#);
    assert_eq!((c.record_flag, c.record_dir), (PathBuf::from("/x/f"), PathBuf::from("/x/d")));
    assert_eq!(with(r#"{"record_flag":"f","record_dir":"d"}"#), d);
}

#[test]
fn the_dither_calibration_is_a_number_of_zero_or_more_and_defaults_to_the_s50s() {
    assert_eq!(with("{}").ra_wobble_period_s, 0.0, "the wobble correction is off until asked for");
    assert_eq!(with(r#"{"ra_wobble_period_s":598.36}"#).ra_wobble_period_s, 598.36);
    for bad in [r#"{"ra_wobble_period_s":30}"#, r#"{"ra_wobble_period_s":"x"}"#] {
        assert_eq!(with(bad).ra_wobble_period_s, 0.0, "{bad}");
    }
    assert_eq!(with("{}").dither_speed_per_pixel, 0.15, "the app's dither is honored out of the box");
    assert_eq!(with(r#"{"dither_speed_per_pixel":0}"#).dither_speed_per_pixel, 0.0);
    assert_eq!(with(r#"{"dither_speed_per_pixel":0.25}"#).dither_speed_per_pixel, 0.25);
    for bad in [r#"{"dither_speed_per_pixel":-1}"#, r#"{"dither_speed_per_pixel":"x"}"#] {
        assert_eq!(with(bad).dither_speed_per_pixel, 0.15, "{bad}");
    }
}

#[test]
fn the_dither_sent_to_stock_is_50_px_every_10_frames_unless_set_or_left_alone() {
    let default = serde_json::json!({"pix": 50, "interval": 10, "enable": true});
    assert_eq!(with("{}").stack_dither, Some(default.clone()));
    let mine = r#"{"stack_dither":{"pix":20,"interval":3,"enable":false}}"#;
    assert_eq!(with(mine).stack_dither, Some(serde_json::json!({"pix": 20, "interval": 3, "enable": false})));
    assert_eq!(with(r#"{"stack_dither":null}"#).stack_dither, None, "null leaves stock's own");
    for bad in [r#"{"stack_dither":{"pix":0,"interval":3,"enable":true}}"#, r#"{"stack_dither":{"pix":20}}"#, r#"{"stack_dither":5}"#] {
        assert_eq!(with(bad).stack_dither, Some(default.clone()), "{bad}");
    }
}
