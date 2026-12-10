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
