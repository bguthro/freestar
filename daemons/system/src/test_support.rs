// SPDX-License-Identifier: GPL-3.0-or-later
//! Test helpers: a fresh temp folder, and a fake stock imager on loopback.
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// A new empty folder under the system temp folder, unique to this process and call.
pub fn tmpdir() -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let d = std::env::temp_dir().join(format!("freestar-system-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Held by every test that writes the process-global handler table (`register`) and reads it back, so one test's
/// registration cannot replace another's between its `register` and its `Router::from_registry`.
pub static REGISTRY: Mutex<()> = Mutex::new(());

/// A loopback port nothing listens on (bound, then released).
pub fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// The `get_setting` result the fake stock gives: the two owned members among others.
pub fn stock_settings() -> Value {
    serde_json::json!({"temp_unit": "C", "lang": "de", "beep_volume": "close", "auto_power_off": true, "stack": {"dbe": false}})
}

/// A fake stock imager: on connect it sends an event line (stock talks unprompted), then answers each request line
/// with `answer(method, params)` as `(code, result-or-error)`. Every method it receives is logged.
pub struct FakeStock {
    pub port: u16,
    pub log: Arc<Mutex<Vec<String>>>,
}

/// How a fake stock echoes the request id.
#[derive(Clone, Copy)]
enum IdEcho {
    /// Exactly as sent.
    Verbatim,
    /// As the real 32-bit imager does: the id modulo 2^32, written as u32 (observed on the unit 2026-12-10:
    /// 4706000123 came back as 411032827; ids under 2^31 come back unchanged).
    Imager32,
}

pub type Answer = Arc<dyn Fn(&str, &Value) -> (i64, Value) + Send + Sync>;

pub fn default_answer() -> Answer {
    Arc::new(|m: &str, _: &Value| if m == "get_setting" { (0, stock_settings()) } else { (103, Value::from("method not found")) })
}

impl FakeStock {
    pub fn start(answer: Answer) -> FakeStock {
        Self::start_on(TcpListener::bind("127.0.0.1:0").unwrap(), answer)
    }

    /// A fake that echoes ids the way the real 32-bit imager does.
    pub fn start_imager32(answer: Answer) -> FakeStock {
        Self::spawn(TcpListener::bind("127.0.0.1:0").unwrap(), answer, IdEcho::Imager32)
    }

    pub fn start_on(l: TcpListener, answer: Answer) -> FakeStock {
        Self::spawn(l, answer, IdEcho::Verbatim)
    }

    fn spawn(l: TcpListener, answer: Answer, echo: IdEcho) -> FakeStock {
        let port = l.local_addr().unwrap().port();
        let log = Arc::new(Mutex::new(Vec::new()));
        let lg = log.clone();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(s) = s else { continue };
                let (lg, answer) = (lg.clone(), answer.clone());
                std::thread::spawn(move || serve_fake(s, &lg, &answer, echo));
            }
        });
        FakeStock { port, log }
    }

    pub fn methods(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
}

fn serve_fake(s: TcpStream, log: &Mutex<Vec<String>>, answer: &Answer, echo: IdEcho) {
    let mut w = s.try_clone().unwrap();
    let _ = w.write_all(b"{\"Event\":\"PiStatus\",\"Timestamp\":\"1.0\",\"temp\":40}\r\n");
    for line in BufReader::new(s).lines() {
        let Ok(line) = line else { return };
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        let m = v["method"].as_str().unwrap_or("").to_owned();
        log.lock().unwrap().push(m.clone());
        let (code, body) = answer(&m, &v["params"]);
        let key = if code == 0 { "result" } else { "error" };
        let id = match echo {
            IdEcho::Verbatim => v["id"].clone(),
            IdEcho::Imager32 => v["id"].as_u64().map_or(Value::Null, |n| Value::from((n % (1u64 << 32)) as u32)),
        };
        let reply = format!(
            "{{\"jsonrpc\":\"2.0\",\"Timestamp\":\"1.0\",\"method\":{},\"{key}\":{},\"code\":{code},\"id\":{}}}\r\n",
            Value::from(m),
            body,
            id
        );
        if w.write_all(reply.as_bytes()).is_err() {
            return;
        }
    }
}
