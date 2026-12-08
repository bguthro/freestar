# Where the stock guider gets its frames (static analysis, 2026-12-08)

Plan: `docs/superpowers/plans/2026-12-08-guider-daemon-evidence-and-spec.md`, Task 2. Nothing here was run on a
device. Binaries: firmware v3.5.0 armhf `zwoair_guider` (sha256 begins `2e8eb0a4b231ea36`) and `zwoair_imager`
(`00134ab9fc29296b`, identical to the unit's); the v3.5.0 64-bit `zwoair_guider` (`647cb50582789479`) was checked for
the same classes only. Function names and addresses are from the per-function decompile under
`~/Development/firmware/unpacked/v3.5.0/iscope_decompiled/`.

## Question

How does a guide frame reach `GuideCamera::Capture` in the stock guider, so that `loop`, `find_star`, `guide` and
`dither` have something to work on? The design assumed the imager hands frames over (it saw `memfd_create` and no
camera library). That assumption is wrong; this document replaces it.

## Mechanism

**READ: the guider has no input path for real frames.**

- `GuideCamera::Factory` (0x97bd8) has two outcomes. If the choice string contains a 4-character marker (data at
  0x18a718, probably "None") it returns no camera. If it contains `Simulator` it constructs `CameraSimulator`
  (`operator new(0x100)`, `CameraSimulatorC1`). Any other choice throws `camera.cpp:417 CameraFactory: Unknown
  camera choice`. There is no ZWO or ASI camera class and no camera library is linked (`libzhistogram`, `libcfitsio`,
  `libnova`, OpenCV core/imgproc/imgcodecs/highgui, `libcrypto` only).
- `CameraSimulator::Capture` (0x96360) does not read a device. It fills the `usImage` with `rand() % 3000` noise
  scaled by `SimCamParams::noise_multiplier` and calls `SimCamState::FillImage` (0x94cd4) to draw simulated stars.
  `SimCamState` has only `FillImage` and `Initialize` (0x968cc); no setter takes outside data.
- `ScopeOnCamera` (0x6489c) is PHD2's "mount through the camera's ST4 port" class; `CameraSimulator::ST4PulseGuideScope`
  (0x93874) is PHD2's simulated pulse. `MyDev` and `WorkerThread` are PHD2's.
- `memfd_create` (0x15b0cc) is a libc wrapper; its only caller is Crashpad (`LoggingOpenMemoryFileForReadAndWriteERKN4base8FilePathE`).
  It is not a frame path. `fits_create_file` is called only to **write** (dark libraries, `IMG_DATA::Save`,
  `write_wcs_key`); no FITS is read. `/tmp/zwo/Image` appears only in a logging initialiser.
- The guider's outgoing TCP connections are `createTcpConnection` (0x122fb8) callers: `createLocalConnection`
  (0x1232a0) and `SendLocalCmdFilter` (0x127f3c), both to `localhost` (the spec: local requests such as `play_sound`
  to 4701), and `CFdHandler::connect_tcp` (0x2d958), which starts an AM5 scan. OBSERVED 2026-12-08 on the unit
  (stock boot): the guider's log has `connect localhost:4701` three times at start with `Connection refused`
  (the imager was not up yet), and its only live connection is the imager's to 4400.

**INFERRED:** the S50's guider runs PHD2's guide engine against a *simulated* camera. Whether the stock firmware
selects `Simulator` at run time (rather than "None") is not shown here.

## Direction and trigger

READ: frames are produced inside the guider, on its own timer, by `Capture`. Nothing is pushed in by the imager.
The 4500 image server is the opposite direction: `StreamingThread` (the only caller of `Guider::GetStarImage`,
0xc414c) pushes the guide image and star crop to subscribers after `begin_streaming`, about every 500 ms (spec R1a).
The imager reaches the guider only on 4400 (`InitGuiderClient`, `SendGuiderRequest`, `GuiderSetCam`,
`StartLoopGuide`, `GuideFindStar`, `WaitGuideSettle`, `StopGuide` are the imager's wrappers).

## Frame format

READ for the simulator: a PHD2 `usImage` of unsigned 16-bit pixels, size from `SimCamParams` (`width`, `height`
statics; values not read here), optional dark subtraction through `GuideCamera::SubtractDark`. The 4500 header and
payload are in `spec/guider/index.md` R1a.

## Rate and size

Capture is paced by the exposure duration (`MilliSleep` for the remainder of the exposure, `CameraSimulator::Capture`);
the 4500 push is about 500 ms (spec). Frame size and the exposure default are not read here.

## What a host replay needs

If the INFERRED reading holds, **no recorded frames and no image processing are needed to be wire-compatible**:
`freestar-guider` needs a guide-engine model (star position, calibration, guide-pulse response, settle) that
produces the same events and replies the stock guider's simulator produces, driven by the mount commands it sends.
A host test then needs only a fake mount and a fake imager client. If instead Task 7 shows the stock guider using a
real camera path this analysis missed, plan 3 must be redesigned around that path first.

## Evidence

- Factory 0x97bd8; `CameraSimulator::Capture` 0x96360; `SimCamState::FillImage` 0x94cd4, `Initialize` 0x968cc;
  `ScopeOnCamera` ctor 0x6489c; `CameraSimulator::ST4PulseGuideScope` 0x93874; `StreamingThread`, `Guider::GetStarImage`
  0xc414c; `createTcpConnection` 0x122fb8 and its three callers. 32-bit binary; the 64-bit build has the same
  `GuideCamera::Factory`, `ScopeOnCamera` and `CameraSimulator` symbols.
- OBSERVED 2026-12-08, stock boot, read-only: guider log lines of `createTcpConnection` and `[Connect]` (counts and
  hosts only), `ss -tlnp` listeners (4030, 4040, 4400, 4500 on the guider; 4700, 4701, 4800, 4801 on the imager) and
  `ss -tnp` for the guider.

## Still unknown

- Which camera choice the stock firmware passes to `Factory` at run time (`Simulator` or none), and from what
  (`set_camera_idx`, `GearDialog::OnChoiceCamera` 0xb6660, a config value). The guider's debug log line
  `CameraFactory(%s)` would show it: look for it in Task 7.
- How the stock `guide` and `dither` move the real mount: PHD2's guide-pulse path goes to the simulator, so the
  physical motion may come from the imager's `scope_fine_move` (it hard-codes that request) or from the guider's own
  mount class. Needs the capture of the serial line during a dither (the owner's chosen action) or a close read of
  `Mount::Move` and the dither code.
- What the `GuideStep` numbers look like in a real dither (whether they come from the simulator's model).
- Whether anything in the imager passes star positions to the guider (`speed_move_ratio`'s `pix_scale` suggests the
  guider needs a pixel scale).
