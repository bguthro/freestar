// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::mount::tests::fake;

fn clock() -> Clock {
    Clock { year: 2026, month: 12, day: 8, hour: 19, minute: 0, second: 5, west_minutes: 300 }
}

fn script() -> Vec<(&'static str, Option<&'static str>)> {
    vec![
        (":GV#", Some("2.3.9#")),
        (":GP#", Some("S50#")),
        (":GVT#", Some("15:38:51#")),
        (":SH0#", Some("1")),
        (":SG+05:00#", Some("1")),
        (":SC12/08/26#", Some("1")),
        (":SL19:00:05#", Some("1")),
        (":St+10*30'00#", Some("1")),
        (":Sg+020*15'00#", Some("1")),
    ]
}

#[test]
fn the_stock_start_up_sequence_in_the_recorded_order() {
    // docs/validation/guider-on-unit.md, "Stock boot, firmware 10.03"
    let (m, f) = fake(&script());
    let site = Some((10.5, -20.25)); // east-positive longitude, as the config holds it
    run(&m, site, clock, 3, Duration::from_millis(1)).unwrap();
    let sent: Vec<String> = f.log.lock().unwrap().clone();
    assert_eq!(sent, [":GV#", ":GP#", ":GVT#", ":SH0#", ":SG+05:00#", ":SC12/08/26#", ":SL19:00:05#", ":St+10*30'00#", ":Sg+020*15'00#"]);
}

#[test]
fn without_a_site_no_site_is_sent_and_a_zero_offset_is_plus_zero() {
    let mut sc = script();
    sc.push((":SG+00:00#", Some("1")));
    let (m, f) = fake(&sc);
    let c = Clock { west_minutes: 0, ..clock() };
    run(&m, None, || c, 3, Duration::from_millis(1)).unwrap();
    let sent = f.log.lock().unwrap().clone();
    assert!(sent.contains(&":SG+00:00#".to_string()), "{sent:?}");
    assert!(!sent.iter().any(|c| c.starts_with(":St") || c.starts_with(":Sg")), "{sent:?}");
}

#[test]
fn an_east_zone_is_a_negative_west_offset() {
    assert_eq!(offset_text(-90), "-01:30");
    assert_eq!(offset_text(300), "+05:00");
}

#[test]
fn it_gives_up_when_the_mount_never_answers_version() {
    let (m, f) = fake(&[]);
    assert_eq!(run(&m, None, clock, 3, Duration::from_millis(1)), Err(StartupError::NoAnswer));
    assert_eq!(f.log.lock().unwrap().iter().filter(|c| *c == ":GV#").count(), 3);
}

#[test]
fn a_refused_time_or_site_is_an_error() {
    let mut s = script();
    s.retain(|(k, _)| *k != ":SL19:00:05#");
    s.push((":SL19:00:05#", Some("0")));
    let (m, _f) = fake(&s);
    assert_eq!(run(&m, None, clock, 3, Duration::from_millis(1)), Err(StartupError::Refused));
}

#[test]
fn the_clock_is_read_after_the_mount_has_answered_not_before() {
    // review: a reading taken before a 26 s wait set the mount's clock 26 s behind
    let (m, f) = fake(&script());
    let log = f.log.clone();
    let seen = std::cell::Cell::new(usize::MAX);
    run(&m, None, || { seen.set(log.lock().unwrap().len()); clock() }, 3, Duration::from_millis(1)).unwrap();
    assert!(seen.get() >= 1, "the clock was read before :GV# was sent");
}

#[test]
fn a_refused_command_stops_the_retries_but_a_silent_mount_keeps_them_going() {
    let mut s = script();
    s.retain(|(k, _)| *k != ":SL19:00:05#");
    s.push((":SL19:00:05#", Some("0")));
    let (m, f) = fake(&s);
    let out = run_until_done(&m, None, clock, 3, Duration::from_millis(1), Duration::from_millis(1), Some(2));
    assert_eq!(out, Err(StartupError::Refused));
    assert_eq!(f.log.lock().unwrap().iter().filter(|c| *c == ":SH0#").count(), 1, "a refusal is not retried");
    let (m, f) = fake(&[]);
    let out = run_until_done(&m, None, clock, 2, Duration::from_millis(1), Duration::from_millis(1), Some(3));
    assert_eq!(out, Err(StartupError::NoAnswer));
    assert_eq!(f.log.lock().unwrap().iter().filter(|c| *c == ":GV#").count(), 6, "three rounds of two tries");
}
