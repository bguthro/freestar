// SPDX-License-Identifier: GPL-3.0-or-later
//! The warning when a manual move (`scope_speed_move`) pushes the mount into one of its limits: which limit (spec
//! `mount-serial-commands.md` R16) and the voice prompt, which the stock imager plays when asked on its local port.
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

/// Where the stock guider sends its local requests (spec `ports.md`).
pub const IMAGER: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 4701);

/// The `Alert` code and prompt number for a status (`:GU#`) and a joystick angle (0 right, 90 up), if that way is at a limit.
pub fn limit_at(status: &str, angle: i64) -> Option<(i64, u32)> {
    let a = angle.rem_euclid(360);
    if status.contains('R') && a <= 179 {
        Some((532, 24))
    } else if status.contains('r') && a > 180 {
        Some((533, 25))
    } else if status.contains('l') && (91..=269).contains(&a) {
        Some((540, 42))
    } else if status.contains('L') && !(90..=270).contains(&a) {
        Some((541, 41))
    } else {
        None
    }
}

/// Asks the imager for prompt `num`, unless the app has sound switched off (`beep_volume` `close`) or "do not disturb" on. A setting
/// that cannot be read counts as off. The settings are not logged.
pub fn play(imager: SocketAddr, num: u32) {
    let wait = Duration::from_secs(2);
    let Ok(mut s) = TcpStream::connect_timeout(&imager, wait) else { return };
    let _ = s.set_read_timeout(Some(wait));
    let _ = s.set_write_timeout(Some(wait));
    let Ok(read) = s.try_clone() else { return };
    let mut lines = BufReader::new(read.take(1 << 20)).lines();
    if s.write_all(b"{\"id\":2257,\"method\":\"get_setting\"}\r\n").is_err() {
        return;
    }
    // the imager's events come on the same connection
    let began = Instant::now();
    while began.elapsed() < wait {
        let Some(Ok(line)) = lines.next() else { return };
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        if v["id"] != 2257 {
            continue;
        }
        let set = &v["result"];
        if set["beep_volume"].as_str().is_none_or(|volume| volume == "close") || set["dark_mode"] == true {
            return;
        }
        if s.write_all(format!("{}\r\n", json!({"id": 2256, "method": "play_sound", "params": {"num": num}})).as_bytes()).is_ok() {
            // the reply, so that the connection does not close before the request is read
            let _ = lines.next();
        }
        return;
    }
}

#[cfg(test)]
#[path = "limits_tests.rs"]
mod tests;
