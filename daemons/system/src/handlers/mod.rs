// SPDX-License-Identifier: GPL-3.0-or-later
//! The handlers, one file per classification group. `answer` methods (`info`, `time`): Freestar replies itself, from
//! host facts only, and stock never sees the request. `write_through` methods (`settings`): stock has already taken
//! the request and replied 0, and Freestar keeps the owned values. Every path a handler reads is in `Paths`, so tests
//! can point at temp files.
use crate::classification::Classification;
use crate::server::{register, Handler};
use std::path::PathBuf;

pub mod info;
pub mod settings;
pub mod time;

/// The files the handlers read.
#[derive(Clone, Debug)]
pub struct Paths {
    /// `pi_get_time`'s `time_zone`, sent without its trailing line end.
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

/// Every `write_through` handler, by method name, each built from its classification entry's owned members.
pub fn write_throughs(cls: &Classification) -> Vec<(String, Box<dyn Handler>)> {
    let mut out: Vec<(String, Box<dyn Handler>)> = Vec::new();
    for (name, owned, _) in cls.write_throughs() {
        match name {
            "set_setting" => out.push((name.to_owned(), Box::new(settings::SetSetting { owned: owned.to_vec() }))),
            // no handler: the server answers 103 "not built"
            _ => crate::warn_once("write-through-unbuilt", &format!("write-through {name} has no handler (logged once)")),
        }
    }
    out
}

/// Puts every handler in the table `Router::from_registry` copies; call it before building the router.
pub fn register_all(paths: &Paths, cls: &Classification) {
    for (name, h) in all(paths) {
        register(name, h);
    }
    for (name, h) in write_throughs(cls) {
        register(&name, h);
    }
}

#[cfg(test)]
#[path = "handlers_tests.rs"]
mod tests;
