use crate::{Registry, Value};
use std::fmt::Write;
use std::sync::atomic::Ordering::Relaxed;

fn escape(v: &str) -> String {
    v.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")
}

fn labels(base: &[(&'static str, String)], extra: Option<(&str, String)>) -> String {
    let mut parts: Vec<String> = base.iter().map(|(k, v)| format!("{k}=\"{}\"", escape(v))).collect();
    if let Some((k, v)) = extra {
        parts.push(format!("{k}=\"{}\"", escape(&v)));
    }
    if parts.is_empty() { String::new() } else { format!("{{{}}}", parts.join(",")) }
}

pub fn render(r: &Registry) -> String {
    let all = r.series.lock().unwrap_or_else(|e| e.into_inner());
    let mut names: Vec<&'static str> = Vec::new();
    for s in all.iter() {
        if !names.contains(&s.name) {
            names.push(s.name);
        }
    }
    let mut out = String::new();
    for name in names {
        let mut first = true;
        for s in all.iter().filter(|s| s.name == name) {
            if first {
                let kind = match s.value {
                    Value::Counter(_) => "counter",
                    Value::Gauge(_) => "gauge",
                    Value::Histogram(_) => "histogram",
                };
                let _ = writeln!(out, "# HELP {name} {}\n# TYPE {name} {kind}", s.help);
                first = false;
            }
            match &s.value {
                Value::Counter(c) => {
                    let _ = writeln!(out, "{name}{} {}", labels(&s.labels, None), c.get());
                }
                Value::Gauge(g) => {
                    let _ = writeln!(out, "{name}{} {}", labels(&s.labels, None), g.get());
                }
                Value::Histogram(h) => {
                    let h = &*h.0;
                    let mut cumulative = 0;
                    for (i, b) in h.bounds.iter().enumerate() {
                        cumulative += h.buckets[i].load(Relaxed);
                        let _ = writeln!(out, "{name}_bucket{} {cumulative}", labels(&s.labels, Some(("le", b.to_string()))));
                    }
                    let count = h.count.load(Relaxed);
                    let _ = writeln!(out, "{name}_bucket{} {count}", labels(&s.labels, Some(("le", "+Inf".into()))));
                    let _ = writeln!(out, "{name}_sum{} {}", labels(&s.labels, None), f64::from_bits(h.sum_bits.load(Relaxed)));
                    let _ = writeln!(out, "{name}_count{} {count}", labels(&s.labels, None));
                }
            }
        }
    }
    out
}
