// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::Duration;

#[test]
fn a_limit_warns_only_while_the_stick_pushes_into_it() {
    // (mount status, joystick angle: 0 right, 90 up) from the spec's table (mount-serial-commands R16)
    assert_eq!(limit_at("nNR01#", 90), Some((532, 24)));
    assert_eq!(limit_at("nNR01#", 270), None);
    assert_eq!(limit_at("nNr01#", 270), Some((533, 25)));
    assert_eq!(limit_at("nNr01#", 180), None);
    assert_eq!(limit_at("nNl01#", 180), Some((540, 42)));
    assert_eq!(limit_at("nNl01#", 90), None);
    assert_eq!(limit_at("nNL01#", 0), Some((541, 41)));
    assert_eq!(limit_at("nNL01#", -80), Some((541, 41)));
    assert_eq!(limit_at("nNL01#", 270), None);
    assert_eq!(limit_at("nNHG010404000#", 90), None);
}

/// A stand-in for the stock imager's local port: answers `get_setting` with `settings` after an event line, and reports what else
/// it was sent.
fn imager(settings: &'static str) -> (std::net::SocketAddr, mpsc::Receiver<String>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut w = s.unwrap();
            for line in BufReader::new(w.try_clone().unwrap()).lines().map_while(Result::ok) {
                if line.contains("get_setting") {
                    let _ = write!(w, "{{\"Event\":\"PiStatus\"}}\r\n{{\"id\":2257,\"code\":0,\"result\":{settings}}}\r\n");
                } else {
                    let _ = tx.send(line);
                    let _ = w.write_all(b"{}\r\n");
                }
            }
        }
    });
    (at, rx)
}

fn asked(settings: &'static str) -> Option<String> {
    let (at, rx) = imager(settings);
    play(at, 24);
    rx.recv_timeout(Duration::from_millis(300)).ok()
}

#[test]
fn a_prompt_is_asked_for_only_when_sound_is_on() {
    let line = asked(r#"{"beep_volume":"backyard","dark_mode":false}"#).expect("a sound");
    let v: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!((v["method"].as_str(), v["params"]["num"].as_u64()), (Some("play_sound"), Some(24)));
    assert_eq!(asked(r#"{"beep_volume":"close","dark_mode":false}"#), None, "sound switched off");
    assert_eq!(asked(r#"{"beep_volume":"field","dark_mode":true}"#), None, "do not disturb");
    assert_eq!(asked(r#"{}"#), None, "the setting is not known");
}
