//! `freestar-stackd`: the live stack (and `start_auto_focuse`, which sweeps the focuser and needs `/dev/eaf-misc`). Starts, grows and saves a stack from the camera service's frames; the methods are on a Unix
//! control socket. Run it with the stock world stopped, after `freestar-camerad`. A command, not a service: nothing starts it.

use freestar_camera::client::Stream;
use freestar_camera::sensor::sensor_gain_for_stock;
use freestar_imaging::register::Pose;
use freestar_imaging::stackd::{serve_control, Opener, SaveFlags, Solve, Source, StackService};
use freestar_solver::astrometry::Astrometry;
use freestar_solver::solve::{RunOptions, SolveReport, Solver};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Where stock's root is mounted read-only under a Freestar boot (its astrometry.net and index files are read there).
const STOCK_ROOT: &str = "/run/freestar/stock-world";

const USAGE: &str = "usage: freestar-stackd [--album DIR] [--tiles DIR] [--camera SOCKET] [--control SOCKET] [--metrics ADDR] [--otlp URL]";

static STOP: AtomicBool = AtomicBool::new(false);
extern "C" fn on_signal(_: i32) {
    STOP.store(true, Ordering::SeqCst);
}

#[derive(Debug)]
struct Args {
    album: PathBuf,
    tiles: PathBuf,
    camera: PathBuf,
    control: PathBuf,
    metrics: Option<String>,
    otlp: Option<String>,
    help: bool,
}

/// Every option takes a value, except `-h` and `--help`. Any other argument is a usage error.
fn parse(args: &[String]) -> Result<Args, String> {
    let mut a = Args {
        album: PathBuf::from("/boot/Image"),
        tiles: RunOptions::default().tiles_dir,
        camera: PathBuf::from("/run/freestar/camera.sock"),
        control: PathBuf::from("/run/freestar/stack.sock"),
        metrics: None,
        otlp: None,
        help: false,
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match (arg.as_str(), it.next()) {
            ("--album", Some(v)) => a.album = PathBuf::from(v),
            ("--tiles", Some(v)) => a.tiles = PathBuf::from(v),
            ("--camera", Some(v)) => a.camera = PathBuf::from(v),
            ("--control", Some(v)) => a.control = PathBuf::from(v),
            ("--metrics", Some(v)) => a.metrics = Some(v.clone()),
            ("--otlp", Some(v)) => a.otlp = Some(v.clone()),
            ("-h" | "--help", _) => {
                a.help = true;
                return Ok(a);
            }
            _ => return Err(USAGE.to_string()),
        }
    }
    Ok(a)
}

/// Binds the control socket (mode 0660), replacing a stale socket but never any other kind of file.
fn bind_control(control: &std::path::Path) -> Result<UnixListener, String> {
    if let Some(dir) = control.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(m) = std::fs::symlink_metadata(control) {
        if !m.file_type().is_socket() {
            return Err(format!("{} exists and is not a socket", control.display()));
        }
        let _ = std::fs::remove_file(control);
    }
    let listener = UnixListener::bind(control).map_err(|e| format!("cannot bind {}: {e}", control.display()))?;
    let _ = std::fs::set_permissions(control, std::fs::Permissions::from_mode(0o660));
    Ok(listener)
}

/// Asks the stock imager one parameterless request and gives the `result` of its reply, skipping events that come first. None when the
/// imager is not there, does not answer within `timeout`, or answers with a nonzero code. Never logs the reply.
fn stock_result(addr: &str, method: &str, timeout: Duration) -> Option<serde_json::Value> {
    stock_call(addr, method, None, timeout)
}

/// As `stock_result`, with the request's `params` when there are any.
fn stock_call(addr: &str, method: &str, params: Option<serde_json::Value>, timeout: Duration) -> Option<serde_json::Value> {
    use std::io::{BufRead, BufReader, Write};
    let sock = addr.parse::<std::net::SocketAddr>().ok()?;
    let mut s = std::net::TcpStream::connect_timeout(&sock, timeout).ok()?;
    let end = std::time::Instant::now() + timeout;
    s.set_write_timeout(Some(timeout)).ok()?;
    let mut request = serde_json::json!({"id": 1, "method": method});
    if let Some(p) = params {
        request["params"] = p;
    }
    s.write_all(format!("{request}\r\n").as_bytes()).ok()?;
    let mut r = BufReader::new(s);
    let mut line = String::new();
    loop {
        let left = end.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return None;
        }
        r.get_ref().set_read_timeout(Some(left)).ok()?;
        line.clear();
        if r.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let v: serde_json::Value = serde_json::from_str(line.trim()).ok().unwrap_or_default();
        if v.get("method").and_then(|m| m.as_str()) == Some(method) {
            return (v.get("code").and_then(|c| c.as_i64()) == Some(0)).then(|| v["result"].clone());
        }
    }
}

/// The focuser as the stock imager drives it, which is what the app's manual focus and the scenery autofocus use: the stock imager
/// is running beside us under the hand-over, so a second driver on `/dev/eaf-misc` would race it.
struct StockFocuser;

impl StockFocuser {
    const STOCK: &'static str = "127.0.0.1:4700";
}

impl freestar_imaging::focus::Focuser for StockFocuser {
    fn position(&mut self) -> Result<i64, &'static str> {
        stock_result(Self::STOCK, "get_focuser_position", Duration::from_secs(3)).and_then(|v| v.as_i64()).ok_or("focuser")
    }
    fn move_to(&mut self, position: i64) -> Result<(), &'static str> {
        let from = self.position()?;
        stock_call(Self::STOCK, "move_focuser", Some(serde_json::json!({"step": position, "ret_step": true})), Duration::from_secs(5)).ok_or("focuser")?;
        // the reply comes before the motor has arrived, and frames already on their way still show the old place: the clock
        // (measured on the unit for the scenery focus: 0.8 s and 1.5 ms a step) says when a frame counts
        std::thread::sleep(Duration::from_millis(800 + from.abs_diff(position) * 3 / 2));
        Ok(())
    }
}

/// Where the mount points, degrees of date, asked of the stock imager (its guider is the one that knows): RA comes in hours.
fn mount_position(addr: &str, timeout: Duration) -> Option<(f64, f64)> {
    let v = stock_result(addr, "scope_get_equ_coord", timeout)?;
    Some((v["ra"].as_f64()? * 15.0, v["dec"].as_f64()?))
}

/// The frame count of the app's continuous capture: stock's `stack.capt_num`, only while `stack.cont_capt` is on and the count is above 0.
fn capture_mode(addr: &str, timeout: Duration) -> Option<u32> {
    let v = stock_result(addr, "get_setting", timeout)?;
    let stack = &v["stack"];
    let n = stack["capt_num"].as_u64().filter(|n| *n > 0)?;
    (stack["cont_capt"].as_bool() == Some(true)).then(|| u32::try_from(n).unwrap_or(u32::MAX))
}

/// Stock's `stack.save_discrete_frame` and `stack.save_discrete_ok_frame`: which frames the app wants kept. None when stock cannot
/// be read or either is not a boolean (every frame is then saved).
fn save_flags(addr: &str, timeout: Duration) -> Option<SaveFlags> {
    let v = stock_result(addr, "get_setting", timeout)?;
    let stack = &v["stack"];
    Some(SaveFlags { all: stack["save_discrete_frame"].as_bool()?, ok: stack["save_discrete_ok_frame"].as_bool()? })
}

/// Stock's `stack_lenhance`: the app's light-pollution filter. Off when it cannot be read.
fn lp_filter_on(addr: &str, timeout: Duration) -> bool {
    stock_result(addr, "get_setting", timeout).is_some_and(|v| v["stack_lenhance"] == true)
}

/// Stock's `exp_ms.stack_l`: the exposure the app is set to. None when it cannot be read (the stack then takes the default).
fn stack_exposure(addr: &str, timeout: Duration) -> Option<u64> {
    stock_result(addr, "get_setting", timeout)?["exp_ms"]["stack_l"].as_u64()
}

/// Stock's `stack.dbe_enable`: the app's switch for removing the background gradient. Off when it cannot be read.
fn dbe_enabled(addr: &str, timeout: Duration) -> bool {
    stock_result(addr, "get_setting", timeout).is_some_and(|v| v["stack"]["dbe_enable"] == true)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Args { album, tiles, camera, control, metrics, otlp, help } = match parse(&args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    if help {
        eprintln!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    // a unit with no tiles at all still stacks: its frames are solved by stock's astrometry.net (without this the service exited at
    // once and systemd started it again for ever, seen on a unit 2026-12-24)
    let mut solver = match Solver::new_or_empty(&tiles) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("freestar-stackd: {}: {e}", tiles.display());
            return ExitCode::from(2);
        }
    };
    if !tiles.join("tiles.json").exists() {
        eprintln!("freestar-stackd: no tile index in {}: frames are solved by astrometry.net alone", tiles.display());
    }
    let opts_tiles = tiles.clone();
    // stock's astrometry.net, read in place, for the sky our tiles do not cover (present when the stock world is mounted)
    let astrometry = Path::new(STOCK_ROOT).join("usr/bin/solve-field").exists().then(|| Astrometry::stock(Path::new(STOCK_ROOT)));
    // a second solver for a goto whose mount does not know where it points: astrometry.net over the whole sky, no tile
    let wide: Option<Solve> = astrometry.clone().and_then(|a| {
        let (mut solver, tiles) = (Solver::new_or_empty(&tiles).ok()?, opts_tiles.clone());
        Some(Box::new(move |frame: &_, det: &_, hint| {
            let opts = RunOptions { tiles_dir: tiles.clone(), hint, astrometry: Some(a.clone()), blind: true, ..RunOptions::default() };
            match solver.solve_detected(frame, det, &opts) {
                SolveReport::Solved(s) => Ok(Pose::from(&s)),
                SolveReport::Failed(f) => Err(f.reason),
            }
        }) as Solve)
    });
    let solve: Solve = Box::new(move |frame, det, hint| {
        let opts = RunOptions { tiles_dir: opts_tiles.clone(), hint, astrometry: astrometry.clone(), ..RunOptions::default() };
        match solver.solve_detected(frame, det, &opts) {
            SolveReport::Solved(s) => Ok(Pose::from(&s)),
            SolveReport::Failed(f) => Err(f.reason),
        }
    });
    // the connection to the camera daemon, kept so a stop can cut it
    let live: Arc<Mutex<Option<Arc<freestar_camera::client::Control>>>> = Arc::new(Mutex::new(None));
    let slot = live.clone();
    let open: Opener = Box::new(move |exposure_us, stock_gain| {
        let gain = sensor_gain_for_stock(stock_gain)?;
        let wait = Duration::from_micros(exposure_us * 2) + Duration::from_secs(20);
        // the service turns every failure here into 207: the reason is only in this line (a start refused three times on a unit,
        // 2026-12-24, could not be explained without it)
        let mut s = Stream::open(&camera, exposure_us, gain, wait).inspect_err(|e| eprintln!("freestar-stackd: camera open failed at {exposure_us} us: {}", e.reason()))?;
        *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(s.control());
        let source: Source = Box::new(move || s.next_frame());
        Ok(source)
    });
    let listener = match bind_control(&control) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("freestar-stackd: {e}");
            return ExitCode::from(1);
        }
    };
    unsafe {
        libc_signal(libc_sigint(), on_signal);
        libc_signal(libc_sigterm(), on_signal);
    }
    let registry = freestar_telemetry::Registry::new();
    freestar_telemetry::serve_or_warn(registry.clone(), metrics.as_deref(), "freestar-stackd");
    let mut service = StackService::new(album, open, solve);
    if let Some(w) = wide {
        service = service.with_wide_solve(w);
    }
    let mut service = service.with_metrics(registry).with_focuser(|| {
        // The stock imager runs beside us under the hand-over: ask it to move the focuser. With it stopped, drive the node ourselves.
        if stock_result(StockFocuser::STOCK, "get_focuser_position", Duration::from_secs(2)).is_some() {
            return Ok(Box::new(StockFocuser) as Box<dyn freestar_imaging::focus::Focuser + Send>);
        }
        // Opened for each auto-focus run, so the driver node is held only while one runs. The position is stock's own file.
        let device = freestar_imaging::focuser::EafDevice::open("/dev/eaf-misc")?;
        let store = freestar_imaging::focuser::EafXml(PathBuf::from("/home/pi/.ZWO/eaf.xml"));
        Ok(Box::new(freestar_imaging::focuser::EafFocuser::new(device, store)) as Box<dyn freestar_imaging::focus::Focuser + Send>)
    })
    .with_focus_center(|| freestar_imaging::focuser::factory_focal_pos(std::path::Path::new("/home/pi/.ZWO/ASIAIR_imager.xml")))
    // The app's stack start carries no coordinates: the hint is where the mount points, asked of the stock imager.
    .with_mount_hint(|| mount_position("127.0.0.1:4700", Duration::from_secs(2)))
    // the app's continuous capture (a frame count) is a stock setting, read at each start
    .with_capture_mode(|| capture_mode("127.0.0.1:4700", Duration::from_secs(2)))
    // the frame a goto is centered by, left by the view daemon
    .with_solve_file(PathBuf::from("/run/freestar/solve.raw"))
    // the picture the app is shown, which the view daemon serves on 4800
    .with_preview(PathBuf::from("/run/freestar/stacked.rgb"))
    .with_dbe(|| dbe_enabled("127.0.0.1:4700", Duration::from_secs(2)))
    .with_quality(|d| d.quality())
    .with_save_flags(|| save_flags("127.0.0.1:4700", Duration::from_secs(2)))
    .with_lp_filter(|| lp_filter_on("127.0.0.1:4700", Duration::from_secs(2)))
    .with_stack_exposure(|| stack_exposure("127.0.0.1:4700", Duration::from_secs(2)))
    .with_camera_cancel(move || {
        if let Some(s) = live.lock().unwrap_or_else(|e| e.into_inner()).take() {
            s.cut();
        }
    });
    if let Some(tracer) = freestar_telemetry::Tracer::from_endpoint(otlp.as_deref(), "freestar-stackd", "freestar-stackd") {
        service = service.with_tracer(tracer);
    }
    let svc = Arc::new(service);
    let stop = AtomicBool::new(false);
    std::thread::scope(|sc| {
        sc.spawn(|| serve_control(&listener, &svc, &stop));
        while !STOP.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(200));
        }
        stop.store(true, Ordering::SeqCst);
    });
    svc.shutdown();
    let _ = std::fs::remove_file(&control);
    ExitCode::SUCCESS
}

extern "C" {
    #[link_name = "signal"]
    fn c_signal(signum: i32, handler: extern "C" fn(i32)) -> usize;
}
unsafe fn libc_signal(sig: i32, h: extern "C" fn(i32)) {
    c_signal(sig, h);
}
fn libc_sigint() -> i32 {
    2
}
fn libc_sigterm() -> i32 {
    15
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(a: &[&str]) -> Result<Args, String> {
        parse(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn no_arguments_gives_the_defaults() {
        let a = p(&[]).unwrap();
        assert_eq!(a.album, PathBuf::from("/boot/Image"));
        assert_eq!(a.camera, PathBuf::from("/run/freestar/camera.sock"));
        assert_eq!(a.control, PathBuf::from("/run/freestar/stack.sock"));
        assert_eq!((a.metrics, a.otlp), (None, None));
    }

    #[test]
    fn every_option_takes_its_value() {
        let a = p(&["--album", "/a", "--tiles", "/t", "--camera", "/c", "--control", "/k", "--metrics", "127.0.0.1:9", "--otlp", "http://x"]).unwrap();
        assert_eq!((a.album, a.tiles, a.camera, a.control), (PathBuf::from("/a"), PathBuf::from("/t"), PathBuf::from("/c"), PathBuf::from("/k")));
        assert_eq!((a.metrics.as_deref(), a.otlp.as_deref()), (Some("127.0.0.1:9"), Some("http://x")));
    }

    #[test]
    fn an_unknown_option_or_a_missing_value_is_a_usage_error() {
        assert_eq!(p(&["--spin"]).unwrap_err(), USAGE);
        assert_eq!(p(&["--album"]).unwrap_err(), USAGE);
        assert_eq!(p(&["--control", "/k", "extra"]).unwrap_err(), USAGE);
    }

    #[test]
    fn help_is_not_an_error() {
        assert!(matches!(parse(&["--help".to_string()]), Ok(a) if a.help));
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("freestar-stackd-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn binding_makes_the_directory_and_a_group_writable_socket() {
        let d = dir("bind");
        let path = d.join("sub/stack.sock");
        let _l = bind_control(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o660);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn binding_replaces_a_stale_socket() {
        let d = dir("stale");
        let path = d.join("stack.sock");
        drop(bind_control(&path).unwrap());
        assert!(path.exists(), "the first listener left its socket file behind");
        let _l = bind_control(&path).unwrap();
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn binding_refuses_to_replace_a_file_that_is_not_a_socket() {
        let d = dir("file");
        std::fs::create_dir_all(&d).unwrap();
        let path = d.join("stack.sock");
        std::fs::write(&path, "precious").unwrap();
        let e = bind_control(&path).unwrap_err();
        assert!(e.contains("is not a socket"), "{e}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "precious");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A fake stock imager on a loopback port: it answers every request line with `lines` (each sent as one line, in order).
    fn fake_stock(lines: Vec<String>) -> std::net::SocketAddr {
        use std::io::{BufRead, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((mut s, _)) = l.accept() {
                let mut line = String::new();
                let _ = std::io::BufReader::new(s.try_clone().unwrap()).read_line(&mut line);
                for l in lines {
                    let _ = s.write_all(format!("{l}\r\n").as_bytes());
                }
                std::thread::sleep(Duration::from_millis(300));
            }
        });
        addr
    }

    #[test]
    fn the_mount_position_is_read_past_an_event_and_ra_hours_become_degrees() {
        let addr = fake_stock(vec![
            r#"{"Event":"ScopeTrack","state":"off","tracking":false,"error":"below horizon","code":270}"#.into(),
            r#"{"jsonrpc":"2.0","method":"scope_get_equ_coord","result":{"ra":3.8,"dec":24.1},"code":0,"id":1}"#.into(),
        ]);
        let (ra, dec) = mount_position(&addr.to_string(), Duration::from_secs(2)).unwrap();
        assert!((ra - 57.0).abs() < 1e-9 && (dec - 24.1).abs() < 1e-9, "{ra} {dec}");
    }

    #[test]
    fn a_mount_that_errors_stays_silent_or_is_not_there_gives_no_position() {
        let err = fake_stock(vec![r#"{"jsonrpc":"2.0","method":"scope_get_equ_coord","error":"fail to operate","code":207,"id":1}"#.into()]);
        assert_eq!(mount_position(&err.to_string(), Duration::from_secs(2)), None);
        let silent = fake_stock(vec![]);
        let t = std::time::Instant::now();
        assert_eq!(mount_position(&silent.to_string(), Duration::from_millis(150)), None);
        assert!(t.elapsed() < Duration::from_secs(1));
        let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        assert_eq!(mount_position(&gone.to_string(), Duration::from_secs(1)), None);
    }

    #[test]
    fn dbe_is_on_only_when_stock_says_so() {
        let reply = |stack: &str| format!(r#"{{"jsonrpc":"2.0","method":"get_setting","result":{{"stack":{stack}}},"code":0,"id":1}}"#);
        let on = fake_stock(vec![reply(r#"{"dbe_enable":true}"#)]);
        assert!(dbe_enabled(&on.to_string(), Duration::from_secs(2)));
        let off = fake_stock(vec![reply(r#"{"dbe_enable":false}"#)]);
        assert!(!dbe_enabled(&off.to_string(), Duration::from_secs(2)));
        let silent = fake_stock(vec![]);
        assert!(!dbe_enabled(&silent.to_string(), Duration::from_millis(150)));
    }

    #[test]
    fn the_light_pollution_filter_is_on_only_when_stock_says_so() {
        let reply = |v: bool| format!(r#"{{"jsonrpc":"2.0","method":"get_setting","result":{{"stack_lenhance":{v}}},"code":0,"id":1}}"#);
        assert!(lp_filter_on(&fake_stock(vec![reply(true)]).to_string(), Duration::from_secs(2)));
        assert!(!lp_filter_on(&fake_stock(vec![reply(false)]).to_string(), Duration::from_secs(2)));
        assert!(!lp_filter_on(&fake_stock(vec![]).to_string(), Duration::from_millis(150)));
    }

    #[test]
    fn the_capture_mode_is_the_frame_count_only_while_continuous_capture_is_on() {
        let reply = |stack: &str| format!(r#"{{"jsonrpc":"2.0","method":"get_setting","result":{{"lang":"en","stack":{stack}}},"code":0,"id":1}}"#);
        let on = fake_stock(vec![reply(r#"{"cont_capt":true,"capt_type":"cont_capt","capt_num":5}"#)]);
        assert_eq!(capture_mode(&on.to_string(), Duration::from_secs(2)), Some(5));
        let off = fake_stock(vec![reply(r#"{"cont_capt":false,"capt_type":"stack","capt_num":5}"#)]);
        assert_eq!(capture_mode(&off.to_string(), Duration::from_secs(2)), None);
        let unset = fake_stock(vec![reply(r#"{"capt_num":5}"#)]);
        assert_eq!(capture_mode(&unset.to_string(), Duration::from_secs(2)), None, "no cont_capt key: not continuous");
        let zero = fake_stock(vec![reply(r#"{"cont_capt":true,"capt_num":0}"#)]);
        assert_eq!(capture_mode(&zero.to_string(), Duration::from_secs(2)), None);
        let none = fake_stock(vec![r#"{"jsonrpc":"2.0","method":"get_setting","error":"fail","code":207,"id":1}"#.into()]);
        assert_eq!(capture_mode(&none.to_string(), Duration::from_millis(300)), None);
    }

    #[test]
    fn save_flags_read_both_booleans_from_the_stack_block() {
        let reply = |stack: &str| format!(r#"{{"jsonrpc":"2.0","method":"get_setting","result":{{"stack":{stack}}},"code":0,"id":1}}"#);
        let stock = fake_stock(vec![reply(r#"{"save_discrete_frame":false,"save_discrete_ok_frame":true}"#)]);
        assert_eq!(save_flags(&stock.to_string(), Duration::from_secs(2)), Some(SaveFlags { all: false, ok: true }));
        let stock = fake_stock(vec![reply(r#"{"save_discrete_frame":true,"save_discrete_ok_frame":false}"#)]);
        assert_eq!(save_flags(&stock.to_string(), Duration::from_secs(2)), Some(SaveFlags { all: true, ok: false }));
    }

    #[test]
    fn save_flags_are_none_when_a_flag_is_missing_or_stock_is_down() {
        let reply = |stack: &str| format!(r#"{{"jsonrpc":"2.0","method":"get_setting","result":{{"stack":{stack}}},"code":0,"id":1}}"#);
        assert_eq!(save_flags(&fake_stock(vec![reply(r#"{"save_discrete_frame":true}"#)]).to_string(), Duration::from_secs(2)), None);
        assert_eq!(save_flags(&fake_stock(vec![reply(r#"{"save_discrete_frame":"true","save_discrete_ok_frame":true}"#)]).to_string(), Duration::from_secs(2)), None, "a string is not a flag");
        assert_eq!(save_flags(&fake_stock(vec![]).to_string(), Duration::from_millis(150)), None);
    }
}
