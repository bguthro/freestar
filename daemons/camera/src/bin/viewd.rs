//! `freestar-viewd`: the live view. Serves stock's 4800 frame protocol on a TCP address and the three view methods on a
//! Unix control socket, and the scenery view's video over RTSP, from frames the camera service streams. Run it with the stock world stopped, after `freestar-camerad`.
//! A command, not a service: nothing starts it.

use std::process::ExitCode;

/// One request to the stock imager, which drives the focuser; the result of a code 0 reply.
#[cfg(target_os = "linux")]
fn stock(method: &str, params: serde_json::Value) -> Option<serde_json::Value> {
    use std::io::{BufRead, BufReader, Read, Write};
    const ID: u64 = 9_000_002;
    let wait = std::time::Duration::from_secs(5);
    let mut s = std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], 4700).into(), wait).ok()?;
    s.set_read_timeout(Some(wait)).ok()?;
    s.set_write_timeout(Some(wait)).ok()?;
    write!(s, "{}\r\n", serde_json::json!({"id": ID, "method": method, "params": params})).ok()?;
    // events share the connection: the reply is the line with our id
    for line in BufReader::new(s.take(1 << 20)).lines().take(1000) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line.ok()?.trim()) else { continue };
        if v["id"] == ID {
            return (v["code"] == 0).then(|| v["result"].clone());
        }
    }
    None
}

/// Whether the hardware encoder opens at the stock stream size (the library is in the build and `/dev/mpp_service` answers).
#[cfg(target_os = "linux")]
fn hardware_encoder_opens() -> bool {
    #[cfg(feature = "mpp")]
    return freestar_camera::view::encode::MppEncoder::new(1080, 1920, 30, 4000).is_ok();
    #[cfg(not(feature = "mpp"))]
    false
}

#[cfg(target_os = "linux")]
/// The temperature chip on the camera's I2C bus (`docs/CAMERA_SPEC.md`): an LM75-style part at 0x48 whose register 0 holds
/// the temperature as a signed 16-bit count of 1/256 degrees.
fn thermometer() -> Option<f64> {
    const I2C_SLAVE: u64 = 0x0703;
    let mut bus = std::fs::OpenOptions::new().read(true).write(true).open("/dev/i2c-5").ok()?;
    // SAFETY: the ioctl takes the address by value and touches no memory of ours.
    if unsafe { libc::ioctl(std::os::fd::AsRawFd::as_raw_fd(&bus), I2C_SLAVE as _, 0x48) } < 0 {
        return None;
    }
    let mut word = [0u8; 2];
    std::io::Write::write_all(&mut bus, &[0]).ok()?;
    std::io::Read::read_exact(&mut bus, &mut word).ok()?;
    Some(f64::from(i16::from_be_bytes(word)) / 256.0)
}

#[cfg(target_os = "linux")]
fn main() -> ExitCode {
    use freestar_camera::client::{Latest, Stream};
    use freestar_camera::sensor::sensor_gain_for_stock;
    use freestar_camera::view::control::{camera_period_us, serve_control, Opener, Source, ViewService, SCENERY_START, SOLAR_START, STAR_EXPOSURE_US};
    use freestar_camera::view::encode::{Encoder, X264};
    #[cfg(feature = "mpp")]
    use freestar_camera::view::encode::{hardware_kbps, open_first, MppEncoder, HARDWARE_FPS};
    use freestar_camera::view::video::VideoHub;
    use freestar_camera::view::focus::Focuser;
    use freestar_camera::view::{hub::Hub, rtsp, server, state::MODE_SCENERY, state::MODE_SOLAR_SYS, state::STOCK_GAIN};
    use std::net::TcpListener;
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    const USAGE: &str = "usage: freestar-viewd [--listen ADDR:PORT] [--rtsp ADDR:PORT] [--camera SOCKET] [--control SOCKET]";
    let mut listen = "127.0.0.1:4810".to_string();
    let mut stream = "127.0.0.1:4555".to_string();
    let mut camera = PathBuf::from("/run/freestar/camera.sock");
    let mut control = PathBuf::from("/run/freestar/view.sock");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match (a.as_str(), it.next()) {
            ("--listen", Some(v)) => listen = v.clone(),
            ("--rtsp", Some(v)) => stream = v.clone(),
            ("--camera", Some(v)) => camera = PathBuf::from(v),
            ("--control", Some(v)) => control = PathBuf::from(v),
            ("-h" | "--help", _) => {
                eprintln!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    let Ok(gain) = sensor_gain_for_stock(STOCK_GAIN) else { return ExitCode::from(1) };
    let tcp = match TcpListener::bind(&listen) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("freestar-viewd: cannot listen on {listen}: {e}");
            return ExitCode::from(1);
        }
    };
    let stream_tcp = match TcpListener::bind(&stream) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("freestar-viewd: cannot listen on {stream}: {e}");
            return ExitCode::from(1);
        }
    };
    if let Some(dir) = control.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(m) = std::fs::symlink_metadata(&control) {
        if m.file_type().is_socket() {
            let _ = std::fs::remove_file(&control);
        } else {
            eprintln!("freestar-viewd: {} exists and is not a socket", control.display());
            return ExitCode::from(1);
        }
    }
    let unix = match UnixListener::bind(&control) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("freestar-viewd: cannot bind {}: {e}", control.display());
            return ExitCode::from(1);
        }
    };
    let _ = std::fs::set_permissions(&control, std::fs::Permissions::from_mode(0o660));
    // Whether the hardware encoder opens at full size, asked once: the stream's size and pace follow the answer.
    let hd = hardware_encoder_opens();
    eprintln!("freestar-viewd: {}", if hd { "hardware H.264 encoder (full size stream)" } else { "x264 encoder (720 x 1280 stream)" });
    let open: Opener = Box::new(move |mode| {
        // Stock's star view: 0.5 s frames. Scenery: where auto exposure starts from.
        let (exposure_us, gain) = match mode {
            MODE_SCENERY => SCENERY_START,
            MODE_SOLAR_SYS => SOLAR_START,
            _ => (STAR_EXPOSURE_US, gain),
        };
        // the picture views read their frames in place from shared memory (the star view, which makes few, uses the socket)
        let video = mode == MODE_SCENERY || mode == MODE_SOLAR_SYS;
        let mut s = if video { Stream::open_shared(&camera, exposure_us, gain, Duration::from_secs(15))? } else { Stream::open(&camera, exposure_us, gain, Duration::from_secs(15))? };
        if video {
            s.set_period(camera_period_us(hd))?;
            // the frames are read on a thread of their own, so that reading one overlaps developing the last
            let mut s = Latest::new(s)?;
            let source: Source = Box::new(move |change| {
                if let Some((exposure_us, gain)) = change {
                    s.set(exposure_us, gain)?;
                }
                s.next_frame()
            });
            return Ok(source);
        }
        let source: Source = Box::new(move |change| {
            if let Some((exposure_us, gain)) = change {
                s.set(exposure_us, gain)?;
            }
            s.next_frame()
        });
        Ok(source)
    });
    freestar_camera::v4l2::install_signal_handlers();
    let hub = Arc::new(Hub::default());
    let video = Arc::new(VideoHub::default());
    let encoders = Box::new(move |width: u32, height: u32| {
        let kbps = (width * height / 500).max(1000);
        let software = || Ok(Box::new(X264::new(width, height, 10, kbps)?) as Box<dyn Encoder>);
        #[cfg(feature = "mpp")]
        if hd {
            // the hardware encoder, and x264 at the same size if it will not open now
            return open_first(|| Ok(Box::new(MppEncoder::new(width, height, HARDWARE_FPS, hardware_kbps(width, height))?) as Box<dyn Encoder>), software);
        }
        software()
    });
    struct StockFocuser;
    impl Focuser for StockFocuser {
        fn position(&self) -> Option<i64> {
            stock("get_focuser_position", serde_json::json!({}))?.as_i64()
        }
        fn move_to(&self, position: i64) -> bool {
            stock("move_focuser", serde_json::json!({"step": position, "ret_step": true})).is_some()
        }
    }
    let svc = Arc::new(ViewService::new(hub.clone(), open, video.clone(), encoders).with_focuser(Box::new(StockFocuser))
        // the album, as the stack daemon has it
        .with_thermometer(Box::new(thermometer)).with_frame_file("/run/freestar/solve.raw".into()).with_album(std::path::PathBuf::from("/boot/Image"))
        // the app's zoom is a stock setting: read it where stock keeps it
        .with_star_gain(gain).with_hd(hd).with_zoom(Box::new(|| stock("get_setting", serde_json::json!({}))?["rtsp_roi_index"].as_u64().map(|v| v as u32)))
        .with_look(Box::new(|| {
            // only the four members stock tells the app of; the rest of its settings stay where they are
            let stack = stock("get_setting", serde_json::json!({}))?["stack"].clone();
            let keys = ["brightness", "contrast", "saturation", "dbe_enable"];
            keys.iter().all(|k| !stack[*k].is_null()).then(|| serde_json::json!({"brightness": stack["brightness"], "contrast": stack["contrast"], "saturation": stack["saturation"], "dbe_enable": stack["dbe_enable"]}))
        })));
    let stop = Arc::new(AtomicBool::new(false));
    let t = {
        let (h, s) = (hub, stop.clone());
        std::thread::spawn(move || server::serve(&tcp, h, s, "/run/freestar/stacked.rgb".into()))
    };
    let v = {
        let s = stop.clone();
        std::thread::spawn(move || rtsp::serve(&stream_tcp, video, s))
    };
    let c = {
        let (svc, s) = (svc.clone(), stop.clone());
        std::thread::spawn(move || serve_control(&unix, &svc, &s))
    };
    while !freestar_camera::v4l2::interrupted() {
        std::thread::sleep(Duration::from_millis(200));
    }
    stop.store(true, Ordering::SeqCst);
    svc.shutdown();
    let _ = (t.join(), v.join(), c.join());
    let _ = std::fs::remove_file(&control);
    ExitCode::SUCCESS
}

#[cfg(not(target_os = "linux"))]
fn main() -> ExitCode {
    eprintln!("freestar-viewd runs on the unit only");
    ExitCode::from(1)
}
