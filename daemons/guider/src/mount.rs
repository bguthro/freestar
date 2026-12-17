// SPDX-License-Identifier: GPL-3.0-or-later
//! The mount driver: `:cmd#` text over a serial link, behind a trait so tests use a fake mount.
//! Behaviour follows `spec/guider/mount-serial-commands.md` and `docs/validation/guider-reference.md`:
//! commands go out only on request (the stock guider never polls), one exchange at a time, replies end at `#`.
use crate::server::Failure;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A byte link to the mount. `read_some` waits up to `timeout` and returns `Ok(0)` at end of file.
pub trait Serial: Send {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()>;
    fn read_some(&mut self, buf: &mut [u8], timeout: Duration) -> io::Result<usize>;
}

/// A socket-like link (tests, or a mount reached through a forwarded stream).
pub struct StreamSerial(pub UnixStream);

impl Serial for StreamSerial {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.write_all(bytes)
    }
    fn read_some(&mut self, buf: &mut [u8], timeout: Duration) -> io::Result<usize> {
        self.0.set_read_timeout(Some(timeout.max(Duration::from_millis(1))))?;
        self.0.read(buf)
    }
}

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}
const POLLIN: i16 = 1;
extern "C" {
    fn poll(fds: *mut PollFd, nfds: usize, timeout: i32) -> i32;
}

/// Put a tty into raw mode at 115200 baud, 8 data bits, no parity, one stop bit: the line the mount speaks (spec R2).
/// The kernel leaves `/dev/ttyS3` at 9600 baud in cooked mode, and nothing else sets it when ZWO's guider is not running
/// (found on the unit, 2026-12-08: every mount read timed out). Linux only; elsewhere it does nothing.
#[cfg(target_os = "linux")]
pub fn configure_line(f: &File) -> io::Result<()> {
    // glibc's `struct termios` (the same layout on arm, aarch64 and x86-64).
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
        fn tcgetattr(fd: i32, t: *mut Termios) -> i32;
        fn tcsetattr(fd: i32, how: i32, t: *const Termios) -> i32;
        fn cfmakeraw(t: *mut Termios);
        fn cfsetispeed(t: *mut Termios, speed: u32) -> i32;
        fn cfsetospeed(t: *mut Termios, speed: u32) -> i32;
        fn tcflush(fd: i32, queue: i32) -> i32;
    }
    const B115200: u32 = 0o10002;
    const CLOCAL: u32 = 0o4000;
    const CREAD: u32 = 0o200;
    const CSTOPB: u32 = 0o100;
    const CRTSCTS: u32 = 0o20000000000;
    const TCSANOW: i32 = 0;
    const TCIOFLUSH: i32 = 2;
    let fd = f.as_raw_fd();
    // SAFETY: `fd` is an open descriptor owned by `f`; `t` is a properly laid out, zero-initialised termios that the
    // libc calls fill and read within this function.
    unsafe {
        let mut t: Termios = std::mem::zeroed();
        if tcgetattr(fd, &mut t) != 0 {
            return Err(io::Error::last_os_error());
        }
        cfmakeraw(&mut t);
        t.c_cflag |= CLOCAL | CREAD;
        t.c_cflag &= !(CSTOPB | CRTSCTS); // cfmakeraw leaves one extra stop bit and hardware flow control as they were
        if cfsetispeed(&mut t, B115200) != 0 || cfsetospeed(&mut t, B115200) != 0 || tcsetattr(fd, TCSANOW, &t) != 0 {
            return Err(io::Error::last_os_error());
        }
        // Drop whatever the line collected at the wrong speed.
        tcflush(fd, TCIOFLUSH);
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn configure_line(_f: &File) -> io::Result<()> {
    Ok(())
}

/// The serial device itself (`/dev/ttyS3`). `main` configures the line before wrapping the file (see `configure_line`).
pub struct DeviceSerial(pub File);

impl Serial for DeviceSerial {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.write_all(bytes)
    }
    fn read_some(&mut self, buf: &mut [u8], timeout: Duration) -> io::Result<usize> {
        let mut p = PollFd { fd: self.0.as_raw_fd(), events: POLLIN, revents: 0 };
        // SAFETY: `p` is a valid pollfd for the duration of the call and nfds is 1.
        let n = unsafe { poll(&mut p, 1, timeout.as_millis().min(i32::MAX as u128) as i32) };
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "mount did not answer"));
        }
        self.0.read(buf)
    }
}

#[derive(Debug, PartialEq)]
pub enum MountError {
    NotConnected,
    /// The write failed.
    Write,
    /// No terminator in time, or end of file.
    Read,
    /// 32 bytes without a terminator (spec R4).
    BufferFull,
    /// The mount answered `e<N>#`.
    Device(u32),
}

impl MountError {
    /// The reply's `code` and `error` text (spec R3, R6, errors table).
    pub fn failure(&self) -> Failure {
        match self {
            MountError::NotConnected => (315, "mount is not connected".into()),
            MountError::Write => (207, "fail to operate".into()),
            MountError::Read => (519, "FD read error".into()),
            MountError::BufferFull => (248, "invalid buffer size".into()),
            MountError::Device(_) => (207, "fail to operate".into()),
        }
    }
}

const REPLY_MAX: usize = 32;

/// Throw away bytes already waiting on the line: the late reply to a request that timed out would otherwise be taken
/// for the answer to the next one, and every reply after it would be one behind (seen on the unit, 2026-12-08).
fn discard_pending(link: &mut dyn Serial) {
    let mut sink = [0u8; 64];
    // Bounded, so a mount that never stops talking cannot hold the lock.
    for _ in 0..16 {
        match link.read_some(&mut sink, Duration::ZERO) {
            Ok(n) if n > 0 => {}
            _ => break,
        }
    }
}

/// Opens the serial link again after `disconnect`, using the stored settings.
pub type Opener = Box<dyn Fn() -> io::Result<Box<dyn Serial>> + Send + Sync>;

pub struct Mount {
    link: Mutex<Option<Box<dyn Serial>>>,
    opener: Option<Opener>,
    timeout: Duration,
}

impl Mount {
    pub fn new(link: Option<Box<dyn Serial>>) -> Mount {
        Mount { link: Mutex::new(link), opener: None, timeout: Duration::from_secs(2) }
    }
    pub fn with_timeout(mut self, t: Duration) -> Mount {
        self.timeout = t;
        self
    }
    /// With an opener the link reopens on the next request after `disconnect` (spec R8).
    pub fn with_opener(mut self, o: Opener) -> Mount {
        self.opener = Some(o);
        self
    }
    pub fn is_connected(&self) -> bool {
        self.opener.is_some() || self.link.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    /// Close the serial descriptor. It reopens on the next write if there is an opener.
    pub fn disconnect(&self) {
        *self.link.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn ensure_open<'a>(&self, guard: &'a mut Option<Box<dyn Serial>>) -> Result<&'a mut Box<dyn Serial>, MountError> {
        if guard.is_none() {
            let open = self.opener.as_ref().ok_or(MountError::NotConnected)?;
            // the device is absent or held by another process (the stock guider holds it exclusively): no mount
            *guard = Some(open().map_err(|_| MountError::NotConnected)?);
        }
        guard.as_mut().ok_or(MountError::NotConnected)
    }

    /// The bridge's write: bytes from a 4030 client go to the line as one write, with no reply read
    /// (spec serial-bridge R2, R3: writes interleave with the driver's at write-call granularity).
    pub fn bridge_write(&self, bytes: &[u8]) -> Result<(), MountError> {
        let mut guard = self.link.lock().unwrap_or_else(|e| e.into_inner());
        let link = self.ensure_open(&mut guard)?;
        link.write_all(bytes).map_err(|_| MountError::Write)
    }

    /// The bridge's read: whatever the line has within `wait`, or nothing. Never waits for the driver: if an
    /// exchange is in progress this returns empty at once, so the driver's replies are never taken.
    pub fn bridge_read(&self, wait: Duration) -> Vec<u8> {
        let Ok(mut guard) = self.link.try_lock() else { return Vec::new() };
        let Some(link) = guard.as_mut() else { return Vec::new() };
        let mut buf = [0u8; 256];
        match link.read_some(&mut buf, wait) {
            Ok(n) if n > 0 => buf[..n].to_vec(),
            _ => Vec::new(),
        }
    }

    fn read_reply(&self, link: &mut dyn Serial) -> Result<String, MountError> {
        self.read_reply_max(link, REPLY_MAX)
    }

    fn read_reply_max(&self, link: &mut dyn Serial, max: usize) -> Result<String, MountError> {
        let deadline = Instant::now() + self.timeout;
        let mut out = Vec::new();
        let mut byte = [0u8; 1];
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(MountError::Read);
            }
            match link.read_some(&mut byte, left) {
                Ok(0) | Err(_) => return Err(MountError::Read),
                Ok(_) => {}
            }
            if byte[0] == b'#' {
                break;
            }
            out.push(byte[0]);
            if out.len() >= max {
                return Err(MountError::BufferFull);
            }
        }
        let text = String::from_utf8_lossy(&out).into_owned();
        if let Some(n) = text.strip_prefix('e') {
            return Err(MountError::Device(n.parse().unwrap_or(0)));
        }
        Ok(text)
    }

    /// One exchange, serialized: write `cmd` (one or more `:..#` commands in one write) and read `replies`
    /// terminated replies. A failed read leaves the link as it is; the next request tries again.
    pub fn exchange(&self, cmd: &str, replies: usize) -> Result<Vec<String>, MountError> {
        let mut guard = self.link.lock().unwrap_or_else(|e| e.into_inner());
        let link = self.ensure_open(&mut guard)?;
        discard_pending(link.as_mut());
        link.write_all(cmd.as_bytes()).map_err(|_| MountError::Write)?;
        let mut out = Vec::new();
        for _ in 0..replies {
            out.push(self.read_reply(link.as_mut())?);
        }
        Ok(out)
    }

    /// One exchange whose reply may be longer than the stock 32-byte limit (up to `max` bytes): the open firmware's
    /// `:ZV#`, `:ZQ#`, `:ZL#` and `:ZPG#`.
    pub fn exchange_long(&self, cmd: &str, max: usize) -> Result<String, MountError> {
        let mut guard = self.link.lock().unwrap_or_else(|e| e.into_inner());
        let link = self.ensure_open(&mut guard)?;
        discard_pending(link.as_mut());
        link.write_all(cmd.as_bytes()).map_err(|_| MountError::Write)?;
        self.read_reply_max(link.as_mut(), max)
    }

    fn one(&self, cmd: &str) -> Result<String, MountError> {
        Ok(self.exchange(cmd, 1)?.remove(0))
    }

    /// A set command answered by one status byte (spec R4): `1` means accepted. Returns the byte.
    pub fn ack(&self, cmd: &str) -> Result<u8, MountError> {
        let mut guard = self.link.lock().unwrap_or_else(|e| e.into_inner());
        let link = self.ensure_open(&mut guard)?;
        discard_pending(link.as_mut());
        link.write_all(cmd.as_bytes()).map_err(|_| MountError::Write)?;
        let mut b = [0u8; 1];
        match link.read_some(&mut b, self.timeout) {
            Ok(1) if b[0] == b'e' => {
                // `e<N>#`: read to the terminator (spec R4) so the tail is not taken for the next reply
                let mut digits = String::new();
                let deadline = Instant::now() + self.timeout;
                while digits.len() < REPLY_MAX {
                    let left = deadline.saturating_duration_since(Instant::now());
                    match link.read_some(&mut b, left) {
                        Ok(1) if b[0] == b'#' => return Err(MountError::Device(digits.parse().unwrap_or(0))),
                        Ok(1) => digits.push(b[0] as char),
                        _ => return Err(MountError::Read),
                    }
                }
                Err(MountError::BufferFull)
            }
            Ok(1) => Ok(b[0]),
            _ => Err(MountError::Read),
        }
    }
    pub fn send_only(&self, cmd: &str) -> Result<(), MountError> {
        self.exchange(cmd, 0).map(|_| ())
    }

    /// Right ascension in hours and declination in degrees: `:GR#`, then `:GD#:GFR2#:GFD2#` in one write
    /// (the two extra replies are drained).
    pub fn equ_coord(&self) -> Result<(f64, f64), MountError> {
        let ra = parse_hms(&self.one(":GR#")?).ok_or(MountError::Read)?;
        let dec = parse_dms(&self.exchange(":GD#:GFR2#:GFD2#", 3)?[0]).ok_or(MountError::Read)?;
        Ok((ra, dec))
    }

    /// Altitude and azimuth in degrees: `:GA#`, `:GZ#`.
    pub fn horiz_coord(&self) -> Result<(f64, f64), MountError> {
        let alt = parse_dms(&self.one(":GA#")?).ok_or(MountError::Read)?;
        let az = parse_dms(&self.one(":GZ#")?).ok_or(MountError::Read)?;
        Ok((alt, az))
    }

    /// The status string (`:GU#`).
    pub fn status(&self) -> Result<String, MountError> {
        self.one(":GU#")
    }

    /// The tracking reason (`:GAT#`): `Ok(())` for `1#`, else the mapped failure (spec R15).
    pub fn tracking_reason(&self) -> Result<Result<(), (i64, &'static str)>, MountError> {
        match self.one(":GAT#") {
            Ok(_) => Ok(Ok(())),
            Err(MountError::Device(n)) => Ok(Err(match n {
                5 => (270, "below horizon"),
                7 => (502, "mount sync failed"),
                8 => (272, "meridian flip failed"),
                13 => (527, "alt exceed limit"),
                _ => (207, "fail to operate"),
            })),
            Err(e) => Err(e),
        }
    }

    pub fn tracking_mode_index(&self) -> Result<usize, MountError> {
        self.one(":GT#")?.trim().parse().map_err(|_| MountError::Read)
    }

    pub fn pier_side(&self) -> Result<Option<bool>, MountError> {
        Ok(match self.one(":Gm#")?.as_str() {
            "E" => Some(false),
            "W" => Some(true),
            _ => None,
        })
    }
}

/// `HH:MM:SS` to decimal hours.
pub fn parse_hms(s: &str) -> Option<f64> {
    let mut it = s.trim().split(':');
    let h: f64 = it.next()?.parse().ok()?;
    let m: f64 = it.next()?.parse().ok()?;
    let sec: f64 = it.next()?.parse().ok()?;
    Some(h + m / 60.0 + sec / 3600.0)
}

/// `[+-]DD*MM:SS` (or `DDD*MM:SS`) to decimal degrees; the sign applies to the whole value, including `-00*30:00`.
pub fn parse_dms(s: &str) -> Option<f64> {
    let s = s.trim();
    let (neg, rest) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let (d, ms) = rest.split_once('*')?;
    let (m, sec) = ms.split_once(':')?;
    let v = d.parse::<f64>().ok()? + m.parse::<f64>().ok()? / 60.0 + sec.parse::<f64>().ok()? / 3600.0;
    Some(if neg { -v } else { v })
}

#[cfg(test)]
#[path = "mount_tests.rs"]
pub(crate) mod tests;
