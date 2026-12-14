//! `freestar-focus`: read or move the focuser through the open `eaf` driver. A command, not a service. The stock imager must be stopped
//! (it also drives `/dev/eaf-misc`, and the position file is shared).
//!   freestar-focus status
//!   freestar-focus move POSITION        (0 to 2600; the position is stock's, in `~/.ZWO/eaf.xml`)

use freestar_imaging::focus::Focuser;
use freestar_imaging::focuser::{EafDevice, EafFocuser, EafXml, MAX_POSITION, MIN_POSITION};
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: freestar-focus [--xml FILE] [--device NODE] status | move POSITION";

#[derive(Debug, PartialEq)]
enum Command {
    Status,
    Move(i64),
}

struct Args {
    xml: PathBuf,
    device: String,
    command: Command,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut xml = PathBuf::from("/home/pi/.ZWO/eaf.xml");
    let mut device = "/dev/eaf-misc".to_string();
    let mut rest = vec![];
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--xml" => xml = PathBuf::from(it.next().ok_or("--xml needs a file")?),
            "--device" => device = it.next().ok_or("--device needs a node")?.clone(),
            _ => rest.push(a.as_str()),
        }
    }
    let command = match rest.as_slice() {
        ["status"] => Command::Status,
        ["move", p] => {
            let p: i64 = p.parse().map_err(|_| "POSITION must be a whole number".to_string())?;
            if !(MIN_POSITION..=MAX_POSITION).contains(&p) {
                return Err(format!("POSITION must be {MIN_POSITION} to {MAX_POSITION}"));
            }
            Command::Move(p)
        }
        _ => return Err(USAGE.to_string()),
    };
    Ok(Args { xml, device, command })
}

/// The one JSON line a move prints: where it was, where it was sent, where it is now, and whether the driver said ok.
fn move_report(from: Option<i64>, to: i64, now: Option<i64>, ok: bool) -> String {
    format!("{{\"from\": {from:?}, \"to\": {to}, \"now\": {now:?}, \"ok\": {ok}}}")
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a = match parse(&args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let eaf = match EafDevice::open(&a.device) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("freestar-focus: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut f = EafFocuser::new(eaf, EafXml(a.xml));
    let before = f.position();
    match a.command {
        Command::Status => match before {
            Ok(p) => println!("{{\"position\": {p}}}"),
            Err(e) => {
                eprintln!("freestar-focus: {e}");
                return ExitCode::FAILURE;
            }
        },
        Command::Move(target) => {
            let r = f.move_to(target);
            let after = f.position();
            println!("{}", move_report(before.ok(), target, after.ok(), r.is_ok()));
            if let Err(e) = r {
                eprintln!("freestar-focus: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(a: &[&str]) -> Result<Args, String> {
        parse(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn status_and_move_parse_with_the_defaults() {
        let a = p(&["status"]).unwrap();
        assert_eq!(a.command, Command::Status);
        assert_eq!(a.device, "/dev/eaf-misc");
        assert_eq!(p(&["move", "1663"]).unwrap().command, Command::Move(1663));
    }

    #[test]
    fn a_position_outside_the_travel_or_not_a_number_is_refused() {
        assert!(p(&["move", "2601"]).is_err());
        assert!(p(&["move", "-1"]).is_err());
        assert!(p(&["move", "abc"]).is_err());
        assert!(p(&["move"]).is_err());
        assert!(p(&["spin"]).is_err());
    }

    #[test]
    fn a_move_report_shows_unreadable_positions_as_none() {
        assert_eq!(move_report(Some(1000), 1663, Some(1663), true), r#"{"from": Some(1000), "to": 1663, "now": Some(1663), "ok": true}"#);
        assert_eq!(move_report(None, 5, None, false), r#"{"from": None, "to": 5, "now": None, "ok": false}"#);
    }

    #[test]
    fn the_file_and_device_can_be_given() {
        let a = p(&["--xml", "/x.xml", "--device", "/dev/null", "status"]).unwrap();
        assert_eq!((a.xml, a.device), (PathBuf::from("/x.xml"), "/dev/null".to_string()));
    }
}
