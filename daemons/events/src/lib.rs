// SPDX-License-Identifier: GPL-3.0-or-later
//! One constructor per event shape the daemons send. A constructor returns the event as a `serde_json::Value` without `Timestamp`:
//! the sender adds it. `samples()` builds one event per constructor from made-up arguments; `tools/tests/test_events_crate.py` checks
//! each against the spec's schema, and the test below makes sure no constructor lacks a sample.
use serde_json::Value;

pub mod goto;
pub mod guiding;
pub mod stack;
pub mod system;
pub mod updater;
pub mod view;

/// One sample per constructor: `("module::function", event)`.
pub fn samples() -> Vec<(&'static str, Value)> {
    vec![]
}

#[cfg(test)]
mod tests {
    use super::samples;

    #[test]
    fn every_constructor_has_a_sample() {
        let names: Vec<&str> = samples().iter().map(|(n, _)| *n).collect();
        for (module, src) in [
            ("goto", include_str!("goto.rs")),
            ("guiding", include_str!("guiding.rs")),
            ("stack", include_str!("stack.rs")),
            ("system", include_str!("system.rs")),
            ("updater", include_str!("updater.rs")),
            ("view", include_str!("view.rs")),
        ] {
            for line in src.lines().filter(|l| l.starts_with("pub fn ")) {
                let name = line["pub fn ".len()..].split(['(', '<']).next().unwrap();
                assert!(names.contains(&format!("{module}::{name}").as_str()), "{module}::{name} has no sample");
            }
        }
    }
}
