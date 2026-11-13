# seestar_recovery tools

## USB-C loader-mode restore (rkdeveloptool)

The USB-C path is the recovery lifeline: it works even when the OS will not boot.
It drives `rkdeveloptool` on the host to write partitions by sector offset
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

Verify with `rkdeveloptool ld` (prints nothing useful until a device is attached).
On Linux you may need a udev rule for vendor `2207` or to run with sudo.

### Flow

1. Connect the scope via USB-C.
2. Enter loader mode: over SSH the tool runs `sudo reboot loader`
   (`RockusbTool.enter_loader`); the device re-enumerates as `0x2207`.
3. `restore_via_rockusb` waits for the device (default 60 s), then writes each
   planned image with `wl <start_sector>` using the partition table from the backup profile.
4. `RockusbTool.reset()` (`rkdeveloptool rd`) reboots the device.

### Power-cycle recovery

If the scope is stuck in loader mode or a write is interrupted, power-cycle it
(unplug USB-C and power, wait, reconnect). Loader mode is not persistent, and
the stock U-Boot is untouched unless `uboot` was explicitly restored, so the
device can re-enter loader mode and the restore can be retried.
