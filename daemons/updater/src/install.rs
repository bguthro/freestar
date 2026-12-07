// SPDX-License-Identifier: GPL-3.0-or-later
//! The bridge to Freestar's own gate and installer. The daemon never parses a
//! package: it asks `freestar install PKG --check`, then runs
//! `freestar install PKG --no-reboot`, then reboots (design §5.3).
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, PartialEq)]
pub enum Verdict {
    Freestar,
    /// A ZWO package, or anything the gate refuses; the text goes to the client.
    Refused(String),
}

pub trait Installer: Send + Sync {
    fn check(&self, pkg: &Path) -> Verdict;
    fn install(&self, pkg: &Path) -> Result<(), String>;
    fn reboot(&self) -> Result<(), String>;
}

pub struct CommandInstaller {
    pub freestar: PathBuf,
    /// Run as `<systemctl> reboot`; a parameter so tests never reboot the machine they run on.
    pub systemctl: PathBuf,
    /// How long `freestar install PKG --check` may run before it is killed and the package refused.
    pub check_timeout: Duration,
}

fn first_line(s: &[u8]) -> String {
    let t = String::from_utf8_lossy(s);
    let l = t.lines().next().unwrap_or("").trim();
    l.chars().take(200).collect()
}

impl Installer for CommandInstaller {
    fn check(&self, pkg: &Path) -> Verdict {
        let mut child = match Command::new(&self.freestar)
            .arg("install")
            .arg(pkg)
            .arg("--check")
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(c) => c,
            Err(e) => return Verdict::Refused(format!("cannot run freestar: {e}")),
        };
        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if start.elapsed() >= self.check_timeout => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Verdict::Refused("the package check timed out".to_string());
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                Err(e) => return Verdict::Refused(format!("cannot run freestar: {e}")),
            }
        }
        let out = match child.wait_with_output() {
            Ok(o) => o,
            Err(e) => return Verdict::Refused(format!("cannot run freestar: {e}")),
        };
        let line = first_line(&out.stdout);
        match line.split_once(' ') {
            Some(("freestar", _)) if out.status.success() => Verdict::Freestar,
            Some((_, why)) => Verdict::Refused(why.to_string()),
            None => Verdict::Refused("the package check failed".to_string()),
        }
    }

    fn install(&self, pkg: &Path) -> Result<(), String> {
        let out = Command::new(&self.freestar)
            .arg("install")
            .arg(pkg)
            .arg("--no-reboot")
            .output()
            .map_err(|e| format!("cannot run freestar: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            let e = first_line(&out.stderr);
            Err(if e.is_empty() { "the install failed".to_string() } else { e })
        }
    }

    fn reboot(&self) -> Result<(), String> {
        let out = Command::new(&self.systemctl)
            .arg("reboot")
            .output()
            .map_err(|e| format!("cannot run systemctl: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            let e = first_line(&out.stderr);
            Err(if e.is_empty() { "the reboot failed".to_string() } else { e })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn fake(body: &str) -> (PathBuf, PathBuf) {
        let d = std::env::temp_dir().join(format!("fsu-inst-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("freestar");
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        (d, p)
    }

    #[test]
    fn check_reads_the_one_line_verdict() {
        let (d, p) = fake("[ \"$3\" = --check ] && echo 'freestar Freestar release 0.3.1'");
        assert_eq!(CommandInstaller { freestar: p, systemctl: PathBuf::from("/nonexistent"), check_timeout: Duration::from_secs(30) }.check(Path::new("/x")), Verdict::Freestar);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn check_passes_on_the_reason_for_a_refusal() {
        let (d, p) = fake("echo 'zwo a ZWO firmware package: refused'; exit 1");
        let v = CommandInstaller { freestar: p, systemctl: PathBuf::from("/nonexistent"), check_timeout: Duration::from_secs(30) }.check(Path::new("/x"));
        assert_eq!(v, Verdict::Refused("a ZWO firmware package: refused".into()));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_freestar_line_with_a_failing_exit_is_still_a_refusal() {
        let (d, p) = fake("echo 'freestar fine'; exit 1");
        assert!(matches!(CommandInstaller { freestar: p, systemctl: PathBuf::from("/nonexistent"), check_timeout: Duration::from_secs(30) }.check(Path::new("/x")), Verdict::Refused(_)));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_missing_freestar_is_a_refusal_not_a_crash() {
        let i = CommandInstaller { freestar: PathBuf::from("/nonexistent/freestar"), systemctl: PathBuf::from("/nonexistent"), check_timeout: Duration::from_secs(30) };
        assert!(matches!(i.check(Path::new("/x")), Verdict::Refused(_)));
        assert!(i.install(Path::new("/x")).is_err());
    }

    #[test]
    fn a_check_that_hangs_is_killed_and_refused() {
        let (d, p) = fake("sleep 30");
        let i = CommandInstaller { freestar: p, systemctl: PathBuf::from("/nonexistent"), check_timeout: Duration::from_millis(500) };
        let t = Instant::now();
        let v = i.check(Path::new("/x"));
        assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
        assert_eq!(v, Verdict::Refused("the package check timed out".into()));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_failing_reboot_is_an_error_a_working_one_is_not() {
        let (d, p) = fake("exit 0");
        let bad = d.join("systemctl-bad");
        std::fs::write(&bad, "#!/bin/sh\necho 'Failed to reboot' >&2\nexit 1\n").unwrap();
        std::fs::set_permissions(&bad, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mk = |sc: PathBuf| CommandInstaller { freestar: p.clone(), systemctl: sc, check_timeout: Duration::from_secs(5) };
        assert_eq!(mk(bad).reboot().unwrap_err(), "Failed to reboot");
        assert!(mk(p.clone()).reboot().is_ok()); // any script that exits 0
        assert!(mk(PathBuf::from("/nonexistent")).reboot().is_err());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn install_runs_without_a_reboot_and_reports_stderr() {
        let (d, p) = fake("[ \"$3\" = --no-reboot ] || exit 9; echo 'freestar install: no space' >&2; exit 1");
        let e = CommandInstaller { freestar: p, systemctl: PathBuf::from("/nonexistent"), check_timeout: Duration::from_secs(30) }.install(Path::new("/x")).unwrap_err();
        assert_eq!(e, "freestar install: no space");
        let _ = std::fs::remove_dir_all(d);
    }
}
