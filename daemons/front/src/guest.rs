//! Guest mode and the master client (D12, D13; `docs/superpowers/specs/2027-01-02-guest-mode-design.md`). The stock imager sees every client
//! of the front as itself, so the front keeps the switch, the list of clients and who is master, and filters what a guest may ask.

use crate::events::Listener;
use crate::backend::event_line;
use crate::session::{error_line, timestamp};
use freestar_events::system;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

/// What is to be done with a request line.
#[derive(Debug, PartialEq)]
pub(crate) enum Verdict {
    Pass,
    /// Pass this instead: the front has taken its own members out.
    Forward(String),
    /// Answered by the front; nothing goes on.
    Reply(String),
}

/// All a guest may ask (stock's guest table).
const GUEST_METHODS: [&str; 5] = ["get_device_state", "get_phone_list", "set_setting", "test_connection", "iscope_get_app_state"];
/// The `set_setting` members a guest may send.
const IDENTITY: [&str; 5] = ["master_cli", "cli_name", "cli_uuid", "support_socks5", "socks5"];
/// The members the front keeps; stock is never told.
const OWN: [&str; 4] = ["guest_mode", "master_cli", "cli_name", "cli_uuid"];

struct Conn {
    ip: IpAddr,
    uuid: Option<String>,
    name: Option<String>,
    peer: Weak<dyn Listener>,
}

impl Conn {
    /// Who this is: the uuid it sent, or its address. The two kinds never match each other, whatever a client names itself.
    fn key(&self) -> String {
        match &self.uuid {
            Some(uuid) => format!("u:{uuid}"),
            None => format!("a:{}", self.ip),
        }
    }
}

#[derive(Default)]
struct Inner {
    on: bool,
    /// The external connections, in the order they came.
    conns: BTreeMap<u64, Conn>,
    master: Option<String>,
    /// The address of a master whose last connection closed: it gets the role back (memory only, as stock's).
    lost: Option<IpAddr>,
}

/// What a change leaves to do once the lock is free (a client that has stopped reading must not hold the others).
#[derive(Default)]
struct After {
    lines: Vec<(Arc<dyn Listener>, String)>,
    kick: Vec<Arc<dyn Listener>>,
}

impl After {
    fn run(self) {
        // the closing first: a guest that has stopped reading would hold up its own closing
        for peer in self.kick {
            peer.kick();
        }
        for (peer, line) in self.lines {
            peer.deliver(&line);
        }
    }
}

pub(crate) struct Roster {
    inner: Mutex<Inner>,
    /// Exists while guest mode is on.
    flag: PathBuf,
    /// The master's address while guest mode is on; `guest-fence.sh` keeps everyone else off the ports the front does not see.
    fence: PathBuf,
    loopback_is_external: bool,
}

impl Roster {
    pub(crate) fn new(flag: PathBuf, fence: PathBuf, loopback_is_external: bool) -> Self {
        let roster = Roster { inner: Mutex::new(Inner { on: flag.exists(), ..Inner::default() }), flag, fence, loopback_is_external };
        roster.publish(&roster.lock());
        roster
    }

    /// Writes (or with guest mode off removes) the fence file. Under the lock, so the changes land in order.
    fn publish(&self, g: &Inner) {
        let done = if g.on {
            let mut addresses: Vec<String> = g.conns.values().filter(|c| g.master.as_ref() == Some(&c.key())).map(|c| format!("{}\n", c.ip.to_canonical())).collect();
            addresses.dedup();
            let text = addresses.concat();
            if std::fs::read_to_string(&self.fence).is_ok_and(|now| now == text) {
                return;
            }
            let new = self.fence.with_extension("new");
            std::fs::write(&new, text).and_then(|()| std::fs::rename(&new, &self.fence))
        } else {
            match std::fs::remove_file(&self.fence) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => return,
            }
        };
        if let Err(e) = done {
            crate::warn_once("guest-fence", &format!("guest mode does not reach the other control ports: {e}"));
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn on(&self) -> bool {
        self.lock().on
    }

    /// A connection has come. One from this machine is not listed: it is never a guest.
    pub(crate) fn join(&self, no: u64, ip: IpAddr, peer: Weak<dyn Listener>) {
        let mut g = self.lock();
        if ip.to_canonical().is_loopback() && !self.loopback_is_external {
            return;
        }
        let uuid = g.conns.values().rev().find(|c| c.ip == ip && c.uuid.is_some()).and_then(|c| c.uuid.clone());
        let conn = Conn { ip, uuid, name: None, peer };
        if g.on && (g.conns.is_empty() || (g.master.is_none() && g.lost == Some(ip))) {
            g.master = Some(conn.key());
        }
        g.conns.insert(no, conn);
        self.publish(&g);
        let after = notify(&g);
        drop(g);
        after.run();
    }

    pub(crate) fn leave(&self, no: u64) {
        let mut g = self.lock();
        let Some(gone) = g.conns.remove(&no) else { return };
        if g.master.as_ref() == Some(&gone.key()) && !g.conns.values().any(|c| c.key() == gone.key()) {
            g.master = None;
            g.lost = Some(gone.ip);
        }
        self.publish(&g);
        let after = notify(&g);
        drop(g);
        after.run();
    }

    /// What to do with the request line of connection `no`.
    pub(crate) fn request(&self, no: u64, line: &str) -> Verdict {
        let Ok(mut v) = serde_json::from_str::<Value>(line) else { return Verdict::Pass };
        let mut g = self.lock();
        let guest = g.on && g.conns.get(&no).is_some_and(|c| g.master.as_ref() != Some(&c.key()));
        if let Value::Array(a) = &v {
            // refused whole: a guest's, and one that would take the front's own members past it to stock
            let owned = |e: &Value| e["method"] == "set_setting" && e["params"].as_object().is_some_and(|p| p.keys().any(|k| OWN.contains(&k.as_str())));
            let (code, text) = match (guest, a.iter().any(owned)) {
                (true, _) => (103, "method not found"),
                (false, true) => (109, "unexpected param"),
                (false, false) => return Verdict::Pass,
            };
            let all: Vec<Value> = a.iter().map(|e| serde_json::from_str(&refusal(e, code, text)).unwrap_or_default()).collect();
            return Verdict::Reply(Value::Array(all).to_string());
        }
        let method = v.get("method").and_then(Value::as_str).unwrap_or_default().to_owned();
        if guest && !GUEST_METHODS.contains(&method.as_str()) {
            return Verdict::Reply(refusal(&v, 103, "method not found"));
        }
        if method == "get_phone_list" {
            let mut ips: Vec<IpAddr> = Vec::new();
            for c in g.conns.values() {
                if !ips.contains(&c.ip) {
                    ips.push(c.ip);
                }
            }
            let list: Vec<Value> = ips.iter().map(|ip| json!({"ip": ip.to_string(), "support_socks5": false})).collect();
            return Verdict::Reply(ok(&v, json!(list)));
        }
        // what a guest may send goes on written anew, so stock's parser cannot read more in it than was checked
        let anew = |v: &Value| {
            let mut m = Map::new();
            for k in ["id", "method", "params"] {
                if let Some(value) = v.get(k) {
                    m.insert(k.into(), value.clone());
                }
            }
            Verdict::Forward(Value::Object(m).to_string())
        };
        if method != "set_setting" {
            return if guest { anew(&v) } else { Verdict::Pass };
        }
        let Some(params) = v.get("params").and_then(Value::as_object) else {
            return if guest { Verdict::Reply(refusal(&v, 107, "expected object param")) } else { Verdict::Pass };
        };
        if guest && !params.keys().all(|k| IDENTITY.contains(&k.as_str())) {
            return Verdict::Reply(refusal(&v, 109, "unexpected param"));
        }
        let (own, rest): (Map<_, _>, Map<_, _>) = params.clone().into_iter().partition(|(k, _)| OWN.contains(&k.as_str()));
        if own.is_empty() {
            return if guest { Verdict::Reply(ok(&v, json!(0))) } else { Verdict::Pass };
        }
        let mut after = After::default();
        let mut failed = None;
        for (key, value) in &own {
            if let Err(e) = self.set(&mut g, no, key, value, &mut after) {
                failed = Some(e);
                break;
            }
        }
        self.publish(&g);
        after.lines.extend(notify(&g).lines);
        drop(g);
        after.run();
        match failed {
            Some((code, text)) => Verdict::Reply(refusal(&v, code, text)),
            None if rest.is_empty() || guest => Verdict::Reply(ok(&v, json!(0))),
            None => {
                v["params"] = Value::Object(rest);
                Verdict::Forward(v.to_string())
            }
        }
    }

    /// One of the front's own `set_setting` members, with stock's error codes.
    fn set(&self, g: &mut Inner, no: u64, key: &str, value: &Value, after: &mut After) -> Result<(), (i64, &'static str)> {
        let flag = || value.as_bool().or_else(|| value.as_i64().map(|n| n != 0)).ok_or((106, "expected bool param"));
        let text = || value.as_str().map(str::to_owned).ok_or((105, "expected string param"));
        match key {
            "cli_name" => {
                let name = text()?;
                if let Some(c) = g.conns.get_mut(&no) {
                    c.name = Some(name);
                }
            }
            "cli_uuid" => {
                let uuid = text()?;
                if uuid.is_empty() {
                    return Err((209, "invalid value"));
                }
                let Some((old, ip)) = g.conns.get(&no).map(|c| (c.key(), c.ip)) else { return Ok(()) };
                // the role goes with the name of the master's first connection, and its others (no name of their own yet) with it
                let moves = g.master.as_ref() == Some(&old) && g.conns.iter().find(|(_, c)| c.key() == old).is_some_and(|(n, _)| *n == no);
                for (n, c) in g.conns.iter_mut() {
                    if *n == no || (moves && c.ip == ip && c.key() == old) {
                        c.uuid = Some(uuid.clone());
                    }
                }
                if moves {
                    g.master = g.conns.get(&no).map(Conn::key);
                }
            }
            "master_cli" => {
                let claim = flag()?;
                if !g.on {
                    return Err((210, "not supported"));
                }
                let me = g.conns.get(&no).map(Conn::key).ok_or((200, "invalid id"))?;
                if g.master.as_ref().is_some_and(|m| *m != me) {
                    return Err((300, "internal error"));
                }
                g.master = claim.then_some(me);
            }
            _ => {
                let on = flag()?;
                if on == g.on {
                    return Err((207, "fail to operate"));
                }
                let kept = if on { std::fs::write(&self.flag, "") } else { std::fs::remove_file(&self.flag) };
                if let Err(e) = kept {
                    crate::warn_once("guest-flag", &format!("guest mode will not be kept across a restart: {e}"));
                }
                g.on = on;
                g.lost = None;
                g.master = g.conns.get(&no).filter(|_| on).map(Conn::key);
                let event = event_line(&system::setting_guest_mode(on)).unwrap_or_default();
                for (n, c) in &g.conns {
                    let Some(peer) = c.peer.upgrade() else { continue };
                    after.lines.push((peer.clone(), event.clone()));
                    if !on && *n != no {
                        after.kick.push(peer);
                    }
                }
            }
        }
        Ok(())
    }

    /// A reply on its way to connection `no`, with what only the front knows put in; `None` to leave it as it is.
    pub(crate) fn reply(&self, no: u64, line: &str) -> Option<String> {
        if !line.contains("\"get_device_state\"") && !line.contains("\"get_setting\"") {
            return None;
        }
        let mut v: Value = serde_json::from_str(line).ok()?;
        let method = v.get("method")?.as_str()?.to_owned();
        let result = v.get_mut("result")?.as_object_mut()?;
        let g = self.lock();
        match method.as_str() {
            "get_setting" => {
                result.insert("guest_mode".into(), json!(g.on));
            }
            "get_device_state" => {
                if g.on {
                    result.insert("client".into(), section(&g, no));
                }
            }
            _ => return None,
        }
        Some(v.to_string())
    }
}

/// `{connected, master_index, is_master}` as connection `no` sees it: a client once, however many connections it has.
fn section(g: &Inner, no: u64) -> Value {
    let mut clients: Vec<(String, String)> = Vec::new();
    for c in g.conns.values() {
        let name = c.name.clone().unwrap_or_else(|| c.ip.to_string());
        match clients.iter_mut().find(|(key, _)| *key == c.key()) {
            Some(known) if c.name.is_some() => known.1 = name,
            Some(_) => {}
            None => clients.push((c.key(), name)),
        }
    }
    let master = g.master.as_ref().and_then(|m| clients.iter().position(|(key, _)| key == m));
    json!({
        "connected": clients.iter().map(|(_, name)| name).collect::<Vec<_>>(),
        "master_index": master.map_or(-1, |i| i as i64),
        "is_master": g.conns.get(&no).is_some_and(|c| g.master.as_ref() == Some(&c.key())),
    })
}

/// Each external client's own `Client` event; none with guest mode off.
fn notify(g: &Inner) -> After {
    let mut after = After::default();
    if !g.on {
        return after;
    }
    for (no, c) in &g.conns {
        let Some(peer) = c.peer.upgrade() else { continue };
        let s = section(g, *no);
        let names: Vec<String> = s["connected"].as_array().into_iter().flatten().filter_map(|n| n.as_str().map(str::to_owned)).collect();
        let event = system::client(&names, s["master_index"].as_i64().unwrap_or(-1), s["is_master"] == true);
        after.lines.extend(event_line(&event).map(|line| (peer, line)));
    }
    after
}

fn ok(req: &Value, result: Value) -> String {
    json!({"jsonrpc": "2.0", "Timestamp": timestamp(), "method": req["method"], "result": result, "code": 0, "id": req["id"]}).to_string()
}

fn refusal(req: &Value, code: i64, text: &str) -> String {
    error_line(req["method"].as_str().unwrap_or_default(), &req["id"], code, text)
}

#[cfg(test)]
#[path = "guest_tests.rs"]
mod tests;
