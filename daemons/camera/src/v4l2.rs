//! The real camera: V4L2 on the rkcif raw capture node and the sensor sub-device, through `libc` only.
//! Compiled on Linux; the ioctl numbers and struct layouts follow the 4.19 kernel's `videodev2.h` for armv7.

use crate::device::Device;
use crate::error::CaptureError;
use crate::frame::{unpack_rows_into, RawFrame, SENSOR_HEIGHT, SENSOR_WIDTH};
use crate::sensor::vblank_for;
use std::ffi::CString;
use std::os::raw::{c_int, c_ulong, c_void};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

const BUF_TYPE_MPLANE: u32 = 9; // V4L2_BUF_TYPE_VIDEO_CAPTURE_MPLANE
const MEMORY_MMAP: u32 = 1;
const FIELD_NONE: u32 = 1;
const PIX_FMT_SRGGB12: u32 = 0x3231_4752; // 'RG12'
const BUFFERS: u32 = 3;
const MAX_PLANES: usize = 8;

const CID_EXPOSURE: u32 = 0x0098_0911;
const CID_ANALOGUE_GAIN: u32 = 0x009e_0903; // V4L2_CID_IMAGE_SOURCE_CLASS_BASE (0x009e0900) + 3
const CID_VBLANK: u32 = 0x009e_0901;

/// Set by a SIGINT or SIGTERM handler; the frame wait gives up when it is set, and the camera's drop stops the stream.
/// How often a wait for a frame looks at whether to give up.
const ABORT_LOOK_MS: c_int = 100;

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: c_int) {
    INTERRUPTED.store(true, Ordering::SeqCst);
}

/// True once SIGINT or SIGTERM arrived.
pub fn interrupted() -> bool {
    INTERRUPTED.load(Ordering::SeqCst)
}

/// Makes SIGINT and SIGTERM end a capture cleanly instead of killing the process mid-stream.
pub fn install_signal_handlers() {
    unsafe {
        libc::signal(libc::SIGINT, on_signal as extern "C" fn(c_int) as libc::sighandler_t);
        libc::signal(libc::SIGTERM, on_signal as extern "C" fn(c_int) as libc::sighandler_t);
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PlanePixFormat {
    sizeimage: u32,
    bytesperline: u16,
    reserved: [u16; 6],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PixFormatMplane {
    width: u32,
    height: u32,
    pixelformat: u32,
    field: u32,
    colorspace: u32,
    plane_fmt: [PlanePixFormat; MAX_PLANES],
    num_planes: u8,
    flags: u8,
    ycbcr_enc: u8,
    quantization: u8,
    xfer_func: u8,
    reserved: [u8; 7],
}

/// `struct v4l2_format`: the type, then a 200-byte union aligned like a pointer (it holds `struct v4l2_window`).
#[repr(C)]
struct Format {
    type_: u32,
    fmt: FormatUnion,
}

#[repr(C)]
union FormatUnion {
    pix_mp: PixFormatMplane,
    raw: [u8; 200],
    align: [usize; 0],
}

#[repr(C)]
struct RequestBuffers {
    count: u32,
    type_: u32,
    memory: u32,
    reserved: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Timecode {
    type_: u32,
    flags: u32,
    frames: u8,
    seconds: u8,
    minutes: u8,
    hours: u8,
    userbits: [u8; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Plane {
    bytesused: u32,
    length: u32,
    mem_offset: usize, // the union m: u32 offset, a pointer-sized userptr
    data_offset: u32,
    reserved: [u32; 11],
}

#[repr(C)]
struct Buffer {
    index: u32,
    type_: u32,
    bytesused: u32,
    flags: u32,
    field: u32,
    timestamp: libc::timeval,
    timecode: Timecode,
    sequence: u32,
    memory: u32,
    m: usize, // the union m: for a multi-planar buffer, a pointer to the plane array
    length: u32,
    reserved2: u32,
    reserved: u32,
}

#[repr(C)]
struct Control {
    id: u32,
    value: i32,
}

const fn ioc(dir: u32, nr: u32, size: usize) -> c_ulong {
    ((dir << 30) | ((size as u32) << 16) | ((b'V' as u32) << 8) | nr) as c_ulong
}
const IOC_WRITE: u32 = 1;
const IOC_READ: u32 = 2;
const VIDIOC_S_FMT: c_ulong = ioc(IOC_READ | IOC_WRITE, 5, std::mem::size_of::<Format>());
const VIDIOC_REQBUFS: c_ulong = ioc(IOC_READ | IOC_WRITE, 8, std::mem::size_of::<RequestBuffers>());
const VIDIOC_QUERYBUF: c_ulong = ioc(IOC_READ | IOC_WRITE, 9, std::mem::size_of::<Buffer>());
const VIDIOC_QBUF: c_ulong = ioc(IOC_READ | IOC_WRITE, 15, std::mem::size_of::<Buffer>());
const VIDIOC_DQBUF: c_ulong = ioc(IOC_READ | IOC_WRITE, 17, std::mem::size_of::<Buffer>());
const VIDIOC_STREAMON: c_ulong = ioc(IOC_WRITE, 18, std::mem::size_of::<c_int>());
const VIDIOC_STREAMOFF: c_ulong = ioc(IOC_WRITE, 19, std::mem::size_of::<c_int>());
const VIDIOC_S_CTRL: c_ulong = ioc(IOC_READ | IOC_WRITE, 28, std::mem::size_of::<Control>());

fn ioctl<T>(fd: c_int, request: c_ulong, arg: &mut T) -> Result<(), CaptureError> {
    loop {
        let r = unsafe { libc::ioctl(fd, request as _, arg as *mut T as *mut c_void) };
        if r >= 0 {
            return Ok(());
        }
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() != Some(libc::EINTR) {
            if std::env::var_os("FREESTAR_CAPTURE_DEBUG").is_some() {
                eprintln!("ioctl {request:#010x} failed: {err}");
            }
            return Err(CaptureError::CaptureFailed);
        }
        if INTERRUPTED.load(Ordering::SeqCst) {
            return Err(CaptureError::CaptureFailed);
        }
    }
}

struct Mapped {
    ptr: *mut c_void,
    len: usize,
}

/// The raw capture node and the sensor sub-device, open. Dropping it stops the stream and releases the buffers.
pub struct Camera {
    video: c_int,
    subdev: c_int,
    maps: Vec<Mapped>,
    streaming: bool,
    stride: usize,
    /// The driver's compact memory mode: 12-bit pixels packed two in three bytes (the default on this chip), not 16-bit words.
    compact: bool,
    wait_ms: c_int,
    /// Whether to give up the wait for a frame (the client has gone), asked every `ABORT_LOOK_MS`.
    abort: Option<Box<dyn Fn() -> bool + Send>>,
    /// The black-level sysfs file (`cam_s_off`) when found, and whether we changed it from the default.
    black: Option<std::path::PathBuf>,
    black_changed: bool,
    cg_changed: bool,
}

fn open_node(path: &Path) -> Result<c_int, CaptureError> {
    let c = CString::new(path.to_string_lossy().as_bytes()).map_err(|_| CaptureError::NoNode)?;
    let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
    if fd < 0 {
        Err(CaptureError::NoNode)
    } else {
        Ok(fd)
    }
}

impl Camera {
    /// Opens the nodes and sets the capture format; SRGGB12 at 1920 by 1080 or `bad_format`.
    pub fn open(node: &Path, subdev: &Path) -> Result<Camera, CaptureError> {
        let video = open_node(node)?;
        let sub = match open_node(subdev) {
            Ok(fd) => fd,
            Err(e) => {
                unsafe { libc::close(video) };
                return Err(e);
            }
        };
        let mut cam = Camera { video, subdev: sub, maps: Vec::new(), streaming: false, stride: 0, compact: false, wait_ms: 10_000, abort: None, black: find_black_level(), black_changed: false, cg_changed: false };
        cam.set_format()?;
        Ok(cam)
    }

    fn set_format(&mut self) -> Result<(), CaptureError> {
        let mut f: Format = unsafe { std::mem::zeroed() };
        f.type_ = BUF_TYPE_MPLANE;
        f.fmt.pix_mp.width = SENSOR_WIDTH;
        f.fmt.pix_mp.height = SENSOR_HEIGHT;
        f.fmt.pix_mp.pixelformat = PIX_FMT_SRGGB12;
        f.fmt.pix_mp.field = FIELD_NONE;
        f.fmt.pix_mp.num_planes = 1;
        ioctl(self.video, VIDIOC_S_FMT, &mut f)?;
        let p = unsafe { f.fmt.pix_mp };
        if std::env::var_os("FREESTAR_CAPTURE_DEBUG").is_some() {
            eprintln!(
                "S_FMT gave {}x{} fourcc {:#010x} planes {} bytesperline {} sizeimage {}",
                p.width, p.height, p.pixelformat, p.num_planes, p.plane_fmt[0].bytesperline, p.plane_fmt[0].sizeimage
            );
        }
        if p.width != SENSOR_WIDTH || p.height != SENSOR_HEIGHT || p.pixelformat != PIX_FMT_SRGGB12 || p.num_planes != 1 {
            return Err(CaptureError::BadFormat);
        }
        let stride = p.plane_fmt[0].bytesperline as usize;
        let word = SENSOR_WIDTH as usize * 2; // 16-bit words
        let packed = SENSOR_WIDTH as usize * 3 / 2; // compact 12-bit
        self.stride = if stride == 0 { word } else { stride };
        // A row at least as long as the 16-bit row is word mode; one that holds the packed row but not the word row is compact.
        self.compact = self.stride < word;
        if self.stride < packed {
            return Err(CaptureError::BadFormat);
        }
        Ok(())
    }

    fn set_control(&mut self, id: u32, value: i32) -> Result<(), CaptureError> {
        let mut c = Control { id, value };
        let r = ioctl(self.subdev, VIDIOC_S_CTRL, &mut c);
        if r.is_err() && std::env::var_os("FREESTAR_CAPTURE_DEBUG").is_some() {
            eprintln!("control {id:#010x} = {value} refused");
        }
        r
    }

    fn buffer(index: u32, planes: &mut [Plane; MAX_PLANES]) -> Buffer {
        let mut b: Buffer = unsafe { std::mem::zeroed() };
        b.index = index;
        b.type_ = BUF_TYPE_MPLANE;
        b.memory = MEMORY_MMAP;
        b.m = planes.as_mut_ptr() as usize;
        b.length = 1;
        b
    }

    fn release(&mut self) {
        for m in self.maps.drain(..) {
            unsafe { libc::munmap(m.ptr, m.len) };
        }
        let mut r = RequestBuffers { count: 0, type_: BUF_TYPE_MPLANE, memory: MEMORY_MMAP, reserved: [0; 2] };
        let _ = ioctl(self.video, VIDIOC_REQBUFS, &mut r);
    }
}

/// The sensor driver's `cam_s_off` attribute under the I2C bus, if there is one.
fn find_black_level() -> Option<std::path::PathBuf> {
    for entry in std::fs::read_dir("/sys/bus/i2c/devices").ok()?.flatten() {
        let p = entry.path().join("cam_s_off");
        if p.exists() {
            return Some(p);
        }
    }
    None
}

impl Camera {
    /// Waits until the driver has a frame to take.
    fn wait_for_frame(&mut self) -> Result<(), CaptureError> {
        let mut pfd = libc::pollfd { fd: self.video, events: libc::POLLIN, revents: 0 };
        let end = std::time::Instant::now() + std::time::Duration::from_millis(self.wait_ms as u64);
        loop {
            if INTERRUPTED.load(Ordering::SeqCst) || self.abort.as_ref().is_some_and(|a| a()) {
                return Err(CaptureError::CaptureFailed);
            }
            let left = end.saturating_duration_since(std::time::Instant::now()).as_millis() as c_int;
            let r = unsafe { libc::poll(&mut pfd, 1, left.min(ABORT_LOOK_MS)) };
            if r > 0 {
                break;
            }
            if r == 0 && left > ABORT_LOOK_MS {
                continue;
            }
            if r == 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
                if std::env::var_os("FREESTAR_CAPTURE_DEBUG").is_some() {
                    eprintln!("no frame within {} ms (poll {r})", self.wait_ms);
                }
                return Err(CaptureError::CaptureFailed);
            }
        }
        Ok(())
    }
}

impl Camera {
    /// The driver's conversion gain switch, beside `cam_s_off`.
    fn cg_file(&self) -> Option<std::path::PathBuf> {
        Some(self.black.as_ref()?.with_file_name("cam_s_cg")).filter(|p| p.exists())
    }

    /// Sets the conversion gain for `gain` and returns the register value that goes with it. A driver without the switch stays in low
    /// conversion gain, where the gain is the register.
    fn set_conversion(&mut self, gain: u32) -> u32 {
        let (hcg, register) = crate::sensor::conversion_for(gain);
        let Some(path) = self.cg_file() else { return gain };
        if std::fs::write(path, if hcg { "1" } else { "0" }).is_err() {
            eprintln!("cam_s_cg refused");
            return gain;
        }
        self.cg_changed |= hcg;
        register
    }
}

impl Device for Camera {
    fn set_abort(&mut self, abort: Box<dyn Fn() -> bool + Send>) {
        self.abort = Some(abort);
    }

    fn set_black_offset(&mut self, offset: u32) {
        if let Some(p) = &self.black {
            let ok = std::fs::write(p, offset.to_string()).is_ok();
            self.black_changed |= ok && offset != crate::sensor::BLACK_DEFAULT;
            if !ok && std::env::var_os("FREESTAR_CAPTURE_DEBUG").is_some() {
                eprintln!("cam_s_off = {offset} refused");
            }
        }
    }

    fn set_controls(&mut self, lines: u32, gain: u32) -> Result<(), CaptureError> {
        // The exposure cannot exceed the frame, so the blanking that makes room for it is set first.
        self.set_control(CID_VBLANK, vblank_for(lines).min(i32::MAX as u32) as i32)?;
        self.set_control(CID_EXPOSURE, lines.min(i32::MAX as u32) as i32)?;
        let gain = self.set_conversion(gain);
        self.set_control(CID_ANALOGUE_GAIN, gain as i32)?;
        // The longest wait for a frame: the exposure itself (lines at 29.63 us) plus a margin.
        let exposure_ms = (lines as f64 * crate::sensor::LINE_TIME_US / 1000.0) as u64;
        self.wait_ms = (exposure_ms.saturating_mul(2) + 5000).min(i32::MAX as u64) as c_int;
        Ok(())
    }

    fn start(&mut self) -> Result<(), CaptureError> {
        let mut r = RequestBuffers { count: BUFFERS, type_: BUF_TYPE_MPLANE, memory: MEMORY_MMAP, reserved: [0; 2] };
        ioctl(self.video, VIDIOC_REQBUFS, &mut r)?;
        for index in 0..r.count {
            let mut planes: [Plane; MAX_PLANES] = unsafe { std::mem::zeroed() };
            let mut b = Camera::buffer(index, &mut planes);
            ioctl(self.video, VIDIOC_QUERYBUF, &mut b)?;
            let len = planes[0].length as usize;
            let ptr = unsafe {
                libc::mmap(
                    std::ptr::null_mut(),
                    len,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_SHARED,
                    self.video,
                    planes[0].mem_offset as libc::off_t,
                )
            };
            if ptr == libc::MAP_FAILED {
                return Err(CaptureError::CaptureFailed);
            }
            self.maps.push(Mapped { ptr, len });
            let mut b = Camera::buffer(index, &mut planes);
            ioctl(self.video, VIDIOC_QBUF, &mut b)?;
        }
        let mut t = BUF_TYPE_MPLANE as c_int;
        ioctl(self.video, VIDIOC_STREAMON, &mut t)?;
        self.streaming = true;
        Ok(())
    }

    fn skip_frame(&mut self) -> Result<(), CaptureError> {
        self.wait_for_frame()?;
        let mut planes: [Plane; MAX_PLANES] = unsafe { std::mem::zeroed() };
        let mut b = Camera::buffer(0, &mut planes);
        ioctl(self.video, VIDIOC_DQBUF, &mut b)?;
        let index = b.index;
        let mut b = Camera::buffer(index, &mut planes);
        ioctl(self.video, VIDIOC_QBUF, &mut b)?;
        Ok(())
    }

    fn next_frame(&mut self) -> Result<RawFrame, CaptureError> {
        let mut data = vec![0u16; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize];
        self.next_frame_into(&mut data)?;
        Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: data.into() })
    }

    fn next_frame_into(&mut self, out: &mut [u16]) -> Result<(), CaptureError> {
        let began = std::time::Instant::now();
        self.wait_for_frame()?;
        let waited = began.elapsed();
        let mut planes: [Plane; MAX_PLANES] = unsafe { std::mem::zeroed() };
        let mut b = Camera::buffer(0, &mut planes);
        ioctl(self.video, VIDIOC_DQBUF, &mut b)?;
        let index = b.index as usize;
        let used = planes[0].bytesused as usize;
        let row_bytes = if self.compact { SENSOR_WIDTH as usize * 3 / 2 } else { SENSOR_WIDTH as usize * 2 };
        let need = self.stride * (SENSOR_HEIGHT as usize - 1) + row_bytes;
        let map = self.maps.get(index).ok_or(CaptureError::CaptureFailed)?;
        let done = if used < need || map.len < need || out.len() != (SENSOR_WIDTH * SENSOR_HEIGHT) as usize {
            Err(CaptureError::BadFormat)
        } else {
            let mapped = unsafe { std::slice::from_raw_parts(map.ptr as *const u8, need) };
            let unpacking = std::time::Instant::now();
            unpack_rows_into(mapped, self.stride, SENSOR_WIDTH as usize, SENSOR_HEIGHT as usize, self.compact, out);
            log_split(waited, unpacking.elapsed());
            Ok(())
        };
        // The buffer goes back to the driver whether or not the frame was usable.
        let mut b = Camera::buffer(index as u32, &mut planes);
        let _ = ioctl(self.video, VIDIOC_QBUF, &mut b);
        done
    }

    fn stop(&mut self) {
        if self.streaming {
            let mut t = BUF_TYPE_MPLANE as c_int;
            let _ = ioctl(self.video, VIDIOC_STREAMOFF, &mut t);
            self.streaming = false;
        }
        self.release();
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        self.stop();
        if let (true, Some(p)) = (self.cg_changed, self.cg_file()) {
            let _ = std::fs::write(p, "0");
        }
        if let (true, Some(p)) = (self.black_changed, &self.black) {
            // Leave the sensor driver as found.
            let _ = std::fs::write(p, crate::sensor::BLACK_DEFAULT.to_string());
        }
        unsafe {
            libc::close(self.video);
            libc::close(self.subdev);
        }
    }
}

/// Once every 100 frames, where the time of getting one goes: waiting for the sensor, and copying out of the driver's buffer.
fn log_split(waited: std::time::Duration, unpacked: std::time::Duration) {
    use std::sync::atomic::AtomicU64;
    static SUM: [AtomicU64; 3] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];
    SUM[0].fetch_add(waited.as_micros() as u64, Ordering::Relaxed);
    SUM[1].fetch_add(unpacked.as_micros() as u64, Ordering::Relaxed);
    if SUM[2].fetch_add(1, Ordering::Relaxed) == 99 {
        let [w, u, _] = [0, 1, 2].map(|i| SUM[i].swap(0, Ordering::Relaxed) as f64 / 100_000.0);
        eprintln!("freestar-camerad: waiting for the sensor {w:.1} ms, copying out of the driver's buffer {u:.1} ms (a frame, on average)");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ioctl_numbers_match_the_kernel_header_for_32_bit_arm() {
        if std::mem::size_of::<usize>() != 4 {
            return; // the numbers below are the armv7 ones
        }
        assert_eq!(std::mem::size_of::<Format>(), 204);
        assert_eq!(std::mem::size_of::<Buffer>(), 68);
        assert_eq!(std::mem::size_of::<Plane>(), 60);
        assert_eq!(VIDIOC_S_FMT, 0xc0cc_5605);
        assert_eq!(VIDIOC_REQBUFS, 0xc014_5608);
        assert_eq!(VIDIOC_QUERYBUF, 0xc044_5609);
        assert_eq!(VIDIOC_QBUF, 0xc044_560f);
        assert_eq!(VIDIOC_DQBUF, 0xc044_5611);
        assert_eq!(VIDIOC_STREAMON, 0x4004_5612);
        assert_eq!(VIDIOC_STREAMOFF, 0x4004_5613);
        assert_eq!(VIDIOC_S_CTRL, 0xc008_561c);
    }

    #[test]
    fn control_ids_follow_the_v4l2_class_bases() {
        // V4L2_CID_BASE + 17, and the image-source class (0x009e0900) + 1 and + 3.
        assert_eq!(CID_EXPOSURE, 0x0098_0900 + 17);
        assert_eq!(CID_VBLANK, 0x009e_0900 + 1);
        assert_eq!(CID_ANALOGUE_GAIN, 0x009e_0900 + 3);
    }

    #[test]
    fn a_missing_node_is_no_node() {
        let r = Camera::open(Path::new("/nonexistent/video"), Path::new("/nonexistent/sub"));
        assert_eq!(r.err(), Some(CaptureError::NoNode));
    }
}
