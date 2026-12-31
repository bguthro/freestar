// SPDX-License-Identifier: GPL-3.0-or-later
//! Freestar's ASCOM Alpaca server, from the public specification (https://ascom-standards.org/api/).
pub mod alpaca;
pub mod camera;
pub mod config;
pub mod control;
pub mod http;
pub mod server;
pub mod guider;
pub mod telescope;
pub mod common;
pub mod daemon;
pub mod focuser;
pub mod switch;
pub mod wheel;
