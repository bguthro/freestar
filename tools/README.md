# seestar_recovery tools

## USB-C loader-mode restore (rkdeveloptool)

The USB-C path is the recovery lifeline for a device whose OS will not boot, but
note the limits of the CLI today: `seestar-restore --via usb` builds its restore
plan from an SSH discovery of the device, so CLI-driven restore needs an
SSH-reachable (booting) device. CLI planning from loader mode / offline is a
future enhancement. For a truly non-booting device, use the manual procedure
below. The USB-C path drives `rkdeveloptool` on the host to write partitions by sector offset
(`rkdeveloptool wl <start_sector> <image>`) while the scope is in Rockchip loader
mode (USB id `2207`, "USB download gadget"). No DRAM-init loader blob is needed.

### Obtaining rkdeveloptool

There is no Homebrew formula. Build from source (dependency: libusb):

    # macOS
    brew install libusb pkg-config autoconf automake libtool
    # Debian/Ubuntu: sudo apt install libusb-1.0-0-dev pkg-config autoconf automake libtool build-essential

    git clone https://github.com/rockchip-linux/rkdeveloptool.git
    cd rkdeveloptool
    autoreconf -i && ./configure && make
    sudo make install        # or put ./rkdeveloptool on your PATH

On a newer toolchain the build fails at `main.cpp` with
`variable length arrays in C++ are a Clang extension [-Werror,-Wvla-cxx-extension]`
— the project compiles with `-Werror`, which recent Clang/GCC promote this
warning to. Build with the error downgraded:

    make CXXFLAGS="-g -O2 -Wno-error -Wno-vla-cxx-extension -Wno-vla-extension -Wno-vla"

(macOS note: Homebrew installs `libtoolize` as `glibtoolize`; if `autoreconf`
can't find `libtoolize`, run it with `LIBTOOLIZE=glibtoolize` and add
`$(brew --prefix libtool)/libexec/gnubin` to `PATH`.)

Verify with `rkdeveloptool ld` (prints nothing useful until a device is attached).
(`rkdeveloptool ver` reads the *chip* version from a connected device, so with no
device it prints "Did not find any rockusb device" — that still confirms the build runs.)
On Linux you may need a udev rule for vendor `2207` or to run with sudo.

### Flow (CLI, device still reachable over SSH)

1. Connect the scope via USB-C.
2. Put the device into loader mode yourself. The CLI does NOT do this and does not
   call `reset()`:

       ssh <user>@<host> sudo reboot loader

   The device re-enumerates as `0x2207`.
3. Run `seestar-restore --via usb ...`; `restore_via_rockusb` waits for the device
   (default 60 s), then writes each planned image with `wl <start_sector>` using
   the partition table from the discovered profile.
4. When finished, power-cycle the scope (unplug USB-C and power, wait, reconnect)
   to return to normal boot.

### Manual recovery (device will not boot)

1. Put the scope in loader mode: `ssh ... sudo reboot loader` if it still boots, or
   the hardware maskrom method otherwise. Confirm with `rkdeveloptool ld`.
2. For each backup image, take its `start_sector` from `manifest.json` and run:

       rkdeveloptool wl <start_sector> <image>

   Never write `uboot` unless you intend to replace the stock bootloader.
3. Power-cycle the scope to boot normally.

### Power-cycle recovery

If the scope is stuck in loader mode or a write is interrupted, power-cycle it
(unplug USB-C and power, wait, reconnect). Loader mode is not persistent, and
the stock U-Boot is untouched unless `uboot` was explicitly restored, so the
device can re-enter loader mode and the restore can be retried.
