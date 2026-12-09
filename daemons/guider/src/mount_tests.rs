// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// A scripted mount on the far end of a socketpair: it splits input on `#`, logs each command and answers
/// from `script` (`None` = stay silent, so the driver's read times out).
pub struct FakeMount {
    pub log: Arc<Mutex<Vec<String>>>,
}

pub fn fake(script: &[(&str, Option<&str>)]) -> (Mount, FakeMount) {
    let (a, mut b) = UnixStream::pair().unwrap();
    let script: HashMap<String, Option<String>> = script.iter().map(|(k, v)| (k.to_string(), v.map(|s| s.to_string()))).collect();
    let log = Arc::new(Mutex::new(Vec::new()));
    let l = log.clone();
    std::thread::spawn(move || {
        let mut pending = String::new();
        let mut buf = [0u8; 256];
        loop {
            let n = match b.read(&mut buf) {
                Ok(0) | Err(_) => return,
                Ok(n) => n,
            };
            pending.push_str(&String::from_utf8_lossy(&buf[..n]));
            while let Some(i) = pending.find('#') {
                let cmd: String = pending.drain(..=i).collect();
                l.lock().unwrap().push(cmd.clone());
                if let Some(Some(reply)) = script.get(&cmd) {
                    let _ = b.write_all(reply.as_bytes());
                }
            }
        }
    });
    (Mount::new(Some(Box::new(StreamSerial(a)))).with_timeout(Duration::from_millis(150)), FakeMount { log })
}

#[test]
fn parses_the_observed_coordinate_shapes() {
    assert!((parse_hms("03:11:16").unwrap() - 3.187778).abs() < 1e-6);
    assert!((parse_dms("-90*00:00").unwrap() + 90.0).abs() < 1e-9);
    assert!((parse_dms("-42*30:01").unwrap() + 42.500278).abs() < 1e-6);
    assert_eq!(parse_dms("000*00:00"), Some(0.0));
    assert!((parse_dms("-00*30:00").unwrap() + 0.5).abs() < 1e-9, "the sign survives a zero degree field");
    assert_eq!(parse_dms("garbage"), None);
    assert_eq!(parse_hms("12:xx:00"), None);
}

#[test]
fn equ_coord_writes_the_observed_commands_and_drains_the_extra_replies() {
    // the three commands arrive in one write, so the fake answers by whole write rather than by `#`
    let (m2, f2) = {
        let (a, mut b) = UnixStream::pair().unwrap();
        let log = Arc::new(Mutex::new(Vec::new()));
        let l = log.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 64];
            loop {
                let n = match b.read(&mut buf) {
                    Ok(0) | Err(_) => return,
                    Ok(n) => n,
                };
                let s = String::from_utf8_lossy(&buf[..n]).into_owned();
                l.lock().unwrap().push(s.clone());
                if s == ":GR#" {
                    let _ = b.write_all(b"03:11:16#");
                } else if s == ":GD#:GFR2#:GFD2#" {
                    let _ = b.write_all(b"-90*00:00#0#-3686400#");
                }
            }
        });
        (Mount::new(Some(Box::new(StreamSerial(a)))).with_timeout(Duration::from_millis(150)), FakeMount { log })
    };
    let (ra, dec) = m2.equ_coord().unwrap();
    assert!((ra - 3.187778).abs() < 1e-6 && (dec + 90.0).abs() < 1e-9);
    assert_eq!(*f2.log.lock().unwrap(), vec![":GR#".to_string(), ":GD#:GFR2#:GFD2#".to_string()]);
}

#[test]
fn horiz_coord_uses_ga_then_gz() {
    let (m, f) = fake(&[(":GA#", Some("-42*30:01#")), (":GZ#", Some("000*00:00#"))]);
    let (alt, az) = m.horiz_coord().unwrap();
    assert!((alt + 42.500278).abs() < 1e-6 && az == 0.0);
    assert_eq!(*f.log.lock().unwrap(), vec![":GA#", ":GZ#"]);
}

#[test]
fn a_silent_mount_times_out_with_519_and_the_next_request_still_works() {
    let (m, _f) = fake(&[(":GA#", None), (":GU#", Some("n01#"))]);
    let e = m.horiz_coord().unwrap_err();
    assert_eq!(e, MountError::Read);
    assert_eq!(e.failure(), (519, "FD read error".to_string()));
    assert_eq!(m.status().unwrap(), "n01");
}

#[test]
fn garbage_without_a_terminator_is_a_buffer_error_not_a_hang() {
    let (m, _f) = fake(&[(":GU#", Some("xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"))]);
    assert_eq!(m.status().unwrap_err(), MountError::BufferFull);
    assert_eq!(MountError::BufferFull.failure().0, 248);
}

#[test]
fn device_errors_map_per_the_spec() {
    let (m, _f) = fake(&[(":GAT#", Some("e5#"))]);
    assert_eq!(m.tracking_reason().unwrap(), Err((270, "below horizon")));
    let (m, _f) = fake(&[(":GAT#", Some("e13#"))]);
    assert_eq!(m.tracking_reason().unwrap(), Err((527, "alt exceed limit")));
    let (m, _f) = fake(&[(":GAT#", Some("e99#"))]);
    assert_eq!(m.tracking_reason().unwrap(), Err((207, "fail to operate")));
    let (m, _f) = fake(&[(":GAT#", Some("1#"))]);
    assert_eq!(m.tracking_reason().unwrap(), Ok(()));
}

#[test]
fn no_link_is_315_and_nothing_is_written() {
    let m = Mount::new(None);
    assert!(!m.is_connected());
    assert_eq!(m.status().unwrap_err().failure(), (315, "mount is not connected".to_string()));
}

#[test]
fn a_closed_link_fails_the_write_or_read_cleanly() {
    let (a, b) = UnixStream::pair().unwrap();
    drop(b);
    let m = Mount::new(Some(Box::new(StreamSerial(a)))).with_timeout(Duration::from_millis(100));
    assert!(matches!(m.status().unwrap_err(), MountError::Write | MountError::Read));
}

#[test]
fn pier_side_and_tracking_mode() {
    let (m, _f) = fake(&[(":Gm#", Some("E#")), (":GT#", Some("2#"))]);
    assert_eq!(m.pier_side().unwrap(), Some(false));
    assert_eq!(m.tracking_mode_index().unwrap(), 2);
    let (m, _f) = fake(&[(":Gm#", Some("?#"))]);
    assert_eq!(m.pier_side().unwrap(), None);
}

#[test]
fn disconnect_reopens_on_the_next_request_when_there_is_an_opener() {
    let opens = Arc::new(Mutex::new(0));
    let o = opens.clone();
    let opener: Opener = Box::new(move || {
        *o.lock().unwrap() += 1;
        let (a, mut b) = UnixStream::pair()?;
        std::thread::spawn(move || {
            let mut buf = [0u8; 16];
            while let Ok(n) = b.read(&mut buf) {
                if n == 0 || b.write_all(b"n01#").is_err() {
                    return;
                }
            }
        });
        Ok(Box::new(StreamSerial(a)) as Box<dyn Serial>)
    });
    let m = Mount::new(None).with_opener(opener).with_timeout(Duration::from_millis(200));
    assert_eq!(m.status().unwrap(), "n01");
    m.disconnect();
    assert_eq!(m.status().unwrap(), "n01");
    assert_eq!(*opens.lock().unwrap(), 2);
}

#[test]
fn bridge_read_never_takes_the_drivers_reply() {
    let (a, mut b) = UnixStream::pair().unwrap();
    std::thread::spawn(move || {
        let mut buf = [0u8; 16];
        while let Ok(n) = b.read(&mut buf) {
            if n == 0 {
                return;
            }
            std::thread::sleep(Duration::from_millis(150));
            let _ = b.write_all(b"n01#");
        }
    });
    let m = Arc::new(Mount::new(Some(Box::new(StreamSerial(a)))).with_timeout(Duration::from_secs(2)));
    let m2 = m.clone();
    let t = std::thread::spawn(move || m2.status());
    std::thread::sleep(Duration::from_millis(40)); // the exchange now holds the link, waiting for its reply
    let t0 = Instant::now();
    assert!(m.bridge_read(Duration::from_millis(500)).is_empty());
    assert!(t0.elapsed() < Duration::from_millis(100), "bridge_read must not wait for the driver");
    assert_eq!(t.join().unwrap().unwrap(), "n01");
}

#[test]
fn an_opener_that_cannot_open_the_device_means_no_mount_not_a_write_error() {
    let opener: Opener = Box::new(|| Err(io::Error::from(io::ErrorKind::NotFound)));
    let m = Mount::new(None).with_opener(opener);
    assert_eq!(m.status().unwrap_err(), MountError::NotConnected);
}

#[cfg(target_os = "linux")]
mod line {
    use super::*;
    use std::os::unix::io::AsRawFd;

    #[repr(C)]
    struct Termios {
        c_iflag: u32,
        c_oflag: u32,
        c_cflag: u32,
        c_lflag: u32,
        c_line: u8,
        c_cc: [u8; 32],
        c_ispeed: u32,
        c_ospeed: u32,
    }
    extern "C" {
        fn posix_openpt(flags: i32) -> i32;
        fn grantpt(fd: i32) -> i32;
        fn unlockpt(fd: i32) -> i32;
        fn ptsname(fd: i32) -> *const std::os::raw::c_char;
        fn tcgetattr(fd: i32, t: *mut Termios) -> i32;
        fn tcsetattr(fd: i32, how: i32, t: *const Termios) -> i32;
    }

    /// A pseudo-terminal's slave side, opened like the serial device, left at 9600 baud in cooked mode as the kernel
    /// leaves /dev/ttyS3.
    fn pty() -> (std::fs::File, std::fs::File) {
        // SAFETY: plain libc calls on a descriptor this test owns; ptsname's buffer is read at once.
        unsafe {
            let m = posix_openpt(2 /* O_RDWR */ | 0o400 /* O_NOCTTY */);
            assert!(m >= 0 && grantpt(m) == 0 && unlockpt(m) == 0);
            let name = std::ffi::CStr::from_ptr(ptsname(m)).to_str().unwrap().to_owned();
            let master = <std::fs::File as std::os::unix::io::FromRawFd>::from_raw_fd(m);
            let slave = std::fs::OpenOptions::new().read(true).write(true).open(name).unwrap();
            let mut t: Termios = std::mem::zeroed();
            assert_eq!(tcgetattr(slave.as_raw_fd(), &mut t), 0);
            t.c_cflag = (t.c_cflag & !0o10017) | 0o13 | 0o100 | 0o20000000000; // B9600, with CSTOPB and CRTSCTS set as a bad bootloader might leave them
            t.c_lflag |= 0o2 | 0o10; // ICANON | ECHO
            assert_eq!(tcsetattr(slave.as_raw_fd(), 0, &t), 0);
            (master, slave)
        }
    }

    #[test]
    fn configure_line_makes_the_tty_raw_at_115200_8n1() {
        let (_master, slave) = pty();
        configure_line(&slave).unwrap();
        // SAFETY: reading the attributes of a descriptor this test owns.
        let t = unsafe {
            let mut t: Termios = std::mem::zeroed();
            assert_eq!(tcgetattr(slave.as_raw_fd(), &mut t), 0);
            t
        };
        assert_eq!(t.c_cflag & 0o10017, 0o10002, "115200 baud (B115200)");
        assert_eq!(t.c_cflag & 0o60, 0o60, "8 data bits (CS8)");
        assert_eq!(t.c_cflag & (0o400 | 0o100), 0, "no parity, one stop bit");
        assert_eq!(t.c_cflag & 0o20000000000, 0, "no hardware flow control (CRTSCTS)");
        assert_ne!(t.c_cflag & 0o200, 0, "receiver on (CREAD)");
        assert_eq!(t.c_lflag & (0o2 | 0o10 | 0o1 | 0o100000), 0, "no canonical mode, echo or signals");
        assert_eq!(t.c_iflag & (0o400 | 0o2000 | 0o4 | 0o40), 0, "no flow control or newline translation (IXON IXOFF? ICRNL INLCR)");
        assert_eq!(t.c_oflag & 0o1, 0, "no output processing (OPOST)");
    }
}

#[test]
fn a_late_reply_to_a_timed_out_request_is_not_taken_for_the_next_answer() {
    // The mount answers :GR# only after the driver gave up; the next request (:GD#) must get its own reply.
    let (a, mut b) = UnixStream::pair().unwrap();
    std::thread::spawn(move || {
        let mut buf = [0u8; 64];
        let mut seen = String::new();
        loop {
            let n = match b.read(&mut buf) {
                Ok(0) | Err(_) => return,
                Ok(n) => n,
            };
            seen.push_str(&String::from_utf8_lossy(&buf[..n]));
            while let Some(i) = seen.find('#') {
                let cmd: String = seen.drain(..=i).collect();
                match cmd.as_str() {
                    ":GR#" => {
                        std::thread::sleep(Duration::from_millis(250)); // later than the driver's 100 ms
                        let _ = b.write_all(b"12:00:00#");
                    }
                    ":GD#" => {
                        let _ = b.write_all(b"-10*00:00#");
                    }
                    _ => {}
                }
            }
        }
    });
    let m = Mount::new(Some(Box::new(StreamSerial(a)))).with_timeout(Duration::from_millis(100));
    assert_eq!(m.exchange(":GR#", 1), Err(MountError::Read));
    std::thread::sleep(Duration::from_millis(300)); // the stale reply has arrived by now
    assert_eq!(m.exchange(":GD#", 1).unwrap(), vec!["-10*00:00".to_string()]);
}

#[test]
fn an_error_reply_to_an_ack_command_is_read_to_its_end_so_the_next_ack_is_not_one_byte_behind() {
    let (m, _f) = fake(&[(":MS#", Some("e5#")), (":CD#", Some("1"))]);
    assert_eq!(m.ack(":MS#"), Err(MountError::Device(5)));
    assert_eq!(m.ack(":CD#"), Ok(b'1'));
}

#[test]
fn a_stale_byte_on_the_line_is_dropped_before_an_ack_command() {
    let (a, mut b) = UnixStream::pair().unwrap();
    b.write_all(b"X").unwrap();
    std::thread::sleep(Duration::from_millis(50));
    std::thread::spawn(move || {
        let mut buf = [0u8; 16];
        while let Ok(n) = b.read(&mut buf) {
            if n == 0 {
                return;
            }
            let _ = b.write_all(b"1");
        }
    });
    let m = Mount::new(Some(Box::new(StreamSerial(a)))).with_timeout(Duration::from_millis(200));
    assert_eq!(m.ack(":CD#"), Ok(b'1'));
}
