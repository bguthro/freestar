// SPDX-License-Identifier: GPL-3.0-or-later
//! Replays the stock imager's 61 hard-coded request templates (docs/validation/guider-imager-requests.md)
//! against the server: every one must get exactly one well-formed reply line with the request's id.
use freestar_guider::methods::Guider;
use freestar_guider::mount::Mount;
use freestar_guider::server::{bind, spawn, Hub, Options};
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;

fn templates() -> Vec<(String, String)> {
    let doc = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/validation/guider-imager-requests.md")).unwrap();
    doc.lines()
        .filter(|l| l.starts_with("| `"))
        .map(|l| {
            let cols: Vec<&str> = l.split(" | ").collect();
            let name = cols[0].trim_start_matches("| `").trim_end_matches('`').to_string();
            let tpl = cols[3].trim_end_matches(" |").trim_start_matches('`').trim_end_matches('`').replace("\\|", "|");
            (name, tpl)
        })
        .collect()
}

/// Fill printf-style placeholders with values of a plausible JSON type.
fn fill(t: &str) -> String {
    t.replace("%d", "1").replace("%g", "1.5").replace("%s", "null").replace("%f", "1.5").replace("%ld", "1")
}

#[test]
fn every_imager_template_gets_one_well_formed_reply_with_its_id() {
    let tpls = templates();
    assert_eq!(tpls.len(), 61, "the requests document lists 61 names");
    let l = bind("127.0.0.1:0").unwrap();
    let srv = spawn(l, Arc::new(Guider::new(Arc::new(Mount::new(None)), "Seestar S50").with_engine(freestar_guider::guiding::Engine::new(freestar_guider::guiding::SimCfg::default(), Hub::new()))), Hub::new(), Options::default()).unwrap();
    let mut s = TcpStream::connect(srv.addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let mut r = BufReader::new(s.try_clone().unwrap());
    for (name, tpl) in tpls {
        let req = fill(&tpl);
        let id = serde_json::from_str::<Value>(req.trim_start_matches('[').trim_end_matches(']'))
            .ok()
            .and_then(|v| v.get("id").cloned());
        s.write_all(format!("{req}\n").as_bytes()).unwrap();
        let mut line = String::new();
        r.read_line(&mut line).unwrap();
        assert!(line.ends_with("\r\n"), "{name}: reply line ends CRLF");
        let v: Value = serde_json::from_str(line.trim()).unwrap_or_else(|e| panic!("{name}: reply is not JSON: {e}: {line}"));
        if let Some(id) = id {
            assert_eq!(v.get("id"), Some(&id), "{name}: id echoed");
        }
        assert!(v.get("code").is_some(), "{name}: has code");
    }
}
