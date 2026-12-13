//! One scrape port for several daemons: this daemon's own series plus whatever the others serve on loopback.
use crate::Registry;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Each source gets this long in all, so a daemon that hangs cannot hold a scrape up for long.
const SOURCE_LIMIT: Duration = Duration::from_millis(500);
const MAX_BODY: usize = 4 << 20;

struct Family {
    name: String,
    help: String,
    kind: String,
    samples: Vec<String>,
}

fn family(all: &mut Vec<Family>, name: &str) -> usize {
    if let Some(i) = all.iter().position(|f| f.name == name) {
        return i;
    }
    all.push(Family { name: name.to_string(), help: String::new(), kind: String::new(), samples: Vec::new() });
    all.len() - 1
}

/// `name{a="b"} 1` becomes `name{daemon="d",a="b"} 1`, and `name 1` becomes `name{daemon="d"} 1`. A metric name holds no brace or space, so the first
/// of either ends it, whatever the label values contain.
fn label(line: &str, daemon: &str) -> String {
    let end = line.find(['{', ' ']).unwrap_or(line.len());
    let (name, rest) = line.split_at(end);
    match rest.strip_prefix('{') {
        Some(r) if r.starts_with('}') => format!("{name}{{daemon=\"{daemon}\"{r}"),
        Some(r) => format!("{name}{{daemon=\"{daemon}\",{r}"),
        None => format!("{name}{{daemon=\"{daemon}\"}}{rest}"),
    }
}

/// Merges metric texts, one `(daemon, text)` per source. Every sample gets a `daemon` label first, and each metric name has one `# HELP` and
/// one `# TYPE` line with all its samples under it, in the order the names first appear.
pub fn merge(parts: &[(&str, String)]) -> String {
    let mut all: Vec<Family> = Vec::new();
    for (daemon, text) in parts {
        let mut current: Option<usize> = None;
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("# HELP ") {
                let (name, help) = rest.split_once(' ').unwrap_or((rest, ""));
                let i = family(&mut all, name);
                if all[i].help.is_empty() {
                    all[i].help = help.to_string();
                }
                current = Some(i);
            } else if let Some(rest) = line.strip_prefix("# TYPE ") {
                let (name, kind) = rest.split_once(' ').unwrap_or((rest, ""));
                let i = family(&mut all, name);
                if all[i].kind.is_empty() {
                    all[i].kind = kind.to_string();
                }
                current = Some(i);
            } else if line.is_empty() || line.starts_with('#') {
                continue;
            } else {
                let i = current.unwrap_or_else(|| family(&mut all, line.split([' ', '{']).next().unwrap_or("")));
                all[i].samples.push(label(line, daemon));
            }
        }
    }
    let mut out = String::new();
    for f in &all {
        if !f.help.is_empty() {
            out += &format!("# HELP {} {}\n", f.name, f.help);
        }
        if !f.kind.is_empty() {
            out += &format!("# TYPE {} {}\n", f.name, f.kind);
        }
        for s in &f.samples {
            out += s;
            out.push('\n');
        }
    }
    out
}

/// `GET /metrics` on `addr`, or None when it is down, slow (more than `limit` in all) or does not answer 200.
pub fn fetch(addr: SocketAddr, limit: Duration) -> Option<String> {
    let t0 = Instant::now();
    let left = || limit.checked_sub(t0.elapsed()).filter(|d| !d.is_zero());
    let mut s = TcpStream::connect_timeout(&addr, limit).ok()?;
    s.set_write_timeout(Some(left()?)).ok()?;
    s.write_all(b"GET /metrics HTTP/1.0\r\nHost: localhost\r\n\r\n").ok()?;
    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        s.set_read_timeout(Some(left()?)).ok()?;
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                if raw.len() > MAX_BODY {
                    return None;
                }
            }
            Err(_) => return None,
        }
    }
    let text = String::from_utf8(raw).ok()?;
    let (head, body) = text.split_once("\r\n\r\n")?;
    head.lines().next()?.contains(" 200 ").then(|| body.to_string())
}

/// Serves `registry` (labelled `own`) and every reachable source on one port. A source that is down is left out of that scrape.
pub fn serve_aggregated(registry: Arc<Registry>, addr: &str, own: &'static str, sources: Vec<(String, SocketAddr)>) -> std::io::Result<SocketAddr> {
    crate::serve::serve_with(
        Arc::new(move || {
            let got: Vec<(&str, String)> = sources.iter().filter_map(|(name, a)| fetch(*a, SOURCE_LIMIT).map(|t| (name.as_str(), t))).collect();
            let mut parts = vec![(own, registry.render())];
            parts.extend(got);
            merge(&parts)
        }),
        addr,
    )
}

/// The binaries' call: nothing for `None`; otherwise serve, and say so (or why not) on stderr. A bind failure never stops the daemon.
pub fn serve_aggregated_or_warn(registry: Arc<Registry>, addr: Option<&str>, who: &str, own: &'static str, sources: Vec<(String, SocketAddr)>) -> Option<SocketAddr> {
    let addr = addr?;
    match serve_aggregated(registry, addr, own, sources) {
        Ok(bound) => {
            eprintln!("{who}: metrics on {bound}");
            Some(bound)
        }
        Err(e) => {
            eprintln!("{who}: metrics not served on {addr}: {e}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::time::Instant;

    const LIMIT: Duration = Duration::from_millis(500);

    fn part(daemon: &'static str, text: &str) -> (&'static str, String) {
        (daemon, text.to_string())
    }

    #[test]
    fn the_same_gauge_from_two_daemons_gets_one_header_and_a_daemon_label() {
        let a = "# HELP freestar_soc SoC.\n# TYPE freestar_soc gauge\nfreestar_soc 41\n";
        let b = "# HELP freestar_soc SoC.\n# TYPE freestar_soc gauge\nfreestar_soc 43\n";
        let want = "# HELP freestar_soc SoC.\n# TYPE freestar_soc gauge\nfreestar_soc{daemon=\"stackd\"} 41\nfreestar_soc{daemon=\"camerad\"} 43\n";
        assert_eq!(merge(&[part("stackd", a), part("camerad", b)]), want);
    }

    #[test]
    fn labelled_counters_and_histograms_get_the_daemon_label_first() {
        let t = "# HELP freestar_n_total N.\n# TYPE freestar_n_total counter\nfreestar_n_total{result=\"stacked\",reason=\"\"} 3\n\
# HELP freestar_t_seconds T.\n# TYPE freestar_t_seconds histogram\nfreestar_t_seconds_bucket{stage=\"solve\",le=\"0.5\"} 1\nfreestar_t_seconds_bucket{stage=\"solve\",le=\"+Inf\"} 2\n\
freestar_t_seconds_sum{stage=\"solve\"} 1.5\nfreestar_t_seconds_count{stage=\"solve\"} 2\n";
        let want = "# HELP freestar_n_total N.\n# TYPE freestar_n_total counter\nfreestar_n_total{daemon=\"stackd\",result=\"stacked\",reason=\"\"} 3\n\
# HELP freestar_t_seconds T.\n# TYPE freestar_t_seconds histogram\nfreestar_t_seconds_bucket{daemon=\"stackd\",stage=\"solve\",le=\"0.5\"} 1\n\
freestar_t_seconds_bucket{daemon=\"stackd\",stage=\"solve\",le=\"+Inf\"} 2\nfreestar_t_seconds_sum{daemon=\"stackd\",stage=\"solve\"} 1.5\n\
freestar_t_seconds_count{daemon=\"stackd\",stage=\"solve\"} 2\n";
        assert_eq!(merge(&[part("stackd", t)]), want);
    }

    #[test]
    fn spaces_and_braces_inside_a_label_value_are_left_alone() {
        let t = "# HELP freestar_y_total Y.\n# TYPE freestar_y_total counter\nfreestar_y_total{reason=\"a b{c}\"} 1\n";
        assert!(merge(&[part("x", t)]).contains("freestar_y_total{daemon=\"x\",reason=\"a b{c}\"} 1\n"));
    }

    #[test]
    fn a_family_seen_again_from_a_later_daemon_goes_under_its_first_header() {
        let a = "# HELP freestar_a A.\n# TYPE freestar_a gauge\nfreestar_a 1\n# HELP freestar_b B.\n# TYPE freestar_b gauge\nfreestar_b 2\n";
        let b = "# HELP freestar_a A.\n# TYPE freestar_a gauge\nfreestar_a 3\n";
        let want = "# HELP freestar_a A.\n# TYPE freestar_a gauge\nfreestar_a{daemon=\"p\"} 1\nfreestar_a{daemon=\"q\"} 3\n\
# HELP freestar_b B.\n# TYPE freestar_b gauge\nfreestar_b{daemon=\"p\"} 2\n";
        assert_eq!(merge(&[part("p", a), part("q", b)]), want);
    }

    #[test]
    fn fetch_returns_the_body_of_a_live_source() {
        let r = Registry::new();
        r.gauge("freestar_live", "Live.", &[]).set(7.0);
        let addr = crate::serve(r, "127.0.0.1:0").unwrap();
        let body = fetch(addr, LIMIT).expect("a live source answers");
        assert!(body.contains("freestar_live 7\n"), "{body}");
    }

    #[test]
    fn a_closed_port_is_none_at_once() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        drop(l);
        let t0 = Instant::now();
        assert!(fetch(addr, LIMIT).is_none());
        assert!(t0.elapsed() < Duration::from_millis(300));
    }

    #[test]
    fn a_source_that_never_answers_is_none_within_the_limit() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let t0 = Instant::now();
        assert!(fetch(addr, LIMIT).is_none());
        let took = t0.elapsed();
        assert!(took >= Duration::from_millis(400) && took < Duration::from_millis(1500), "{took:?}");
        drop(l);
    }

    #[test]
    fn the_aggregated_port_serves_own_and_live_sources_and_skips_dead_ones() {
        let src = Registry::new();
        src.gauge("freestar_soc", "SoC.", &[]).set(41.0);
        let live = crate::serve(src, "127.0.0.1:0").unwrap();
        let dead = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap()
        };
        let own = Registry::new();
        own.gauge("freestar_battery_percent", "Battery.", &[]).set(26.0);
        own.gauge("freestar_soc", "SoC.", &[]).set(30.0);
        let addr = serve_aggregated(own, "127.0.0.1:0", "system", vec![("stackd".into(), live), ("camerad".into(), dead)]).unwrap();
        let t0 = Instant::now();
        let body = fetch(addr, Duration::from_secs(2)).expect("the aggregated port answers");
        assert!(t0.elapsed() < Duration::from_secs(1), "a dead source must not slow the scrape");
        for want in ["freestar_battery_percent{daemon=\"system\"} 26\n", "freestar_soc{daemon=\"system\"} 30\n", "freestar_soc{daemon=\"stackd\"} 41\n"] {
            assert!(body.contains(want), "missing {want:?} in {body}");
        }
        assert_eq!(body.matches("# TYPE freestar_soc ").count(), 1, "{body}");
        assert!(!body.contains("camerad"), "{body}");
    }
}
