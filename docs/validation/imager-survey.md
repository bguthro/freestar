# Survey: ZWO code still on the unit

Date 2026-12-09, Freestar boot (booted 10:31 EST), release `0.3.1-125-g8aeea46`, stock firmware v3.5.0 userland. Read-only.

## Question

How much ZWO-origin code still runs or loads on the S50 under a Freestar boot, how big is each piece, and which Freestar
replacement (if any) covers it? This is the denominator for "how much is left until all ZWO code is replaced".

## Method

OBSERVED over `ssh pi@192.168.11.124`: `ps`, `ss -ltnp`, `lsmod`, `ls -l` of `/home/pi/ASIAIR/{bin,lib}`, `ldd` of the imager. Sizes are
file bytes (binaries) or resident KiB (processes). READ: the firmware tree `~/Development/firmware/unpacked/v3.5.0` for the same
files. `modinfo` returned no licence or file name for any module on this unit, so module provenance below is INFERRED from names
and `docs/validation/open-drivers.md`, not from the modules themselves. `ldd` run from a plain shell reports most imager libraries
"not found" because the supervisor sets the library path; the names are the imager's own dependency list.

## Running processes

OBSERVED. ZWO origin: `zwoair_imager` (91.6 MB resident), `air_ble` (4.1 MB), `bsa_server` (3.8 MB, Bluetooth stack on `/dev/ttyS0`),
`crashpad_handler` (1.2 MB), `zwoair_daemon.sh` (the bash supervisor), and `zwoair_guider -H`, which is only Freestar's stub script.
Freestar: `freestar-guider`, `-fileserver`, `-image-filer`, `-discovery`, `-updater`. Everything else is the distribution (systemd, smbd,
nmbd, hostapd, wpa_supplicant, dnsmasq, avahi, dbus, sshd).

## Listening ports

OBSERVED. `zwoair_imager`: 4700, 4701, 4800. Freestar: 4400, 4040, 4030 (guider), 4801 (image filer), 80 (file server), 4350 and 4361
(updater). Distribution: 22, 53, 139, 445. Nothing else listens.

## Scripts and helpers

OBSERVED in `ASIAIR/bin`: shell scripts (`zwoair_daemon.sh` 3.6 kB, `network.sh` 16 kB, `crash_upload.sh`, `auto_shutdown.sh`, `common.sh`,
`bluetooth.sh`, `read_power_*.sh`, `set_timezone.sh`, others, all under 20 kB), Python helpers (`comets.py`, `planet.py`,
`searchSSIDIndex.py`), and small binaries: `exiv2` (3.6 MB, third-party EXIF tool), `AM_Test` (0.4 MB), `beeper` (13 kB),
`flash_power_led` (9 kB). The updater and file-server binaries (`zwoair_updater` 1.1 MB, `zwoair_file_server` 0.6 MB) are present but not
run: Freestar's replacements are.

## Kernel modules

OBSERVED (`lsmod`). Names matching Freestar's open drivers (`docs/validation/open-drivers.md`): `zwo_beeper`, `ak09915`, `imx462`,
`video_rkcif`, `pwm_gpio`, `pwrled_gpio`, `eaf`. INFERRED that these are the open builds under a Freestar boot; not verified per module
(`modinfo` was empty). Stock, binary-only or vendor, no open replacement: `video_rkisp`, `video_rkispp`, `galcore` (Vivante GPU/NPU),
`bcmdhd` (Wi-Fi). Mainline or distribution: the `videobuf2_*` and `v4l2_fwnode` pieces, `phy_rockchip_mipi_rx`, `inv_mpu6050*`,
`industrialio_triggered_buffer`, `libcomposite`, `g_mass_storage`, `usb_f_mass_storage`, `exfat`.

## Libraries

READ (`ldd`, `ASIAIR/lib`). The imager links these third-party open-source libraries: OpenCV 3.2 (core, imgproc, imgcodecs, highgui,
features2d, calib3d, video), cfitsio, WCSLIB (`libwcs`), libnova, GSL, ffmpeg (avcodec, avformat, avutil, swscale), libyuv, libjpeg,
libxml2, libcurl, OpenSSL 1.1, SQLite, libgomp. Vendor libraries for the Rockchip SoC: `librockchip_mpp`, `librkaiq` (ISP 3A),
`libeasymedia`, `libmedia-ctl`, `librknn_api` (NPU). Bundled in `ASIAIR/lib`: `libonnxruntime` 1.14.1 (16.5 MB, ONNX Runtime, open source).
ZWO's own libraries: `libstar_detection` (2.1 MB), `libstar_match` (1.3 MB), `libzhistogram` (0.3 MB), `libsensor_tilt` (43 kB).

## Replaced so far

Five userland daemons: updater, discovery, file server, image filer (4801) and guider (4400, mount serial line, 4030/4040 bridge), all
run on the unit. Open kernel drivers exist for the seven modules named above; the camera pair (`imx462`, `video_rkcif`) was only tested
at boot, and runtime unload hangs the unit (memory `project-camera-stack-unload-hangs`).

## Still ZWO

| item | kind | size | needed by | notes |
|---|---|---|---|---|
| `zwoair_imager` | stock userland | 12.7 MB binary | everything the app does: live view, stacking, solving, alignment, focus, scheduler, 4700/4701/4800 | the large remaining piece; links the libraries above |
| `libstar_detection`, `libstar_match`, `libzhistogram`, `libsensor_tilt` | stock userland libs | 3.8 MB | imager (star finding and matching, histogram, tilt) | ZWO's own; behaviour only, no source |
| `bsa_server` | stock userland | 15.3 MB | Bluetooth stack for `air_ble` | Broadcom BSA; separate from the imager |
| `air_ble` | stock userland | 3.4 MB | app discovery and setup over BLE | |
| `video_rkisp`, `video_rkispp`, `librkaiq`, `librockchip_mpp`, `librknn_api` | Rockchip vendor kernel and userland | modules 0.36 MB; libs not sized | camera ISP path, encoding, NPU | needs a clean-room look; SoC vendor code, not ZWO's |
| `galcore` | vendor kernel module | 0.34 MB | GPU/NPU | Vivante vendor driver |
| `bcmdhd` | vendor kernel module | 1.3 MB | Wi-Fi | Broadcom vendor driver |
| `crashpad_handler`, `zwoair_daemon.sh`, helper scripts | stock userland | 0.74 MB + scripts | supervision, crash upload, networking, power | mostly replaceable by systemd units |
| `exiv2`, `AM_Test`, `beeper`, `flash_power_led` | helpers | 4.0 MB | EXIF, test tool, beeper, LED | `exiv2` is open source |

## Evidence

OBSERVED 2026-12-09, boot 10:31, over ssh as `pi`, read-only. READ: firmware v3.5.0 tree (imager sha256 begins `00134ab9fc29296b`).
Imager anatomy, request surface and camera path are separate documents (plan `2026-12-09-imager-evidence-and-survey.md`, Tasks 2 to 4).

## Still unknown

Which of the seven open-named modules are really the Freestar builds on this boot (needs `/sys/module/*/srcversion` or hashes against
`open-drivers.md`). Sizes of the Rockchip libraries. The exact boundary between imager code and ZWO libraries (Task 2). What the
Bluetooth pair does beyond app discovery. The unit's `ZWO` licence and settings files were not read (private data).
