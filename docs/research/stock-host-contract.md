# The stock host contract: what ZWO's daemons expect from the host

Research note for Freestar P2 (`docs/superpowers/plans/2026-12-04-freestar-p2-first-boot.md`,
Task 1). Written by a researcher who read ZWO's start-up scripts on the
owner's S50 (stock firmware 7.75, app 3.2.0) over SSH, read-only, on
2026-12-04. It records **behaviour and data only**. Later tasks build host
stand-ins from this note and do not read ZWO's scripts.

All facts are OBSERVED (2026-12-04) unless labelled otherwise. "The stock
world" means stock p6 run as a chroot that shares the host's namespaces
(design §6).

## 1. How the daemons start

1. systemd runs `rc-local.service`, which runs `/etc/rc.local` as root, at
   the end of boot.
2. `rc.local`, in order:
   1. `insmod` from `/lib/modules/$(uname -r)/…`:
      - `exfat`;
      - `pwm_gpio`, `eaf`, `pwrled_gpio`;
      - `video_rkisp`, `video_rkispp`;
   2. `sleep 3`;
   3. writes `1` to `/sys/module/video_rkcif/parameters/clr_unready_dev` and
      `/sys/module/video_rkisp/parameters/clr_unready_dev`, and `1 1 1 0` to
      `/sys/devices/platform/rkcif_mipi_lvds/compact_test`;
   4. NAT for the AP: `iptables -t nat -A POSTROUTING -s 10.0.0.0/24 -o
      wlan0 -j MASQUERADE`, and `net.ipv4.ip_forward=1`;
   5. mounts p8 at `/boot/Image` (§4). If it isn't exFAT, it reformats it
      and clears `/boot/Image` on the root first;
   6. makes p7 swap if it isn't swap, then `swapon /dev/mmcblk0p7`;
   7. if p5 isn't mounted, **reformats p5** and restores it from
      `/etc/zwo/pi.tgz` (the self-heal; design §3);
   8. `/etc/init.d/dhcpcd restart &`;
   9. `mkdir -p /tmp/zwo/log`, `chmod -R 777 /tmp/zwo`;
   10. runs `/etc/zwo/test_asiair_file.sh` as `pi`, logging to
       `/tmp/zwo/log/test_asiair_file.txt`;
   11. runs **`/home/pi/ASIAIR/asiair.sh` as `pi`** (`sudo -u pi`). That is
       the daemon start path;
   12. runs `/etc/usb_gadgets.sh &` (§5).
3. `asiair.sh` reads `/home/pi/ASIAIR/config` (shell variables: paths, the
   AP interface `ap_if_name=uap0`, `wpa_cmd`, `shell_conf=/home/pi/.ZWO/sh_conf.txt`).
   Then, using `sudo` throughout:
   - creates `/tmp/zwo` (777), `/tmp/www` (777), `/tmp/zwo/log/` and
     `/tmp/zwo/update/`;
   - makes `/var/www` a symlink to `/tmp/www/`, remounting `/` read-write
     to do so if needed;
   - if `/proc/device-tree/model` matches `Rockchip`, adds the AP interface
     with `iw dev wlan0 interface add uap0 type __ap` (unless `uap0`
     exists), then `ifconfig uap0 10.0.0.1`;
   - sets the Wi-Fi country with Broadcom's `wl country <ccode>` if it
     differs from `ccode=` in `sh_conf.txt`;
   - `systemctl restart hostapd.service`, then `systemctl restart
     dnsmasq.service`;
   - if `sh_conf.txt` has `wpa_svr=1` (it does on this unit): starts
     `wpa_supplicant -iwlan0 -B -c/home/pi/wpa_supplicant.conf -t
     -f/tmp/zwo/log/wpa_supplicant.log`, unless a `wpa_supplicant` with a
     `.conf` argument is already running. Then it runs
     `/home/pi/ASIAIR/bin/network.sh auto &` as root;
   - runs `/home/pi/bridgeAP &` as root. That is a 4-line script: IP
     forwarding, a MASQUERADE rule for `10.0.0.0/24 ! -d 10.0.0.0/24`, and
     two FORWARD rules between `wlan0` and `uap0`;
   - loads the USB mass-storage function: `insmod` `libcomposite.ko` and
     `usb_f_mass_storage.ko` from `/lib/modules/$(uname -r)/kernel/drivers/usb/gadget/`;
   - starts **`zwoair_updater`** and **`zwoair_daemon.sh`** (in the
     background, with `arg_gohome_horiz=-H` exported);
   - Samba: copies `/home/pi/samba` to `/tmp/samba/lib-samba`, links
     `/var/log/samba` to `/tmp/samba/log-samba`, then `systemctl start
     nmbd.service` and `systemctl start smbd.service`;
   - finds p8 with `lsblk -nr -o NAME,MOUNTPOINT /dev/mmcblk0`. If it isn't
     mounted at `/boot/Image`, it runs `fsck.exfat -a` and mounts it;
   - `sysctl -w net.ipv4.tcp_max_syn_backlog=8192`;
   - `amixer -c 0 cset numid=1 2`, then starts and kills `aplay`;
   - **`/etc/init.d/S60NPU_init restart`**, which loads the NPU driver
     (§3) and starts `start_rknn.sh` (`/usr/bin/rknn_server`).
4. **`zwoair_daemon.sh`** (runs as `pi`) is a watchdog loop:
   - starts `zwoair_guider -H`, and `zwoair_imager` (plus an `-a`
     instance), restarting each if it dies;
   - checks with `pgrep sshd` that SSH is running. If not, it restores
     `/usr/sbin/sshd` from `/usr/sbin/sshd.old` and runs `systemctl start
     sshd`, remounting `/` read-write;
   - if `ldd zwoair_imager` reports `not found`, it remounts `/`
     read-write to repair (the remount-to-repair logic in design §3);
   - checks `/etc/init.d/dnsmasq`, `/sbin/hostapd` and `/sbin/wpa_supplicant`;
   - may start `/etc/zwo/Alpaca/Alpaca.sh`.
5. `air_ble` and `zwoair_file_server` also run. The file server runs as
   root through `sudo`.

**Process tree at rest:**

| process | user |
|---|---|
| `zwoair_updater` | `pi` |
| `zwoair_daemon.sh` | `pi` |
| ↳ `zwoair_imager` | `pi` |
| ↳ `zwoair_guider -H` | `pi` |
| `air_ble` | `pi` |
| `zwoair_file_server` | root |
| `hostapd`, `wpa_supplicant`, `dhcpcd` | root |
| `dnsmasq` | `dnsmasq` |

## 2. What the other ZWO scripts touch

Each was searched for host-facing commands, without reading it whole.

| script | host-facing calls |
|---|---|
| `bin/network.sh` | `wpa_cli` (`-i wlan0` `status`, `scan`, `scan_result`, `scan_interval`, `list_networks`, `select_network`, `remove_network`, `reconfigure`, `save`); `wl country`; `systemctl stop|start hostapd.service` |
| `bin/common.sh` | `/home/pi/wlan0.conf`, `/home/pi/wpa_supplicant.conf`, `/etc/init.d/hostapd` |
| `bin/set_timezone.sh` | `timedatectl set-timezone`, writes `/etc/timezone` (remounts `/` read-write) |
| `bin/auto_shutdown.sh` | `shutdown -h now`, `reboot` |
| `bin/bluetooth.sh` | `bin/bsa_server`, `bin/air_ble` |
| `bin/run_update_pack.sh` | `/home/pi/.ZWO/`, the update unpack (design §7) |
| `/etc/usb_gadgets.sh` | only if `/home/pi/en_eth` or `/boot/Image/en_eth` exists (not on this unit): swaps mass storage for `g_ether` (`usb0` at 169.254.100.100), remounting p8 |

**`g_mass_storage`** is loaded with `file=/dev/mmcblk0p8`. No ZWO shell
script loads it, so it's INFERRED that `zwoair_imager` does (the design §3
notes that the imager refers to it).

**`/etc/zwo/`** also holds `fw_printenv`/`fw_setenv`, U-Boot environment
tools that write raw storage. That's one more reason the stock world gets no
block devices.

## 3. Kernel modules and firmware

| module | path on stock p6 | loaded by |
|---|---|---|
| `bcmdhd` | `/lib/modules/4.19.111/kernel/drivers/net/wireless/rockchip_wlan/rkwifi/bcmdhd_wifi6/bcmdhd.ko` | udev autoload, about 3 s into boot |
| `galcore` | `/lib/modules/4.19.111/kernel/drivers/misc/galcore_puma.ko` | `S60NPU_init`: `insmod … contiguousSize=0x400000 DDRBitWidth=<computed from MemTotal>`, then the NPU devfreq set to `max_freq` |
| `imx462`, `video_rkcif` | `…/media/i2c/`, `…/media/platform/rockchip/cif/` | udev autoload |
| `exfat`, `pwm_gpio`, `eaf`, `pwrled_gpio`, `video_rkisp`, `video_rkispp` | as in §1 | `rc.local` |
| `ak09915`, `inv_mpu6050*` | | udev autoload |
| `libcomposite`, `usb_f_mass_storage`, `g_mass_storage` | | `asiair.sh`, then the imager (INFERRED) |

Also loaded at rest: `videobuf2_*`, `v4l2_fwnode`, `phy_rockchip_mipi_rx`,
`industrialio_triggered_buffer`.

- **Wi-Fi firmware:** `bcmdhd` reports the final paths
  `/vendor/etc/firmware/fw_bcm43456c5_ag.bin`, `nvram.txt`,
  `clm_bcm43456c5_ag.blob` and `config.txt` (ignored). `/vendor/etc/firmware`
  is a symlink to `/lib/firmware`. Its module parameters for the paths are
  empty, so the paths are built into the module (INFERRED).
- **BT firmware:** `/lib/firmware/BCM4345C5.hcd`.
- **Modprobe config:** IPv6 is disabled
  (`options ipv6 disable_ipv6=1`, `blacklist ipv6`).
  `/etc/modules-load.d/modules.conf` loads `i2c-dev`.

## 4. Mounts, network and services

- **p8:** `/boot/Image`, exFAT, options
  `nofail,uid=1000,gid=1000,iocharset=utf8,rw`. The kernel reports
  `rw,relatime,uid=1000,gid=1000,fmask=0022,dmask=0022,iocharset=utf8,errors=remount-ro`.
- **p5:** `/home/pi`, `PARTLABEL=pi`, ext4, `defaults,nofail,noatime,rw`.
- **The root (p6)** is mounted read-only. `/var/log`, `/var/tmp`,
  `/var/lib/systemd` and `/tmp` are tmpfs (`nodev,nosuid`).
- **Wi-Fi:**
  - **Station:** `wlan0`. `wpa_supplicant` runs with
    `/home/pi/wpa_supplicant.conf`, started by `asiair.sh` (not by its
    systemd unit, whose `ExecStart` is the D-Bus mode,
    `-u -s -O /run/wpa_supplicant`).
  - **AP:** `uap0`, `10.0.0.1/24`. `hostapd.service` with
    `DAEMON_CONF=/home/pi/wlan0.conf` and
    `DAEMON_OPTS=-t -f /tmp/zwo/log/hostapd.log` (in `/etc/default/hostapd`).
  - **`dnsmasq`:** `/etc/dnsmasq.conf` holds a lease file in `/var/tmp`, a
    log in `/tmp/zwo/dnsmasq.txt`, and a Raspberry Pi tag.
    `/etc/dnsmasq.d/asiair_dns.conf` sets `interface=lo,uap0`,
    `no-dhcp-interface=lo,wlan0`, `server=8.8.8.8`, `dhcp-authoritative`,
    `no-ping`, and `dhcp-range=10.0.0.10,10.0.0.100,12h`.
  - **`dhcpcd`:** runs on `wlan0`. `uap0` is `static 10.0.0.1/24`,
    `noipv6 noarp nodhcp`.
- **Time:** `ntp`, with Debian's pools. The timezone is in `/etc/timezone`
  and the `/etc/localtime` symlink (here `America/New_York`).
- **Enabled units (systemd):** `avahi-daemon`, `cron`, `dhcpcd`,
  `networking`, `ntp`, `rsync`, `rsyslog`, `ssh`, `wpa_supplicant`,
  `systemd-timesyncd`, and Raspberry Pi leftovers (`sshswitch`,
  `raspberrypi-net-mods`, `rpi-display-backlight`).
- **Running services:** `alsa-state`, `avahi-daemon`, `cron`, `dbus`,
  `dhcpcd`, `dnsmasq`, `hostapd`, `nmbd`, `smbd`, `ntp`, `rc-local`,
  `rsyslog`, `serial-getty@ttyFIQ0`, `ssh`.

## 5. udev rules ZWO's devices rely on

From `/etc/udev/rules.d/asi.rules`, `eaf.rules` and `efw.rules`:

| rule | effect |
|---|---|
| ZWO USB devices (vendor `03c3`) | group `plugdev`, mode `0666`; on add, `usbcore` `usbfs_memory_mb=200` |
| EAF (`03c3:1f10`), EFW (`03c3:1f01`) | group `plugdev`, mode `0666` |
| misc devices `pwm-gpio-misc`, `eaf-misc`, `pwrled-misc` | mode `0666` |
| subsystems `mpp_class` and `graphics_class` | mode `0666` |

`99-com.rules` is Raspberry Pi's group rules: `input`, `i2c`, `spi`, `gpio`
and `video` groups.

## 6. Identity

- **Hostname:** `SeeStar`. It's reached as `seestar.local` through `avahi`.
- **User `pi`:** uid 1000, gid 1000. Groups: `adm` 4, `dialout` 20,
  `cdrom` 24, `sudo` 27, `audio` 29, `video` 44, `plugdev` 46, `games` 60,
  `users` 100, `input` 105, `netdev` 109, `spi` 999, `i2c` 998, `gpio` 997.
- **sudo:** `pi ALL=(ALL) NOPASSWD: ALL`, in `/etc/sudoers.d/`.
- **SSH host keys:** `/etc/ssh/ssh_host_{dsa,ecdsa,ed25519,rsa}_key{,.pub}`,
  mode 600 or 644, owned by root.

## 7. Storage and OTP nodes the stock world must not see

- **Block devices:** `/dev/mmcblk0`, `mmcblk0p1`–`p8`, `mmcblk0boot0`,
  `mmcblk0boot1`, `mmcblk0rpmb` (char 241:0), and any `loop*` or
  `loop-control`.
- **OTP:** no `/dev` node. It's exposed as
  `/sys/bus/nvmem/devices/rockchip-otp0/nvmem`, mode `0644`, owned by root.
  Root in a chroot that shares `/sys` can open it for writing. Whether the
  driver accepts writes is unresolved, so treat it as writable. **The stock
  world needs that file masked** (for example, `/dev/null` bind-mounted
  over it in the chroot's view of `/sys`).

## Stand-ins the Freestar host must provide

Everything below is provided by the host, never by patching ZWO's files.

1. **Mounts, as stock:** p5 at `/home/pi`, and p8 at `/boot/Image` with
   §4's options. With no swap on p7 (it isn't P2's), `asiair.sh` still
   works.
2. **Before the stock world starts:** `/tmp/zwo/log` (777).
3. **Modules:**
   - **early:** `bcmdhd` from stock p6, with its firmware reachable at
     `/vendor/etc/firmware/` (a symlink to stock p6's `/lib/firmware`);
     `exfat`;
   - **late (camera):** `pwm_gpio`, `eaf`, `pwrled_gpio`, `video_rkisp`,
     `video_rkispp`, then `sleep 3`, the two `clr_unready_dev` writes and
     the `compact_test` write;
   - **Block udev autoload of `imx462`, `video_rkcif` and `ak09915` on the
     host**, so they load only in the late unit, which loads them in stock's
     order (INFERRED: they autoload on stock before `rc.local`).
   - `galcore` and `rknn_server` are started by ZWO's own
     `S60NPU_init restart` inside the stock world, which `insmod`s into the
     shared kernel. Nothing to do on the host.
4. **Network:** host packages and units named as ZWO's scripts call them:
   - `hostapd.service`, reading `/etc/default/hostapd` with §4's
     `DAEMON_CONF` and `DAEMON_OPTS`;
   - `dnsmasq.service`, with §4's config;
   - `wpa_supplicant` and `wpa_cli` (the stock world's own binaries are
     used, but the control socket in `/run` is shared);
   - `dhcpcd` on `wlan0`, with `uap0` static;
   - `iptables` (legacy back end, to match Debian 10's `iptables`);
   - `iw`.

   Station mode must come up **from the host alone**, without the stock
   world, so the unit stays reachable if the stock world fails.
5. **Services:** `ssh` (with stock's host keys and hostname), `avahi`
   (hostname `SeeStar`), `nmbd` and `smbd` (Samba), `ntp` or an equivalent,
   `cron`, and `rsyslog` (or `journald` alone).
6. **The NAT and forwarding of §1** (the stock world's `bridgeAP` does it
   too, through the shared network namespace).
7. **udev rules** with §5's effects. Write our own equivalents; don't copy
   ZWO's files.
8. **Identity:** user `pi` (§6), with the same groups and gids where Debian
   13 has them; passwordless `sudo` for `pi`; hostname `SeeStar`; stock's SSH
   host keys.
9. **Timezone:** copied from stock p6 (`/etc/timezone`, `/etc/localtime`).
10. **The stock world:**
    - shares the PID namespace, so `pgrep sshd` finds the host's `sshd`;
    - shares `/run`, so its `systemctl` reaches the host's systemd for
      `hostapd`, `dnsmasq`, `nmbd`, `smbd` and `sshd`;
    - has a filtered `/dev` and a masked OTP file (§7);
    - its `/var/www` is the stock layer's symlink to `/tmp/www`.
11. **USB export of p8 (open question for Task 7).** Inside the chroot,
    `g_mass_storage file=/dev/mmcblk0p8` can't open the device, because the
    path resolves in the chroot (INFERRED). Either the host loads
    `g_mass_storage` itself, as stock ends up, or P2 accepts no USB export
    and records it.
