#!/usr/bin/env python3
"""Take one picture with the Seestar S50's built-in IMX462, without ZWO's app.

Uses only the Linux kernel interfaces (V4L2, I2C) plus Python 3.7, numpy and
Pillow, all present on firmware 4.27. No ZWO program, library or network API
is called to take the picture. ZWO's camera app is paused while it runs and
started again afterwards. No files outside the output folder are changed.

Read README.md first. Run as root:
    sudo python3 seestar_capture.py --exposure 0.5 --gain 80
"""
import argparse
import ctypes as C
import fcntl
import glob
import mmap
import os
import select
import signal
import sys
import time

import numpy as np

W, H, STRIDE = 1920, 1080, 3072
LINE_US = 4400 / 148.5          # one sensor line: 29.63 us (HMAX / 148.5 MHz)
BLACK = 30                      # 12-bit black level
TYPE = 9                        # V4L2_BUF_TYPE_VIDEO_CAPTURE_MPLANE
MMAP = 1
APP, DAEMON = "zwoair_imager", "zwoair_daemon.s"   # names cut to 15 characters
I2C_BUS, I2C_ADDR = "/dev/i2c-5", 0x1A


class Fail(Exception):
    pass


# --- kernel structures (32-bit ARM layout comes from ctypes' native sizes) ---
class PixMp(C.Structure):
    _fields_ = [("width", C.c_uint32), ("height", C.c_uint32), ("fourcc", C.c_uint32),
                ("field", C.c_uint32), ("colorspace", C.c_uint32),
                ("sizeimage", C.c_uint32), ("bytesperline", C.c_uint32)]


class FmtU(C.Union):
    _fields_ = [("pix", PixMp), ("raw", C.c_uint8 * 200)]


class Format(C.Structure):
    _fields_ = [("type", C.c_uint32), ("fmt", FmtU)]


class ReqBufs(C.Structure):
    _fields_ = [("count", C.c_uint32), ("type", C.c_uint32), ("memory", C.c_uint32),
                ("reserved", C.c_uint32 * 2)]


class Plane(C.Structure):
    _fields_ = [("bytesused", C.c_uint32), ("length", C.c_uint32), ("offset", C.c_ulong),
                ("data_offset", C.c_uint32), ("reserved", C.c_uint32 * 11)]


class Buffer(C.Structure):
    _fields_ = [("index", C.c_uint32), ("type", C.c_uint32), ("bytesused", C.c_uint32),
                ("flags", C.c_uint32), ("field", C.c_uint32),
                ("tv_sec", C.c_long), ("tv_usec", C.c_long), ("timecode", C.c_uint32 * 4),
                ("sequence", C.c_uint32), ("memory", C.c_uint32), ("planes", C.POINTER(Plane)),
                ("length", C.c_uint32), ("reserved2", C.c_uint32), ("request_fd", C.c_uint32)]


class Control(C.Structure):
    _fields_ = [("id", C.c_uint32), ("value", C.c_int32)]


class I2cMsg(C.Structure):
    _fields_ = [("addr", C.c_uint16), ("flags", C.c_uint16), ("len", C.c_uint16), ("buf", C.c_void_p)]


class I2cData(C.Structure):
    _fields_ = [("msgs", C.POINTER(I2cMsg)), ("n", C.c_uint32)]


def _ioc(d, nr, size):
    return (d << 30) | (size << 16) | (ord("V") << 8) | nr


G_FMT = _ioc(3, 4, C.sizeof(Format))
REQBUFS = _ioc(3, 8, C.sizeof(ReqBufs))
QUERYBUF = _ioc(3, 9, C.sizeof(Buffer))
QBUF = _ioc(3, 15, C.sizeof(Buffer))
DQBUF = _ioc(3, 17, C.sizeof(Buffer))
STREAMON, STREAMOFF = _ioc(1, 18, 4), _ioc(1, 19, 4)
S_CTRL = _ioc(3, 28, C.sizeof(Control))
SET_CONVERSION_GAIN = _ioc(1, 0xC6, 4)   # sensor driver's private call: 0 low, 1 high
CID_EXPOSURE, CID_ANALOGUE_GAIN = 0x00980911, 0x009E0903


# --- sensor registers over I2C ---
class Sensor:
    def __init__(self):
        self.fd = os.open(I2C_BUS, os.O_RDWR)

    def read(self, reg, n=1):
        a, b = (C.c_uint8 * 2)(reg >> 8, reg & 255), (C.c_uint8 * n)()
        m = (I2cMsg * 2)(I2cMsg(I2C_ADDR, 0, 2, C.addressof(a)), I2cMsg(I2C_ADDR, 1, n, C.addressof(b)))
        fcntl.ioctl(self.fd, 0x0707, I2cData(m, 2))
        return bytes(b)

    def write(self, reg, data):
        a = (C.c_uint8 * (2 + len(data)))(reg >> 8, reg & 255, *data)
        m = (I2cMsg * 1)(I2cMsg(I2C_ADDR, 0, len(a), C.addressof(a)))
        fcntl.ioctl(self.fd, 0x0707, I2cData(m, 1))
        print("  i2c write 0x%04x = %s" % (reg, bytes(data).hex()))

    def state(self):
        b = self.read(0x3000, 0x23)
        le = lambda r, n: int.from_bytes(b[r - 0x3000:r - 0x3000 + n], "little")
        return dict(standby=b[0] & 1, hcg=(b[9] >> 4) & 1, gain=b[0x14],
                    vmax=le(0x3018, 3) & 0x3FFFF, shs1=le(0x3020, 3) & 0x3FFFF, hmax=le(0x301C, 2))

    def set_exposure_gain(self, lines, gain, hcg):
        vmax = max(1125, lines + 2)
        shs1 = vmax - lines - 1
        fr = (self.read(0x3009)[0] & ~0x10) | (0x10 if hcg else 0)
        self.write(0x3001, [1])                         # hold: apply everything together
        try:
            self.write(0x3009, [fr])
            self.write(0x3014, [gain])
            self.write(0x3018, vmax.to_bytes(3, "little"))
            self.write(0x3020, shs1.to_bytes(3, "little"))
        finally:
            self.write(0x3001, [0])


# --- ZWO app handling ---
def pids(name):
    out = []
    for p in glob.glob("/proc/[0-9]*"):
        try:
            if open(p + "/comm").read().strip() != name:
                continue
            # A process that has already exited lingers as a zombie while its
            # (frozen) parent has not reaped it; it holds no device, so ignore it.
            if open(p + "/stat").read().split(") ", 1)[1].split(" ", 1)[0] == "Z":
                continue
            out.append(int(os.path.basename(p)))
        except OSError:
            pass
    return out


class AppPause:
    """Freeze ZWO's watchdog script, ask the camera app to exit, undo both at the end."""
    def __init__(self, enabled):
        self.enabled, self.frozen = enabled, []

    def __enter__(self):
        if not self.enabled:
            return self
        try:
            for p in pids(DAEMON):
                os.kill(p, signal.SIGSTOP)
                self.frozen.append(p)
            running = pids(APP)
            if running and not self.frozen:
                raise Fail("the camera app runs but its watchdog was not found, so it would not be "
                           "restarted afterwards. Nothing was changed.")
            for p in running:
                os.kill(p, signal.SIGINT)
            end = time.time() + 10
            while pids(APP) and time.time() < end:
                time.sleep(0.2)
            if pids(APP):
                raise Fail("the camera app did not exit. It was left running.")
            print("ZWO camera app stopped")
        except BaseException:
            self.__exit__()
            raise
        return self

    def __exit__(self, *a):
        if not self.frozen:
            return
        for p in self.frozen:
            os.kill(p, signal.SIGCONT)
        self.frozen = []
        end = time.time() + 20
        while not pids(APP) and time.time() < end:
            time.sleep(0.5)
        print("ZWO camera app restarted" if pids(APP) else
              "WARNING: ZWO camera app has not come back. Reboot the Seestar to restore it.")


# --- capture ---
def find_subdev():
    for n in glob.glob("/sys/class/video4linux/v4l-subdev*"):
        if "imx462" in open(n + "/name").read():
            return "/dev/" + os.path.basename(n)
    raise Fail("no IMX462 found. This script is for the Seestar S50.")


def capture(video, args):
    lines = max(1, int(round(args.exposure * 1e6 / LINE_US)))
    hcg = args.gain >= 80
    again = (args.gain - 80) // 3 if hcg else args.gain // 3
    subdev = find_subdev()
    vfd = os.open(video, os.O_RDWR | os.O_NONBLOCK)
    sfd = -1
    maps, streaming, requested = [], False, False
    sensor = Sensor()
    try:
        f = Format(type=TYPE)
        fcntl.ioctl(vfd, G_FMT, f)
        p = f.fmt.pix
        cc = p.fourcc.to_bytes(4, "little").decode("ascii", "replace")
        if (p.width, p.height, cc) != (W, H, "RG12"):
            raise Fail("unexpected video format %dx%d %s. Start the Seestar normally once, then retry."
                       % (p.width, p.height, cc))
        if sensor.state()["standby"] == 0:
            raise Fail("the camera is streaming. Stop any view or stack first.")
        # Opening this node puts exposure and gain back to defaults, so keep it open.
        sfd = os.open(subdev, os.O_RDWR)
        first_lines = 1000 if args.control == "i2c" else lines
        if args.control == "driver":
            fcntl.ioctl(sfd, SET_CONVERSION_GAIN, C.c_uint32(int(hcg)))
            fcntl.ioctl(sfd, S_CTRL, Control(CID_ANALOGUE_GAIN, again))
        fcntl.ioctl(sfd, S_CTRL, Control(CID_EXPOSURE, first_lines))

        rb = ReqBufs(3, TYPE, MMAP)
        fcntl.ioctl(vfd, REQBUFS, rb)
        requested = True

        def buf(i=0):
            pl = (Plane * 1)()
            return Buffer(index=i, type=TYPE, memory=MMAP, planes=pl, length=1), pl
        for i in range(rb.count):
            b, pl = buf(i)
            fcntl.ioctl(vfd, QUERYBUF, b)
            maps.append(mmap.mmap(vfd, pl[0].length, mmap.MAP_SHARED, mmap.PROT_READ, offset=pl[0].offset))
            fcntl.ioctl(vfd, QBUF, b)
        fcntl.ioctl(vfd, STREAMON, C.c_uint32(TYPE))
        streaming = True

        def frame(limit):
            if not select.select([vfd], [], [], limit)[0]:
                raise Fail("no frame arrived within %.0f s" % limit)
            b, pl = buf()
            fcntl.ioctl(vfd, DQBUF, b)
            return b

        skip = 1
        if args.control == "i2c":
            fcntl.ioctl(vfd, QBUF, frame(5))            # streaming works, now take over
            print("setting exposure and gain over I2C")
            sensor.set_exposure_gain(lines, again, hcg)
            skip = 3                                    # frames begun with the old settings
        limit, last = 2 * args.exposure + 5, None
        for _ in range(skip):
            b = frame(limit)
            last = b.tv_sec + b.tv_usec / 1e6
            fcntl.ioctl(vfd, QBUF, b)
        b = frame(limit)
        period = b.tv_sec + b.tv_usec / 1e6 - last
        raw = maps[b.index][:STRIDE * H]
        st = sensor.state()
        if (st["hcg"], st["gain"]) != (int(hcg), again):
            raise Fail("gain did not take effect: %s" % st)
        print("sensor registers: %s" % st)
        print("exposure %.4f s (%d lines), time between frames %.4f s" % (lines * LINE_US / 1e6, lines, period))
        return raw, lines * LINE_US / 1e6
    finally:
        # Put everything back; the kernel driver sets the sensor up afresh at every start.
        if streaming:
            fcntl.ioctl(vfd, STREAMOFF, C.c_uint32(TYPE))
        for m in maps:
            m.close()
        if requested:
            fcntl.ioctl(vfd, REQBUFS, ReqBufs(0, TYPE, MMAP))
        if sfd >= 0:
            fcntl.ioctl(sfd, SET_CONVERSION_GAIN, C.c_uint32(0))
            fcntl.ioctl(sfd, S_CTRL, Control(CID_ANALOGUE_GAIN, 0))
            os.close(sfd)
        os.close(vfd)
        os.close(sensor.fd)


# --- image files ---
def unpack12(raw):
    """Packed 12-bit: two pixels in three bytes, low bits first."""
    b = np.frombuffer(raw, np.uint8).reshape(H, STRIDE)[:, :W * 3 // 2].astype(np.uint16)
    out = np.empty((H, W), np.uint16)
    out[:, 0::2] = b[:, 0::3] | ((b[:, 1::3] & 15) << 8)
    out[:, 1::2] = (b[:, 1::3] >> 4) | (b[:, 2::3] << 4)
    return out


def write_fits(path, img, exposure, gain):
    cards = [("SIMPLE", "T"), ("BITPIX", "16"), ("NAXIS", "2"), ("NAXIS1", str(W)), ("NAXIS2", str(H)),
             ("BZERO", "32768"), ("BSCALE", "1"), ("EXPTIME", "%.6f" % exposure), ("GAIN", str(gain)),
             ("BAYERPAT", "'RGGB    '"), ("INSTRUME", "'IMX462  '")]
    head = "".join(("%-8s= %20s" % (k, v)).ljust(80) if v[0] != "'" else ("%-8s= %s" % (k, v)).ljust(80)
                   for k, v in cards) + "END".ljust(80)
    head = head.ljust(-(-len(head) // 2880) * 2880)
    data = (img.astype(np.int32) - 32768).astype(">i2").tobytes()
    with open(path, "wb") as fh:
        fh.write(head.encode("ascii"))
        fh.write(data + b"\0" * (-len(data) % 2880))


def picture(img):
    """Half-size colour picture: one colour pixel per RGGB block, balanced and stretched."""
    a = img.astype(np.float32) - BLACK
    rgb = np.dstack([a[0::2, 0::2], (a[0::2, 1::2] + a[1::2, 0::2]) / 2, a[1::2, 1::2]])
    med = np.maximum([np.median(rgb[..., i]) for i in range(3)], 1.0)
    rgb *= np.clip(med[1] / med, 0.4, 3.0)
    lo, hi = np.percentile(rgb, (0.5, 99.7))
    rgb = np.clip((rgb - lo) / max(hi - lo, 20.0), 0, 1)
    return (255 * np.arcsinh(5 * rgb) / np.arcsinh(5)).astype(np.uint8)


def main():
    ap = argparse.ArgumentParser(description="Take one picture with the Seestar S50 sensor without ZWO's app.")
    ap.add_argument("--exposure", type=float, default=0.5, help="seconds, 0.0001 to 10 (default 0.5)")
    ap.add_argument("--gain", type=int, default=80, help="0 to 300, in 0.1 dB steps (default 80)")
    ap.add_argument("--control", choices=("driver", "i2c"), default="driver",
                    help="set exposure and gain through the kernel driver (default) or straight into the "
                         "sensor's registers over I2C (up to 3 s)")
    ap.add_argument("--out", default=".", help="output folder (default: current)")
    ap.add_argument("--share", action="store_true",
                    help="leave ZWO's app running. It must be idle, and it will not know that exposure and "
                         "gain were reset")
    ap.add_argument("--yes", action="store_true", help="do not ask before stopping ZWO's app")
    args = ap.parse_args()
    if not 0.0001 <= args.exposure <= (3 if args.control == "i2c" else 10):
        ap.error("exposure out of range")
    if not 0 <= args.gain <= 300:
        ap.error("gain out of range")
    if os.geteuid() != 0:
        sys.exit("run this with sudo")
    if not args.share and not args.yes:
        print("This stops ZWO's camera app for a few seconds. Park the scope and end any session first.")
        if input("Continue? [y/N] ").strip().lower() != "y":
            sys.exit("cancelled, nothing changed")

    def on_signal(*_):
        raise Fail("interrupted")
    for s in (signal.SIGTERM, signal.SIGHUP, signal.SIGINT):
        signal.signal(s, on_signal)
    os.makedirs(args.out, exist_ok=True)
    try:
        with AppPause(not args.share):
            raw, exposure = capture("/dev/video1", args)
    except (Fail, OSError) as e:
        sys.exit("FAILED: %s" % e)
    img = unpack12(raw)
    base = os.path.join(args.out, time.strftime("imx462_%Y%m%d-%H%M%S"))
    write_fits(base + ".fits", img, exposure, args.gain)
    from PIL import Image
    Image.fromarray(picture(img)).save(base + ".png")
    print("pixels: min %d, mean %.1f, max %d (black is about %d, full is 4095)"
          % (img.min(), img.mean(), img.max(), BLACK))
    print("saved %s.fits and %s.png" % (base, base))


if __name__ == "__main__":
    main()
