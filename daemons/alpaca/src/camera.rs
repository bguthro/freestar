// SPDX-License-Identifier: GPL-3.0-or-later
//! The telescope camera (ASCOM `ICameraV3`). Frames come from `freestar-camerad`, which serves one client at a time: while the
//! app's view or a stack holds it, an exposure is refused. A frame is turned as the saved FITS files are: 1080 x 1920, GRBG,
//! 12 bits shifted left by 4.
use crate::alpaca::{server_transaction, Error, Reply, INVALID_OPERATION, INVALID_VALUE, NOT_CONNECTED};
use crate::common::{boolean, client, error, float, integer, not_implemented, Common, No, VALUE_NOT_SET};
use crate::daemon;
use crate::guider::Guider;
use crate::http::Request;
use crate::server::Device;
use serde_json::{json, Value};
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

/// The sensor as `freestar-camerad` sends it (RGGB); the picture is that turned a quarter.
const SENSOR: (usize, usize) = (1920, 1080);
const WIDTH: i64 = SENSOR.1 as i64;
const HEIGHT: i64 = SENSOR.0 as i64;
const MIN_SECONDS: f64 = 0.000_03;
const MAX_SECONDS: f64 = 600.0;
/// Stock's gain scale, which camerad takes as `stock_gain`.
const MAX_GAIN: i64 = 400;
/// camerad unanswered this long is in use.
const HELD: Duration = Duration::from_secs(1);
/// After we give a capture up, the sensor takes up to this long to stop (1.8 s seen on the unit) and camerad answers nothing meanwhile.
const STOPPING: Duration = Duration::from_secs(5);
const WHEEL: Duration = Duration::from_secs(5);
const DARK_SLOT: i64 = 0;
const IR_CUT_SLOT: i64 = 1;
/// ASCOM's `CameraStates`.
const IDLE: u8 = 0;
const WAITING: u8 = 1;
const EXPOSING: u8 = 2;
const FAILED: u8 = 5;

#[derive(Clone, Copy)]
struct Frame {
    x: i64,
    y: i64,
    width: i64,
    height: i64,
}

struct Job {
    cancel: bool,
    /// The camera connection, once open: shutting it down gives the exposure up.
    link: Option<UnixStream>,
    since: Instant,
    seconds: f64,
    /// The `ClientID` that started it.
    client: u64,
    /// The camera was free: the front keeps the app off it.
    taken: bool,
}

struct Image {
    sensor: Vec<u8>,
    frame: Frame,
    seconds: f64,
    start: String,
}

struct State {
    gain: i64,
    frame: Frame,
    job: Option<Job>,
    status: u8,
    image: Option<Arc<Image>>,
    failed: String,
    /// The switch is off.
    off: bool,
    /// When a capture was last given up.
    given_up: Option<Instant>,
    /// The front has the camera for the app until then: a plan or a stack start is between two of its steps.
    held: Option<Instant>,
}

struct Inner {
    camerad: PathBuf,
    optics: PathBuf,
    state: Mutex<State>,
}

pub struct Camera {
    inner: Arc<Inner>,
    stock: Guider,
    common: Common,
}

const APP_HAS_IT: &str = "the app has the camera: close its view or stop its stack first";

fn refused(number: u32, text: &str) -> Error {
    Error(number, text.into())
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The camera is free when camerad answers a ping; the app's view or a stack keeps it waiting.
    fn free(&self) -> Result<(), Error> {
        let mut s = UnixStream::connect(&self.camerad).map_err(|_| refused(NOT_CONNECTED, "the camera daemon does not answer"))?;
        let ours = self.state().given_up.is_some_and(|t| t.elapsed() < STOPPING);
        let _ = s.set_read_timeout(Some(if ours { STOPPING } else { HELD }));
        let _ = s.set_write_timeout(Some(HELD));
        let mut line = String::new();
        let answered = writeln!(s, "{}", json!({"cmd": "ping"})).is_ok() && BufReader::new(s.take(1024)).read_line(&mut line).is_ok_and(|n| n > 0);
        if answered {
            Ok(())
        } else {
            Err(refused(INVALID_OPERATION, APP_HAS_IT))
        }
    }

    fn wheel(&self, slot: i64) -> Result<(), Error> {
        daemon::call(&self.optics, "set_wheel_position", json!([slot]))?;
        let end = Instant::now() + WHEEL;
        while daemon::call(&self.optics, "get_wheel_position", json!({}))? != json!(slot) {
            if Instant::now() > end {
                return Err(refused(INVALID_OPERATION, "the filter wheel did not get there"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }

    /// Where the wheel has come to rest; the IR cut slot if it will not say.
    fn wheel_at(&self) -> Result<i64, Error> {
        let end = Instant::now() + WHEEL;
        loop {
            let at = daemon::call(&self.optics, "get_wheel_position", json!({}))?.as_i64().filter(|at| *at >= 0);
            if at.is_some() || Instant::now() > end {
                return Ok(at.unwrap_or(IR_CUT_SLOT));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// The wheel refuses while it is still turning, so it is asked again.
    fn wheel_back(&self, slot: i64) -> Result<(), Error> {
        let end = Instant::now() + WHEEL;
        loop {
            match self.wheel(slot) {
                Err(_) if Instant::now() < end => std::thread::sleep(Duration::from_millis(200)),
                done => return done,
            }
        }
    }

    /// The sensor's bytes, or why there are none.
    fn capture(&self, seconds: f64, gain: i64) -> Result<Vec<u8>, Error> {
        let failed = |_| refused(INVALID_OPERATION, "the capture was given up");
        let mut s = UnixStream::connect(&self.camerad).map_err(|_| refused(NOT_CONNECTED, "the camera daemon does not answer"))?;
        {
            let mut state = self.state();
            let job = state.job.as_mut().filter(|j| !j.cancel).ok_or_else(|| refused(INVALID_OPERATION, "aborted"))?;
            job.link = s.try_clone().ok();
            job.since = Instant::now();
            state.status = EXPOSING;
        }
        let us = (seconds * 1e6).round() as u64;
        writeln!(s, "{}", json!({"cmd": "capture", "exposure_us": us, "stock_gain": gain, "count": 1, "ack": true})).map_err(failed)?;
        let mut r = BufReader::new(s);
        // taken up at once, or the app got to the camera after our ping: its stream would keep this waiting for as long as it runs
        r.get_ref().set_read_timeout(Some(HELD * 2)).map_err(failed)?;
        let mut head = String::new();
        if !(&mut r).take(64).read_line(&mut head).is_ok_and(|n| n > 0) {
            return Err(refused(INVALID_OPERATION, APP_HAS_IT));
        }
        // room to spare: on the unit an exposure takes its time plus about 1.5 s
        r.get_ref().set_read_timeout(Some(Duration::from_secs_f64(2.0 * seconds + 30.0))).map_err(failed)?;
        head.clear();
        (&mut r).take(4096).read_line(&mut head).map_err(failed)?;
        let head: Value = serde_json::from_str(head.trim()).map_err(|_| refused(INVALID_OPERATION, "the camera gave no frame"))?;
        if head["ok"] != true {
            return Err(refused(INVALID_OPERATION, &format!("capture failed: {}", head["reason"].as_str().unwrap_or("?"))));
        }
        let mut frame = vec![0; SENSOR.0 * SENSOR.1 * 2];
        r.read_exact(&mut frame).map_err(failed)?;
        Ok(frame)
    }

    /// One exposure, from the wheel to the stored image.
    fn expose(&self, seconds: f64, gain: i64, light: bool, frame: Frame) {
        let mut wheel_was = None;
        let dark = if light {
            Ok(())
        } else {
            self.wheel_at().and_then(|at| {
                if at != DARK_SLOT {
                    wheel_was = Some(at);
                    self.wheel(DARK_SLOT)?;
                }
                Ok(())
            })
        };
        let got = dark.and_then(|()| self.capture(seconds, gain));
        let now = SystemTime::UNIX_EPOCH.elapsed().map_or(0.0, |d| d.as_secs_f64());
        let back = wheel_was.map_or(Ok(()), |slot| self.wheel_back(slot));
        let mut state = self.state();
        let cancelled = state.job.take().is_some_and(|j| j.cancel);
        state.status = IDLE;
        match got {
            _ if cancelled => {}
            Ok(sensor) => state.image = Some(Arc::new(Image { sensor, frame, seconds, start: utc((now - seconds) as i64) })),
            Err(e) => {
                state.failed = e.1;
                state.status = FAILED;
            }
        }
        if back.is_err() {
            state.failed = "the filter wheel did not go back: set it before the next exposure".into();
            state.status = FAILED;
        }
    }

    /// Give up the exposure and wait until the camera and the wheel are back.
    fn abort(&self) {
        {
            let state = &mut *self.state();
            if let Some(job) = state.job.as_mut() {
                job.cancel = true;
                if let Some(link) = &job.link {
                    let _ = link.shutdown(Shutdown::Both);
                    state.given_up = Some(Instant::now());
                }
            }
        }
        let end = Instant::now() + 2 * WHEEL;
        while self.state().job.is_some() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Camera {
    pub fn new(camerad: PathBuf, optics: PathBuf, stock: SocketAddr) -> Camera {
        let frame = Frame { x: 0, y: 0, width: WIDTH, height: HEIGHT };
        let state = State { gain: 80, frame, job: None, status: IDLE, image: None, failed: String::new(), off: false, given_up: None, held: None };
        Camera { inner: Arc::new(Inner { camerad, optics, state: Mutex::new(state) }), stock: Guider::imager(stock), common: Common::new("camera", 3) }
    }

    /// Refuse new exposures for `time`; the front says it again for as long as it needs.
    pub fn hold(&self, time: Duration) {
        self.inner.state().held = Some(Instant::now() + time);
    }

    fn start(&self, req: &Request) -> Result<Value, No> {
        let seconds = float(req, "Duration")?;
        let light = boolean(req, "Light")?;
        if !(0.0..=MAX_SECONDS).contains(&seconds) {
            return error(INVALID_VALUE, "Duration is out of range");
        }
        let seconds = seconds.max(MIN_SECONDS);
        let (gain, frame) = {
            let mut state = self.inner.state();
            let f = state.frame;
            if f.width < 1 || f.height < 1 || f.width > WIDTH.saturating_sub(f.x) || f.height > HEIGHT.saturating_sub(f.y) {
                return error(INVALID_VALUE, "the frame is not on the sensor");
            }
            if state.off {
                return error(INVALID_OPERATION, "Alpaca is switched off");
            }
            if state.held.is_some_and(|until| Instant::now() < until) {
                return error(INVALID_OPERATION, APP_HAS_IT);
            }
            if state.job.is_some() {
                return error(INVALID_OPERATION, "an exposure is running");
            }
            state.job = Some(Job { cancel: false, link: None, since: Instant::now(), seconds, client: client(req), taken: false });
            (state.gain, f)
        };
        let free = self.inner.free();
        {
            let mut state = self.inner.state();
            if let Err(e) = free {
                state.job = None;
                return Err(e.into());
            }
            if let Some(job) = state.job.as_mut() {
                job.taken = true;
            }
            state.status = WAITING;
            state.image = None;
        }
        let inner = self.inner.clone();
        std::thread::spawn(move || inner.expose(seconds, gain, light, frame));
        Ok(Value::Null)
    }

    /// Stock's reading of the sensor; a negative count comes out 65536 counts high.
    fn temperature(&self) -> Result<f64, No> {
        let t = self.stock.call("get_sensor_temperature", Value::Null)?["temperature"].as_f64();
        let t = t.ok_or_else(|| No::from(refused(VALUE_NOT_SET, "no temperature")))?;
        Ok(if t > 125.0 { t - 65536.0 / 333.87 } else { t })
    }

    fn member(&self, member: &str, get: bool, req: &Request) -> Result<Value, No> {
        Ok(match (member, get) {
            ("cameraxsize", true) => json!(WIDTH),
            ("cameraysize", true) => json!(HEIGHT),
            ("pixelsizex" | "pixelsizey", true) => json!(2.9),
            ("sensorname", true) => json!("IMX462"),
            // RGGB, with red one column in: GRBG
            ("sensortype", true) => json!(2),
            ("bayeroffsetx", true) => json!(1),
            ("bayeroffsety", true) => json!(0),
            ("maxadu", true) => json!(65520),
            ("maxbinx" | "maxbiny" | "binx" | "biny", true) => json!(1),
            ("binx", false) | ("biny", false) => {
                let name = if member == "binx" { "BinX" } else { "BinY" };
                if integer(req, name)? != 1 {
                    return error(INVALID_VALUE, "no binning");
                }
                Value::Null
            }
            ("hasshutter" | "canabortexposure", true) => json!(true),
            ("canasymmetricbin" | "canfastreadout" | "cangetcoolerpower" | "canpulseguide" | "cansetccdtemperature" | "canstopexposure", true) => json!(false),
            ("readoutmodes", true) => json!(["Normal"]),
            ("readoutmode", true) => json!(0),
            ("readoutmode", false) => {
                if integer(req, "ReadoutMode")? != 0 {
                    return error(INVALID_VALUE, "one readout mode");
                }
                Value::Null
            }
            ("exposuremin" | "exposureresolution", true) => json!(MIN_SECONDS),
            ("exposuremax", true) => json!(MAX_SECONDS),
            ("gainmin", true) => json!(0),
            ("gainmax", true) => json!(MAX_GAIN),
            ("gain", true) => json!(self.inner.state().gain),
            ("gain", false) => {
                let gain = integer(req, "Gain")?;
                if !(0..=MAX_GAIN).contains(&gain) {
                    return error(INVALID_VALUE, "Gain is out of range");
                }
                self.inner.state().gain = gain;
                Value::Null
            }
            ("startx" | "starty" | "numx" | "numy", true) => {
                let f = self.inner.state().frame;
                json!(match member {
                    "startx" => f.x,
                    "starty" => f.y,
                    "numx" => f.width,
                    _ => f.height,
                })
            }
            ("startx" | "starty" | "numx" | "numy", false) => {
                let name = match member {
                    "startx" => "StartX",
                    "starty" => "StartY",
                    "numx" => "NumX",
                    _ => "NumY",
                };
                let v = integer(req, name)?;
                // whether the frame fits is checked when it is exposed, as the two halves arrive one at a time
                if v < 0 {
                    return error(INVALID_VALUE, "out of range");
                }
                let mut state = self.inner.state();
                let f = &mut state.frame;
                *match member {
                    "startx" => &mut f.x,
                    "starty" => &mut f.y,
                    "numx" => &mut f.width,
                    _ => &mut f.height,
                } = v;
                Value::Null
            }
            ("camerastate", true) => json!(self.inner.state().status),
            ("imageready", true) => {
                let state = self.inner.state();
                // a client that only polls this must hear of a failure
                if state.status == FAILED && state.image.is_none() {
                    return error(INVALID_OPERATION, &state.failed);
                }
                json!(state.image.is_some())
            }
            ("percentcompleted", true) => {
                let state = self.inner.state();
                let done = |j: &Job| (j.since.elapsed().as_secs_f64() / (2.0 * j.seconds) * 100.0).min(99.0) as i64;
                json!(state.job.as_ref().map_or(if state.image.is_some() { 100 } else { 0 }, done))
            }
            ("lastexposureduration" | "lastexposurestarttime", true) => {
                let Some(image) = self.inner.state().image.clone() else { return error(VALUE_NOT_SET, "no exposure yet") };
                if member == "lastexposureduration" {
                    json!(image.seconds)
                } else {
                    json!(image.start)
                }
            }
            ("ccdtemperature", true) => json!(self.temperature()?),
            ("startexposure", false) => self.start(req)?,
            ("abortexposure", false) => {
                self.inner.abort();
                Value::Null
            }
            ("cooleron" | "coolerpower" | "electronsperadu" | "fastreadout" | "fullwellcapacity" | "gains" | "heatsinktemperature" | "ispulseguiding" | "offset" | "offsetmax" | "offsetmin" | "offsets" | "setccdtemperature" | "subexposureduration" | "imagearrayvariant", true)
            | ("cooleron" | "fastreadout" | "offset" | "setccdtemperature" | "subexposureduration" | "pulseguide" | "stopexposure", false) => return not_implemented(),
            _ => return Err(No::Http),
        })
    }

    /// The image, if there is one to give.
    fn ready(&self) -> Result<Arc<Image>, Error> {
        if !self.common.connected() {
            return Err(refused(NOT_CONNECTED, "not connected"));
        }
        let state = self.inner.state();
        match &state.image {
            Some(image) => Ok(image.clone()),
            None if state.status == FAILED => Err(refused(INVALID_OPERATION, &state.failed)),
            None => Err(refused(INVALID_OPERATION, "no image is ready")),
        }
    }
}

/// `YYYY-MM-DDTHH:MM:SS` of seconds since 1970 (civil from days, Hinnant).
fn utc(unix: i64) -> String {
    let (days, s) = (unix.div_euclid(86_400), unix.rem_euclid(86_400));
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, month) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// The picture's pixel (x, y), little-endian: the sensor turned a quarter clockwise, as `freestar-capture` saves it.
fn pixel(image: &Image, x: i64, y: i64) -> [u8; 2] {
    let row = SENSOR.1 - 1 - (image.frame.x + x) as usize;
    let at = (row * SENSOR.0 + (image.frame.y + y) as usize) * 2;
    [image.sensor[at], image.sensor[at + 1]]
}

/// `ImageBytes`: eleven little-endian 32-bit words, then the pixels with y running fastest; or the error's text.
fn image_bytes(image: Result<Arc<Image>, Error>, client: u32) -> Vec<u8> {
    let (number, size) = match &image {
        Ok(i) => (0, (i.frame.width, i.frame.height)),
        Err(e) => (e.0 as i32, (0, 0)),
    };
    // version, error, the two transaction numbers, where the data starts, Int32 pixels sent as UInt16, rank, dimensions
    let kind = if number == 0 { [2, 8, 2] } else { [0, 0, 0] };
    let head = [1, number, client as i32, server_transaction() as i32, 44, kind[0], kind[1], kind[2], size.0 as i32, size.1 as i32, 0];
    let mut out = Vec::with_capacity(44 + (size.0 * size.1 * 2) as usize);
    head.iter().for_each(|w| out.extend_from_slice(&w.to_le_bytes()));
    match image {
        Ok(i) => (0..size.0).for_each(|x| (0..size.1).for_each(|y| out.extend_from_slice(&pixel(&i, x, y)))),
        Err(e) => out.extend_from_slice(e.1.as_bytes()),
    }
    out
}

/// The same as JSON, written as text: two million numbers as values would be several times the frame.
fn image_json(image: Result<Arc<Image>, Error>, client: u32) -> Vec<u8> {
    let server = server_transaction();
    let i = match image {
        Ok(i) => i,
        Err(e) => return json!({"ClientTransactionID": client, "ServerTransactionID": server, "ErrorNumber": e.0, "ErrorMessage": e.1}).to_string().into_bytes(),
    };
    let mut out = format!(r#"{{"Type":2,"Rank":2,"ClientTransactionID":{client},"ServerTransactionID":{server},"ErrorNumber":0,"ErrorMessage":"","Value":["#);
    out.reserve((i.frame.width * i.frame.height * 6) as usize);
    for x in 0..i.frame.width {
        out.push_str(if x == 0 { "[" } else { ",[" });
        for y in 0..i.frame.height {
            if y > 0 {
                out.push(',');
            }
            let _ = write!(out, "{}", u16::from_le_bytes(pixel(&i, x, y)));
        }
        out.push(']');
    }
    out.push_str("]}");
    out.into_bytes()
}

impl Device for Camera {
    fn kind(&self) -> (&'static str, &'static str) {
        ("camera", "Camera")
    }

    fn handle(&self, member: &str, req: &Request) -> Result<Reply, u16> {
        let probe = || {
            // connecting does not wait for camerad's turn: a held camera still connects
            UnixStream::connect(&self.inner.camerad).map(drop).or_else(|_| error(NOT_CONNECTED, "the camera daemon does not answer"))
        };
        // the client that started an exposure takes it with it, whoever else is connected
        let leaving = member == "connected" && req.method == "PUT" && boolean(req, "Connected").is_ok_and(|c| !c);
        if leaving && self.inner.state().job.as_ref().is_some_and(|j| j.client == client(req)) {
            self.inner.abort();
        }
        self.common.handle(member, req, probe, || {
            self.inner.abort();
            // the next client to come finds no picture taken (ASCOM)
            self.inner.state().image = None;
        }, |get| self.member(member, get, req))
    }

    fn hold(&self, time: Duration) {
        Camera::hold(self, time);
    }

    fn exposing(&self) -> bool {
        self.inner.state().job.as_ref().is_some_and(|j| j.taken)
    }

    fn image(&self, req: &Request) -> Option<(&'static str, Vec<u8>)> {
        let client = req.param("clienttransactionid").and_then(|v| v.parse().ok()).unwrap_or(0);
        Some(if req.imagebytes {
            ("application/imagebytes", image_bytes(self.ready(), client))
        } else {
            ("application/json; charset=utf-8", image_json(self.ready(), client))
        })
    }

    fn stop_motion(&self) {
        self.inner.state().off = true;
        self.inner.abort();
    }

    fn allow_motion(&self) {
        self.inner.state().off = false;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_time_is_written_as_utc() {
        assert_eq!(super::utc(0), "1970-01-01T00:00:00");
        assert_eq!(super::utc(951_827_696), "2000-02-29T12:34:56");
        assert_eq!(super::utc(1_798_761_599), "2026-12-31T23:59:59");
    }
}
