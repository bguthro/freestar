# Scenery view and recording Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The app's Scenery mode works with the camera hand-over on: live colour picture, zoom, photo and MP4 recording.

**Architecture:** `freestar-viewd` gains a `scenery` mode: raw frames become 4:2:0, x264 encodes them, and its own RTSP server sends them. The front routes the app's methods to it and keeps the wheel and settings with stock.

**Tech Stack:** Rust (`daemons/camera`, `daemons/front`), libx264 through a small C shim (`cc` crate), `jpeg-encoder` 0.7, `mp4` crate.

**Spec:** `docs/superpowers/specs/2026-12-16-scenery-view-design.md`

## Global Constraints

- Stream: `rtsp://<unit>:4554/stream`, H.264 High, 10 fps; 1080x1920 at `rtsp_roi_index` 0 (720x1280 only if Task 4 measures that full size cannot hold 10 fps), 536x960 at 1.
- viewd listens on 4555; the redirect sends outside 4554 there; loopback 4554 stays stock's.
- Events and state use stock's names and members as in the spec's table. A new or missing member has broken the app before: copy the shapes exactly.
- Files: `MyWorks/Scenery_photo/<YYYY-MM-DD-HHMMSS>-Scenery.jpg`, `MyWorks/Scenery_video/<stamp>-Scenery.mp4`, each with `_thn.jpg`. Never overwrite a file.
- `cargo test` and `cargo clippy --all-targets -- -D warnings` clean per crate. Host tests run on macOS, so everything that links libx264 is `cfg(target_os = "linux")`.
- No apostrophes in `os/build.sh` comments. Never log request bodies. No camera module load or unload. Never point the scope near the Sun.
- Release from a clean tree with `out/p3i/zImage`; park before install; one release at a time.

## Review Focus

- A client that stops reading the stream: capture and the other client keep their rate; it resumes at a key frame.
- Malformed or endless RTSP requests from the network: bounded line and header lengths, connection closed, nothing else affected.
- Disk fills while recording: the MP4 written so far is closed and playable, `AviRecord cancel` is sent.
- A view switch (scenery to star, or a stack start) while recording: the file is finished first.
- Very bright or black scenes: exposure stops at 30 us and 1 s without oscillating.

---

### Task 1: Measure what the design leaves open

**Files:** Modify: `docs/validation/video-encoder-on-unit.md`

**Produces:** `ZOOM_1 = Crop | Shrink`, and the app's RTP transport (TCP or UDP), used by Tasks 2 and 5.

- [ ] **Step 1:** Stock mode. The owner opens Scenery in the app and leaves it up. On the unit run `ss -tn | grep 4554; ss -un | grep -v ':53 '` and record whether media goes over UDP.
- [ ] **Step 2:** With the scope facing a textured scene (the owner places it), save one frame at each zoom with `ffmpeg -rtsp_transport tcp -i rtsp://<unit>:4554/stream -frames:v 1`, compare zoom 1 against zoom 0 scaled and cropped with `ssim`, and record which matches. Delete the frames.
- [ ] **Step 3:** Commit the two answers.

### Task 2: RTP packing and the RTSP server

**Files:** Create: `daemons/camera/src/view/{video.rs,rtp.rs,rtsp.rs}`; Modify: `view/mod.rs`; tests inside each.

**Produces:**
- `video.rs`: `pub struct AccessUnit { pub data: Vec<u8> /* Annex B */, pub key: bool, pub pts_ms: u64 }`; `pub struct VideoHub` with `publish(&self, AccessUnit)`, `subscribe(&self) -> Receiver<Arc<AccessUnit>>` (bounded, 30; a full queue drops until the next key unit), `params(&self) -> Option<(Vec<u8>, Vec<u8>)>` (SPS, PPS from the last key unit), `clear(&self)`.
- `rtp.rs`: `pub fn nals(annex_b: &[u8]) -> Vec<&[u8]>`; `pub fn packetize(unit: &AccessUnit, seq: &mut u16, ssrc: u32) -> Vec<Vec<u8>>` (RFC 6184, payload type 96, 90 kHz, at most 1400 bytes, marker on the last).
- `rtsp.rs`: `pub fn serve(listener: &TcpListener, hub: Arc<VideoHub>, stop: Arc<AtomicBool>)`: OPTIONS, DESCRIBE, SETUP (interleaved only, UDP answers 461), PLAY, TEARDOWN, GET_PARAMETER; two clients; lines at most 4096 bytes, 32 headers.

- [ ] **Step 1:** Failing tests: `splits_annex_b_on_three_and_four_byte_start_codes`; `a_small_nal_is_one_packet_with_marker`; `a_large_nal_is_fu_a_and_reassembles_to_the_same_bytes`; `sequence_numbers_run_on_across_units`; `a_slow_subscriber_resumes_at_a_key_unit`; `describe_returns_sdp_with_sprop_parameter_sets`; `describe_before_any_frame_is_503`; `play_over_tcp_sends_interleaved_rtp`; `another_path_is_404`; `an_oversized_request_closes_the_connection`; `a_third_client_is_refused`.
- [ ] **Step 2:** `cargo test view::r` — fail to compile.
- [ ] **Step 3:** Implement. Base64 for SDP is written here (a dozen lines), no new crate.
- [ ] **Step 4:** Tests pass, clippy clean. Commit.

### Task 3: The encoder

**Files:** Create: `daemons/camera/src/view/encode.rs`, `daemons/camera/x264_shim.c`, `daemons/camera/build.rs`; Modify: `daemons/camera/Cargo.toml`, `os/Dockerfile` (`dpkg --add-architecture armhf`, `libx264-dev:armhf`), `os/packages.txt` (`libx264-164`), `os/build.sh` (linker search path for rust-camera); Test: `tools/tests/test_video_wiring.py`.

**Consumes:** `AccessUnit`.

**Produces:** `pub trait Encoder: Send { fn encode(&mut self, i420: &[u8], pts_ms: u64, key: bool) -> Result<AccessUnit, EncodeError>; }`; on Linux `pub struct X264` with `new(width: u32, height: u32, fps: u32, kbps: u32) -> Result<X264, EncodeError>` (preset ultrafast, tune zerolatency, profile high where ultrafast allows, key frame every 10, SPS and PPS with each key frame).

- [ ] **Step 1:** Failing tests: `test_video_wiring.py::test_packages_and_build_image_carry_libx264`; in `encode.rs` `wrong_sized_input_is_an_error` against the trait's size check.
- [ ] **Step 2:** Implement; `build.rs` compiles the shim only when the target OS is linux.
- [ ] **Step 3:** `os/build.sh` builds; `uv run pytest` in `tools/` passes. Commit.

### Task 4: Scenery mode showing a test pattern, end to end

**Files:** Modify: `view/{control.rs,state.rs}`, `bin/viewd.rs`, `os/overlay/usr/lib/freestar/view-redirect.sh`, `daemons/front/stack-routes.json` (already routes the view starts), `daemons/front/src/{initialise.rs,events.rs,net.rs}`.

**Consumes:** `VideoHub`, `rtsp::serve`, `Encoder`.

**Produces:** `ViewService::new(hub, open, video: Arc<VideoHub>, encoder: EncoderFactory)`, where `EncoderFactory = Box<dyn Fn(u32, u32) -> Result<Box<dyn Encoder>, EncodeError> + Send + Sync>`; the front's `restart_view(view, hub, params: Value)` repeats the app's own start.

- [ ] **Step 1:** Failing tests: `scenery_start_sends_stocks_events` (`View working` with `mode` `scenery`, `exp_ms`, `manual_exp: false`, `timelapse`, then `RTSP working` with `port` 4554, `roi_index`); `scenery_state_has_rtsp_and_stage`; `switching_from_star_to_scenery_stops_the_star_view`; `an_encoder_that_cannot_start_answers_207_and_frees_the_camera`; in the front `a_scenery_start_moves_the_wheel_to_1_first`; `a_scenery_start_during_a_stack_comes_back_as_scenery`; `test_video_wiring.py::test_redirect_covers_4554`.
- [ ] **Step 2:** Implement with a moving test pattern in place of camera frames. The redirect script handles both ports.
- [ ] **Step 3:** Suites pass; build, install. `ffprobe rtsp://<unit>:4554/stream` shows h264, the size, 10 fps.
- [ ] **Step 4:** **Gate:** the owner opens Scenery and sees the pattern. If not, record what the app sent and fix before Task 5.
- [ ] **Step 5:** Time `bayer to 4:2:0` plus encode on the unit (a loop on a saved raw frame) and fix the size; record it. Commit.

### Task 5: Real colour frames

**Files:** Create: `view/colour.rs`; Modify: `view/control.rs`.

**Consumes:** `RawFrame` (1920x1080 landscape, GRBG), `ZOOM_1`.

**Produces:** `pub enum Zoom { Full, Second }`; `pub struct Picture { pub width: u32, pub height: u32, pub i420: Vec<u8>, pub mean_luma: u8 }`; `pub fn develop(frame: &RawFrame, zoom: Zoom, black: u16, white_balance: (f32, f32), out: &mut Picture)`.

- [ ] **Step 1:** Failing tests: `output_is_portrait_and_rotated_clockwise` (a marked corner lands where `rotate_cw` puts it); `flat_grey_bayer_is_grey_with_neutral_chroma`; `a_red_only_mosaic_has_v_above_128`; `black_level_maps_to_zero`; `second_zoom_is_536_by_960`.
- [ ] **Step 2:** Implement in one pass with a 1024-entry curve table; white balance constants measured from a daylight or white-wall frame on the unit.
- [ ] **Step 3:** Pass, commit. Exposure is fixed at 20 ms until Task 6.

### Task 6: Auto exposure

**Files:** Create: `view/expose.rs`; Modify: `service.rs`, `client.rs`, `view/control.rs`.

**Produces:** camera stream accepts `{"cmd":"set","exposure_us":N,"gain":N}` lines between frames (invalid ones are ignored, the stream goes on); `Stream::set(&mut self, exposure_us: u64, gain: u32) -> Result<(), CaptureError>`; `AutoExposure::update(&mut self, mean_luma: u8) -> Option<(u64, u32)>`, target 110, range 30 us to 1 s, gain only above 100 ms.

- [ ] **Step 1:** Failing tests: `a_set_line_changes_the_controls_without_restarting` (fake device records one `start`); `a_bad_set_line_is_ignored`; `converges_on_a_simulated_scene_from_dark_and_from_bright`; `does_not_oscillate_near_the_target`; `stops_at_both_limits`.
- [ ] **Step 2:** Implement: nonblocking read of the client socket between frames. `exp_ms` in the view state is the current exposure.
- [ ] **Step 3:** Pass, commit, build, install, ten minutes of stream on the unit: record fps, CPU, temperature.

### Task 6b: Autofocus (added 2026-12-16)

**Files:** Create `view/focus.rs`; modify `view/control.rs`, `bin/viewd.rs`, `front/src/{initialise.rs,net.rs}`.

- [x] `sharpness`, `Autofocus` sweep, events in stock's shape, stop; the front routes focus to viewd only while scenery is up.
- [x] On the unit (release 483).
- [ ] By the owner in the app.

### Task 7: Zoom and photo

**Files:** Create: `view/photo.rs`; Modify: `view/control.rs`, `stack-routes.json` (`save_image`: view), `front/src/net.rs`, `os/overlay/etc/systemd/system/freestar-viewd.service` (write access to the album, as stackd has).

**Produces:** view methods `set_roi {"index":0|1}` and `save_image`; `pub fn save(album: &Path, dir: &str, stamp: &str, picture: &Picture) -> Result<String /* relative name */, PhotoError>`.

- [x] **Step 1:** Failing tests: `set_roi_restarts_rtsp_with_stocks_events` (`RTSP cancel`, `View working`, `RTSP working` with the new `roi_index`); `save_image_writes_jpeg_and_thumbnail_and_names_it`; `a_second_photo_in_the_same_second_does_not_overwrite`; `save_image_without_a_view_fails`; in the front `set_setting_with_rtsp_roi_index_reaches_both_stock_and_the_view`.
- [x] **Step 2:** Implement. Pass, commit.

### Task 8: Recording

**Files:** Create: `view/record.rs`; Modify: `view/control.rs`, `Cargo.toml` (`mp4`), `stack-routes.json` (`start_record_avi`, `stop_record_avi`: view).

**Consumes:** `VideoHub::subscribe`, `photo::save` for the thumbnail.

**Produces:** `Recording::start(path: PathBuf, hub: &VideoHub) -> Result<Recording, RecordError>`; `Recording::finish(self) -> Summary { frames: u64, duration_sec: f64, saved: bool }`.

- [x] **Step 1:** Failing tests: `the_file_starts_at_a_key_unit_and_reads_back_with_the_same_frame_count` (read with the `mp4` reader); `start_sends_disk_space_then_avi_record_working`; `stop_sends_cancel_with_saved_frames_file_saved_duration_and_name`; `raw_true_is_refused`; `a_view_stop_or_zoom_change_finishes_the_file`; `a_write_error_finishes_what_was_written`.
- [x] **Step 2:** Implement on its own thread so a slow card never delays the stream. `clear_app_state` stays with stock.
- [x] **Step 3:** Pass, commit.

### Task 9: Proof on the unit

**Files:** Modify: `docs/validation/app-tour-on-unit.md`, `docs/STATUS.md`, `docs/research/deferred.md`, `README.md` (source offer for the GPL packages in an image).

- [ ] **Step 1:** Build and install. `ffprobe` size, rate, codec; record one clip and play it on the Mac; open a photo.
- [ ] **Step 2:** The owner, in the app: Scenery live, both zooms, a photo and a clip opened from the album, then Stargazing and back.
- [ ] **Step 3:** Daylight exposure with the owner present, the scope pointed away from the Sun.
- [ ] **Step 4:** Record, update STATUS and deferred (time-lapse, manual exposure, raw AVI), commit.
