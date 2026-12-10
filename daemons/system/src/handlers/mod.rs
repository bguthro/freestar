// SPDX-License-Identifier: GPL-3.0-or-later
//! The `answer` methods: Freestar replies itself, from host facts only, and stock never sees the request. One file
//! per classification group (`info`, `time`). Every path a handler reads is in `Paths`, so tests can point at temp
//! files.
use crate::server::{register, Handler};
use std::path::PathBuf;

pub mod info;
pub mod time;

/// The files the handlers read.
#[derive(Clone, Debug)]
pub struct Paths {
    /// `pi_get_time`'s `time_zone`, sent raw.
    pub timezone: PathBuf,
    /// `need_reboot` is true while this exists.
    pub reboot_marker: PathBuf,
}

impl Default for Paths {
    fn default() -> Self {
        Paths { timezone: PathBuf::from("/etc/timezone"), reboot_marker: PathBuf::from("/tmp/zwo/mini_boot_updated") }
    }
}

/// Every `answer` handler, by method name.
pub fn all(paths: &Paths) -> Vec<(&'static str, Box<dyn Handler>)> {
    vec![
        ("test_connection", Box::new(info::TestConnection)),
        ("test", Box::new(info::Test)),
        ("need_reboot", Box::new(info::NeedReboot { marker: paths.reboot_marker.clone() })),
        ("get_power_supply", Box::new(info::GetPowerSupply)),
        ("pi_get_time", Box::new(time::PiGetTime::new(paths.timezone.clone()))),
    ]
}

/// Puts every handler in the table `Router::from_registry` copies; call it before building the router.
pub fn register_all(paths: &Paths) {
    for (name, h) in all(paths) {
        register(name, h);
    }
}

#[cfg(test)]
#[path = "handlers_tests.rs"]
mod tests;
