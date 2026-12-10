# Anatomy of the stock imager

Static analysis of `zwoair_imager`, firmware v3.5.0 armhf, sha256 beginning `00134ab9fc29296b` (matches the unit's, see
`imager-survey.md`). Method: `file`, `ldd`, `strings`, and the Ghidra decompilation at
`~/dev/firmware/unpacked/v3.5.0/iscope_decompiled/zwoair_imager` (one file per function, named `<address>_<symbol>`; symbols are not
stripped). This pass reads **function and class names and counts only**, no function bodies, so each claim is READ at the symbol level;
behaviour inside a function is not described here and none of ZWO's code is copied.

## Question

What is the imager built from, what open-source parts does it contain, and what are its subsystems? Answers the sizing question for the
imager replacement and tells the reuse research (`docs/research/imager-reuse.md`) where to look.

## Build and linkage

READ: 32-bit ARM ELF executable, C++ built with GCC 8.3, **23,160 functions**. Mixed linkage: the `ldd` list in `imager-survey.md` is
dynamic (OpenCV 3.2, cfitsio, WCSLIB, libnova, GSL, ffmpeg, libyuv, libcurl, OpenSSL 1.1, ONNX Runtime, Rockchip MPP/RKAIQ/RKNN, and
four ZWO libraries), and a large amount of other code is built in (next section). OpenMP is used (`GOMP`, `omp_get_thread_num`), and threads
come from `std::thread` and `pthread_create`.

## Embedded components

READ (function-name prefixes and classes, with counts):
- **TUTK / Kalay P2P stack with its own OpenSSL 3.x**: 6,863 functions prefixed `tutk_third_` plus several thousand OpenSSL-named
  functions (`aes`, `rsa`, `dh`, `dsa`, `ec`, `kdf`, `aria`). This is the cloud/remote-access path (spec `transport/kalay-iotc-session.md`)
  and is roughly a third of the binary.
- OpenCV (`cv` 370 functions, `cvflann` 99), Eigen (157), nlohmann JSON (154), cpp-httplib (98), SQLite (91 `SQLite` class plus 80
  `sqlite3_` functions), TinyXML (about 90), crashpad (261, the crash-report client), `avilib` (35, AVI writing), an RTSP server (115 `rtsp_`
  functions), and Rockchip RGA (`RockchipRga` 20).
- ZWO's histogram and tilt helpers appear as classes (`ZHistogram` 42); star detection and matching libraries are separate shared objects.
- **No plate-solving code is in the imager.** The symbols hold only a `last_solve_res` variable and a `get_goto_solve_result` handler,
  and the supervisor script kills a leftover `solve-field`; so the solver is an external astrometry.net process (INFERRED, consistent
  with the earlier reading).

## Subsystems

READ (ZWO classes, with function counts):
- **Stacking**: `ASIStackPrivate` 81, `ASIStarryStack` 38, `ASICometStacking` 83, `ASIMosaicStack` 47, `ASIStarTrails` 22,
  `ASIBatchPreprocess` 33, `CLiveStackBase` 39, `ecc_stabilizer` 73 (image registration by enhanced correlation), `RemoveStars` 37,
  `TrailDetector` 20, `DetectMeteor` 19.
- **Camera and hardware**: `img_cam_mipi` 42 (open, close, start and stop exposure, hotplug), `IMG_DATA` 26, `img_focuser_gpio` 22,
  `GPIOController` 22, `CStorageHotPlug` 33 and `storage_space` 22, `FindSun` 39 (sun avoidance), `RockchipRga` 20.
- **Focus**: `AutoFoucsFuctional` (sic) 54 and `_focus_` 26.
- **Polar alignment**: about 63 functions with `PolarMirror`, `check_pa_alt` and `g_pa_type`.
- **Mount and goto**: `Coordinates` 22, `Angle` 20, about 33 goto, auto-goto and meridian functions; a guider client (`pGuiderReqWaiter`,
  `config_guider`, `handleGuideStarLost`).
- **Control server**: `socket_json_server` 53, with `socket_json_imager_server_event`, `_file` and `_binary` variants (the event, file
  and image sockets), and **282 distinct static request-handler functions** (names ending in a `JSeq<'{','}'>` argument), against 285
  control methods in the spec catalog. That is close enough to say the imager implements essentially the whole control table itself.
- **Streaming**: RTSP (115 `rtsp_`, `PrintRtspStatus`, `WaitRtspEstablish`), AVI (`avilib`).
- **Settings and misc**: `SettingConfig` 39, `RemoteManager` 31 and `AirRemote` 21 (remote access and the "air remote" flow),
  `FactorytestControl` 25, `ns_net` 25, `LoadPlanThr` (plan loading), 102 plan and schedule related names; an ONNX/RKNN group (about 77
  functions, `rknn_init`, `rknn_run`) for neural-network inference, purpose not named by the symbols.

## Threads and queues

READ at the symbol level (the functions that call `CMyThread`'s start functions, plus the thread entry points by name; roles are INFERRED from
the names, no body was read for this section). Long-running work runs as named **function states**: `CMyThread` (`Start`, `StartNamed`,
`StartBlock`, `StartNamedArgs`, `Stop`, `Wait`, `IsRun`, `IsExpired`) wraps `std::thread`/`pthread_create`, and `S_FUNC_TREE` (about 42
functions: `Find`, `FindBy`, `StopByName`, `Ignore`) is the registry of running function states, which is the mechanism behind the spec's
function states (`control/function-states.md`) and the exclusive "occupy" checks in `CheckRelayReq2Slave`. About 80 `Start...` functions
spawn such threads, in these roles:

| role | threads (function names) |
|---|---|
| network servers | `socket_json_server::startServer`, `common_netThd` (one loop per server), `initNetThr` for the binary (4800), event (4700), event2 (4701), file (4801) and UDP (4720) servers, `handle_cli_input_event`, `CReqWaiter::StartSocketHandler` (waits on guider replies), `CNetLink::StartListen` (network link changes), `networkThread_UDP`, `connectionHandlerThread` |
| capture and saving | `StartExposure`, `StartCaptureRaw`, `ExecuteCaptureRaw`, `AutoSaveExpProcess`, `StartSaveThr`, `begin_streaming`, `FocusStreamingThread`, `StartExportImage`, `thread_push_fake_stream` |
| recording and streaming | `StartWriteAvi`, `WriteAviImgData`, `EnableWriteAviThr`, `StartReadAvi`, `StartRtmp`, `RunRtmpCap`, `RtmpFunc`, `StartSaveRtspImg` |
| stacking | `StartBlolkStack` (sic), `StackFunc`, `StartBatchStack`, `StartPlanetStack`, `ASIStackPrivate` post-processing thread, `ASIStarryStack` write thread, `startDeNoise`, sky replay (`BeginSkyReplaySession`) |
| viewing and plans | `ViewFunc`, `StartViewStarStage`, `StartViewPlan`, `ViewPlanFunc`, `AutoSavePlan`, `StartDemonstrate`, `LoadPlanThr` |
| solving | `StartSolve`, `StartSolveImg`, `StartBlockSolve`, `StartBlockSolveImg`, `StartAnnotate`, `StartAnnotateStackedImg`, `DoRefreshSolveStatus`, `StartCheckPhotoMetry`, `StartFindStar` |
| mount, goto, guiding | `StartAutoGoto`, `StartBlockAutoGoto`, `StartLoopGuide`, `handleGuideStarLost`, `StartObjTrack`, `StartSmartFollow`, `startScopeMoveRound`, `StartCenterPixel`, `ScanSunFunc` / `StartScanSun` |
| polar alignment | `StartPAFunc`, `ThreePointPaFunc` |
| sensors and compass | `startCompassCalibrationInternal`, `stopCompassCalibration`, `ICM42670::ReadThread`, `MPU6500::ReadThread`, `StartCalibGSen` |
| focus and filter wheel | `StartAutoFocus`, `StartBlockAutoFocus`, `StartBlockEafGoHome`, `eaf_move_*` (default, S30, S30P variants), `eaf_get_position`, `SetWheelPosition`, `WheelMoveThr`, `DelaySavePos`, `img_focuser_gpio::Open` |
| calibration frames | `StartDark`, `StartBlockDark`, `StartHPC`, `StartCreateCalib` |
| system and hardware | `GPIOController` (`StartRingBeep`, `SetBatteryLedStyle`, `Init`), `CheckPowKeyFunc`, `StartShutdown`, `StartCopyLog`, `StartCheckStation`, `StartSetEth0`, `StartWritemountBoot`, `CStorageHotPlug` (`ExportPartition`, `StartScanSdx`), `SetAlpacaEnable`, `StartVerifySound`, `LoadSetting`, `DevInit` |
| remote access | `RemoteManager::startP2PMonitorThread` and the TUTK threads (`IOTC` session, `RDT` send and receive, `MQTT` send and receive) |

Hand-offs between threads. READ at function level (names, call sites and the few functions that wait; bodies of the waiting functions only
skimmed). There is **no general work queue**: only 8 non-library functions block on a condition variable or semaphore, so most threads
poll (`CMyThread::IsRun` / `IsExpired` with sleeps) and share state under mutexes. The structured hand-offs are:

| hand-off | mechanism | between |
|---|---|---|
| exposure to consumers | `CSignal` (condition-variable wrapper: `WaitSignal(timeout, predicate)`, `NotifySignal`, `BroadcastSignal`), carried in `ImgSignal`, used by `CamExpose` | capture thread to saving, stacking, recording and streaming |
| request to reply | `CReqWaiter` with a map of pending requests (`S_MAP_VAL<S_REQ>`), each with a `CSignal`; `StartSocketHandler` is its reader thread | handler threads waiting for the guider's reply (the 10000 ms relay wait in the spec) |
| live-stream buffers | `S_RTSP_BUF` (own `CSignal`), written by the capture path, read by the RTSP, RTMP (`RtmpFunc`, `RunRtmpCap`) and AVI writers | capture to stream and record threads |
| sky replay | `enqueueSkyReplayFrame`: a mutex-guarded (`g_skyReplayLock`) frame list in a shared session object, frames passed as `shared_ptr<IMG_DATA>`, a frame counter and a finished flag; `FinishSkyReplaySession` and `FinishAndWaitSkyReplaySession` | stacking to replay writer |
| image sending | `ImageSendRateLimiter::acquire(bytes, cancel)`: a token bucket under a mutex and condition variable on `steady_clock`, cancelled by an `atomic<bool>`; `refreshSlaveImageSendRateLimit` adjusts it | the image senders on 4800 and, on dual-camera models, the aux relay |
| camera buffers | V4L2 `v4l2_queue_buffer` / `v4l2_dequeue_buffer` (kernel-side queue of mmap buffers) | the camera driver to the capture thread |
| follow and tracking | `smartFollowFunc` and `CMyThread::Wait` wait on a condition variable with a timeout | tracking thread to the stop request |
| remote access | `P2PMonitor::run` waits on a condition variable (TUTK side) | outside the control path |

Depths and drop policy. READ (v3.5.0: `ASICAM_CreateCache`, `list_cache_create`, `list_cache_push`, `RtspBufAdd`,
`ImageSendRateLimiter::calculateBucketCapacity`, `refreshSlaveImageSendRateLimit`, `ASICAM_StartCapture`, `ASICAM_StartCaptureYUV`,
`enqueueSkyReplayFrame`):

| queue | depth | when full |
|---|---|---|
| encoded stream cache (`ASICAM_PushCache`, from `RtspBufAdd`; read by `ASICAM_Pull_GetCache` / `Pull_ReleaseCache`) | 900 slot descriptors over one byte ring of max(12, width x height / 2^18) MiB per camera, so **12 MiB** at 1920x1080; a frame over 1/16 of the ring (768 KiB) is refused | the next slot is chosen by a running counter mod 900; if that slot is still held by a reader the frame is **dropped** ("Not find idle buffer"); the byte ring wraps to offset 0 and **overwrites** the oldest bytes without checking readers |
| camera buffers (V4L2, MMAP) | a per-camera count from the camera's configuration (a struct field, not a constant in the code); not read statically | the driver's own policy; the trace window will show the `VIDIOC_REQBUFS` count |
| outbound image sending | token bucket holding 50 ms of the configured rate, clamped to 4 KiB (rates under 80 KiB/s) up to 64 KiB (over about 1.25 MiB/s) | the sender **blocks** in `acquire` until tokens refill or the cancel flag is set; nothing is dropped. The aux process (type 2 only) re-reads its rate setting at most once a minute |
| sky replay frames | a `std::deque` of `shared_ptr<IMG_DATA>` that grows on demand; **no cap** in the enqueue path | never full; bounded only by the session ending (`FinishSkyReplaySession`) and by memory |
| new-frame signal (`CSignal` in `ImgSignal`) and guider replies (`CReqWaiter`) | depth 1: a signal, not a queue; consumers read the latest frame | a slow consumer **skips** frames rather than queueing them; the reply wait times out (10000 ms in the spec) |

For a replacement: a fixed ring for the encoded stream with drop-newest-when-busy is the stock behaviour and is fine for live view;
latest-frame signalling (not a frame queue) for consumers; a blocking token bucket for sending; and a cap on replay frames, which the stock
code lacks.

Image frames travel as `shared_ptr<IMG_DATA>` (so a frame outlives its producer while any consumer holds it) or as locked buffer objects, not
through a message bus. For a replacement: use one condition-variable "new frame" signal fanned out to consumers, a request-id map for guider
replies, a token bucket for outbound images, and reference-counted frames; no queue library is needed.
An Alpaca server (`SetAlpacaEnable`) and a sensors path (`ICM42670`, `MPU6500`) also exist.

## Files and devices it opens

READ (path strings, not yet confirmed to be opened at start-up). Devices: `/dev/media%d`, `/dev/media2`, `/dev/iio:device%d` (magnetometer
and IMU), `/dev/i2c-0`, `/dev/eaf-misc` (focuser), `/dev/pwm-gpio-misc`, `/dev/pwrled-misc`, `/dev/input/event0`, `/dev/rga`, `/dev/dri/card0`,
random sources. Files: `/boot/Image/` (album root, `AF/`, `DarkLibrary/`, `tmp_stitch/`, `solve_fail_img/`, `photometry.json`),
`/boot/zwoair_license`, `/boot/ASIAIR_Config.txt`. Contents of the licence and settings files were not read (private).

## Ports and protocols it serves

OBSERVED on the unit: 4700 (JSON control and events), 4701 (secondary JSON, same table; the stock guider sends local requests such as `play_sound` to it), 4800 (the main camera's image socket). READ in `main`: the main process starts 4800, 4801, UDP 4720, 4701 and 4700; the aux process starts 4804 and 4702 (see Process types). The RTSP code points at the live streams on 4554 and 4555 in the spec
(`media/video.md`), not listening in the observed idle state. 4801 is Freestar's image filer already. The TUTK stack is the remote
(cloud) access path and is not used on the LAN.

## Process types

READ (`main`, `MainArgHandle`, `socket_json_imager_server_event::initNetThr`, the handlers that test `g_proc_type`). The imager has a global process
type: **0** by default; **1** when the model is S30, S30P or S50P (dual-camera models); **2** when a process on a type-1 model is started with the
`-a` argument, which logs "is aux cam" and runs as `aux_imager`. The process of type 2 serves only the wide camera: its image socket on **4804**
and a JSON event server on **4702**. The main process serves 4800 (main camera images), 4801 (files), UDP 4720 (scan), 4701 and 4700, and (for a type
other than 2) holds the relay function that forwards unknown requests to the guider. On a type-1 model the main process relays requests
and user data to the aux process (`CheckRelayReq2Slave`, `RelayUsrData2Slave`, and a rate limit on slave image sending), and about 40
handlers test the type: start and stop view, recording, tracking, saving images, calibration and dark frame creation, settings and resets,
device state, camera hotplug (`img_cam_mipi`), and the guider's camera setup (`GuiderSetCam`, `InitGuiderClient`).
OBSERVED on this unit (model string `ZWO SeeStar Board V0.1`, an S50): one `zwoair_imager` process, no `-a` argument, so INFERRED type 0: no aux
process, 4702 and 4804 are not listening, and none of the dual-camera paths run. A replacement for the S50 can ignore the aux process; the
device table should leave room for the S30/S30P/S50P pair (two processes, 4804 and 4702) as a later model row, not as code.

## Evidence

READ: `file`, strings, and the decompiled function names and counts in `iscope_decompiled/zwoair_imager` (23,160 files). OBSERVED:
`imager-survey.md`. No function body was read for this document.

## Still unknown

What the ONNX/RKNN models are for. The V4L2 buffer count (a configuration field; the trace window will show it). The handler-to-method mapping is done by name (`imager-request-surface.md`, "Handler mapping"): 272 exact matches, 13 differences. Whether
`astrometry-engine` or `solve-field` ships on the unit, and its index files. The behaviour of the four ZWO libraries (specify by inputs and
outputs). The RTSP code's origin (a ZWO class with 115 functions, probably own or a small library). Which remote-access features the app
needs from the TUTK path, if any, for a LAN-only replacement.
