//! Metrics for Freestar's daemons: counters, gauges and histograms, rendered as Prometheus text and served on request.
pub mod aggregate;
pub mod power;
mod render;
mod serve;
mod trace;

pub use serve::{serve, serve_or_warn};
pub use trace::{Span, Tracer};

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

pub(crate) type Labels = Vec<(&'static str, String)>;

#[derive(Clone)]
pub struct Counter(Arc<AtomicU64>);
#[derive(Clone)]
pub struct Gauge(Arc<AtomicU64>);
#[derive(Clone)]
pub struct Histogram(pub(crate) Arc<HistInner>);

pub(crate) struct HistInner {
    pub(crate) bounds: &'static [f64],
    /// One count per bound (not cumulative); values above the last bound only reach `count`.
    pub(crate) buckets: Vec<AtomicU64>,
    pub(crate) count: AtomicU64,
    pub(crate) sum_bits: AtomicU64,
}

pub(crate) enum Value {
    Counter(Counter),
    Gauge(Gauge),
    Histogram(Histogram),
}

pub(crate) struct Series {
    pub(crate) name: &'static str,
    pub(crate) help: &'static str,
    pub(crate) labels: Labels,
    pub(crate) value: Value,
}

#[derive(Default)]
pub struct Registry {
    pub(crate) series: Mutex<Vec<Series>>,
}

impl Counter {
    pub fn inc(&self) {
        self.add(1);
    }
    pub fn add(&self, n: u64) {
        self.0.fetch_add(n, Relaxed);
    }
    pub(crate) fn get(&self) -> u64 {
        self.0.load(Relaxed)
    }
}

impl Gauge {
    pub fn set(&self, v: f64) {
        self.0.store(v.to_bits(), Relaxed);
    }
    pub(crate) fn get(&self) -> f64 {
        f64::from_bits(self.0.load(Relaxed))
    }
}

impl Histogram {
    pub fn observe(&self, v: f64) {
        // one of these would leave the sum unreadable for the life of the daemon
        if !v.is_finite() {
            return;
        }
        let h = &*self.0;
        if let Some(i) = h.bounds.iter().position(|b| v <= *b) {
            h.buckets[i].fetch_add(1, Relaxed);
        }
        h.count.fetch_add(1, Relaxed);
        let mut old = h.sum_bits.load(Relaxed);
        while let Err(seen) = h.sum_bits.compare_exchange_weak(old, (f64::from_bits(old) + v).to_bits(), Relaxed, Relaxed) {
            old = seen;
        }
    }
}

impl Registry {
    pub fn new() -> Arc<Registry> {
        Arc::new(Registry::default())
    }

    fn find_or_add(&self, name: &'static str, help: &'static str, labels: &[(&'static str, &str)], make: impl FnOnce() -> Value) -> Value {
        let labels: Labels = labels.iter().map(|(k, v)| (*k, v.to_string())).collect();
        let mut all = self.series.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = all.iter().find(|s| s.name == name && s.labels == labels) {
            return match &s.value {
                Value::Counter(c) => Value::Counter(c.clone()),
                Value::Gauge(g) => Value::Gauge(g.clone()),
                Value::Histogram(h) => Value::Histogram(h.clone()),
            };
        }
        let value = make();
        let copy = match &value {
            Value::Counter(c) => Value::Counter(c.clone()),
            Value::Gauge(g) => Value::Gauge(g.clone()),
            Value::Histogram(h) => Value::Histogram(h.clone()),
        };
        all.push(Series { name, help, labels, value });
        copy
    }

    /// A counter series; asking again for the same name and labels gives the same series.
    pub fn counter(&self, name: &'static str, help: &'static str, labels: &[(&'static str, &str)]) -> Counter {
        match self.find_or_add(name, help, labels, || Value::Counter(Counter(Arc::new(AtomicU64::new(0))))) {
            Value::Counter(c) => c,
            _ => panic!("{name} is registered as another kind"),
        }
    }

    pub fn gauge(&self, name: &'static str, help: &'static str, labels: &[(&'static str, &str)]) -> Gauge {
        match self.find_or_add(name, help, labels, || Value::Gauge(Gauge(Arc::new(AtomicU64::new(0f64.to_bits()))))) {
            Value::Gauge(g) => g,
            _ => panic!("{name} is registered as another kind"),
        }
    }

    pub fn histogram(&self, name: &'static str, help: &'static str, labels: &[(&'static str, &str)], bounds: &'static [f64]) -> Histogram {
        let make = || {
            Value::Histogram(Histogram(Arc::new(HistInner {
                bounds,
                buckets: bounds.iter().map(|_| AtomicU64::new(0)).collect(),
                count: AtomicU64::new(0),
                sum_bits: AtomicU64::new(0f64.to_bits()),
            })))
        };
        match self.find_or_add(name, help, labels, make) {
            Value::Histogram(h) => h,
            _ => panic!("{name} is registered as another kind"),
        }
    }

    /// Prometheus text exposition 0.0.4.
    pub fn render(&self) -> String {
        render::render(self)
    }
}

#[cfg(test)]
mod tests;

/// `value` when it is one of `set`, else `"other"`: spans take only `&'static str`, so a method name a client sent reaches one only
/// through a fixed set like this, and an unknown or hostile name never does.
pub fn known(value: &str, set: &[&'static str]) -> &'static str {
    set.iter().find(|k| **k == value).copied().unwrap_or("other")
}
