// SPDX-License-Identifier: GPL-3.0-or-later
//! The sensor temperature asked of the stock imager, for when it is running (it owns the IMU, and switching the IIO buffer off under it
//! is not safe): `get_sensor_temperature` on its loopback port, which answers from the same sensor. Plain JSON lines, one request.

use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

/// Degrees C from the stock imager at `addr`, or None if it does not answer in `wait`, refuses, or answers something else.
pub fn ask(addr: SocketAddr, wait: Duration) -> Option<f64> {
    let mut s = TcpStream::connect_timeout(&addr, wait).ok()?;
    s.set_write_timeout(Some(wait)).ok()?;
    s.write_all(b"{\"id\":1,\"method\":\"get_sensor_temperature\"}\r\n").ok()?;
    let end = Instant::now() + wait;
    let mut r = BufReader::new(s.try_clone().ok()?);
    let mut line = String::new();
    loop {
        s.set_read_timeout(Some(end.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())?)).ok()?;
        line.clear();
        if r.read_line(&mut line).ok()? == 0 {
            return None;
        }
        // events arrive on the same connection; the reply is the line for this method
        let v: Value = match serde_json::from_str(line.trim()) {
            Ok(v) => v,
            Err(_) => continue,
        };
        if v.get("method").and_then(Value::as_str) == Some("get_sensor_temperature") {
            if v.get("code").and_then(Value::as_i64) != Some(0) {
                return None;
            }
            let t = v.pointer("/result/temperature").and_then(Value::as_f64)?;
            // the MPU-6500 gives a signed 16-bit count at 333.87 a degree; stock adds it up unsigned, so a negative one (below
            // 21 C) comes out 65536 counts high, past anything the sensor can read
            let t = if t > 125.0 { t - 65536.0 / 333.87 } else { t };
            return (-40.0..=125.0).contains(&t).then_some(t);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// A stand-in stock: answers each connection with the given lines.
    fn fake(lines: &'static [&'static str]) -> SocketAddr {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let mut s = s.unwrap();
                let mut req = String::new();
                BufReader::new(s.try_clone().unwrap()).read_line(&mut req).unwrap();
                for x in lines {
                    let _ = s.write_all(format!("{x}\r\n").as_bytes());
                }
                std::thread::sleep(Duration::from_millis(300));
            }
        });
        addr
    }

    const W: Duration = Duration::from_millis(400);

    #[test]
    fn the_reply_is_found_after_an_event_line() {
        let a = fake(&[r#"{"Event":"PiStatus","temp":38.7}"#, r#"{"jsonrpc":"2.0","method":"get_sensor_temperature","result":{"temperature":25.993000},"code":0,"id":1}"#]);
        assert_eq!(ask(a, W), Some(25.993));
    }

    #[test]
    fn an_error_reply_or_a_reply_without_a_number_gives_nothing() {
        let a = fake(&[r#"{"method":"get_sensor_temperature","result":{"temperature":25.0},"error":"x","code":207,"id":1}"#]);
        assert_eq!(ask(a, W), None);
        let a = fake(&[r#"{"method":"get_sensor_temperature","result":{"temperature":"hot"},"code":0,"id":1}"#]);
        assert_eq!(ask(a, W), None);
    }

    #[test]
    fn no_answer_in_time_or_nothing_listening_gives_nothing() {
        assert_eq!(ask(fake(&[]), Duration::from_millis(100)), None);
        let free = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        assert_eq!(ask(free, W), None);
    }

    /// Stock reads the IMU's signed register as unsigned, so below 21 C it answers 196 degrees high (212.45 seen on a 16 C sensor).
    #[test]
    fn a_reading_stock_took_as_unsigned_is_put_back() {
        let a = fake(&[r#"{"method":"get_sensor_temperature","result":{"temperature":212.451996},"code":0,"id":1}"#]);
        let t = ask(a, W).unwrap();
        assert!((t - 16.16).abs() < 0.05, "{t}");
    }
}
