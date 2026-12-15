# Continuous capture on stock (the app's "continuous capture", 5 frames)

Seen 2026-12-14 on a stock boot (release 410 installed, camera hand-over off), indoors, the owner driving the app. Event names and
fields only; no coordinates, bodies or frames were kept.

## Request sequence from the app

`iscope_start_view {mode: star, selected_cam: View}`, `set_setting {stack: {capt_num: 5}}` (the app had set `capt_type: "cont_capt"`
earlier; `get_setting` then shows `stack.cont_capt: true`, `stack.capt_type: "cont_capt"`, `stack.capt_num: 5`), `is_stacked`
(`{is_stacked: false}`), `iscope_match_target_name` (no params; on stock it answers `{original_name, matched_name, changed}`; with the
camera handed over the stock imager answered 100, and the app went on regardless), `iscope_start_stack {restart: true}`.

## Events after `iscope_start_stack` (stock answers 0 about 1.2 s after the request)

1. `ContinuousExposure` `cancel` (route `["View"]`): the live view's exposure stage ends; then `View` `working` again.
2. `Initialise` `working` (route `["View"]`). Inside it: the wheel closes and reopens (`WheelMove` position 0, then 1), then an
   `AutoFocus` sweep (`AutoFocus` `working`/`start`, `FocuserMove`, `Exposure`, route `["View","Initialise"(,"AutoFocus")]`). With no
   stars it ended `AutoFocus` `fail` code 279 "no star is detected"; the stack went on. Then `Initialise` `complete` (route `["View"]`).
   A first run, with no matching dark in the library, ran `DarkLibrary` `working` events (percent, route `["View","Initialise"]`) for
   about 45 s here instead of the wheel moves.
3. `Stack` `working` `cont_capt_frame: 0`, then `Stack` `start`, `DiskSpace` `used_percent`.
4. Per frame: `Stack` `working` `cont_capt_frame: n` (route `["View"]`), then `Stack` `frame_complete` `frame_type: "light"`,
   `stacked_frame`, `dropped_frame`, `total_frame`, and, with no stars, `error: "stack error, too few stars"`, `code: 263`.
   (With every frame unsolved, `stacked_frame` and `dropped_frame` both equalled `total_frame`.)
   The app's countdown to each frame comes from the `Exposure` events around each exposure (route `["View","Stack"]`): `Exposure`
   `working` (`exp_ms`, `port` 4700), `Exposure` page `stack` `start` (`exp_us`, `gain` 80), page `stack` `downloading`, page `stack`
   `complete`, then `Exposure` `complete` (`lapse_ms`, about the exposure plus 1 s). They come before each `Stack working` frame event
   (release 413 omitted them: the app showed "initialization complete" and never started its count-down).
5. After the 5th frame (the 5th exposure was cut with `Exposure` page `stack` `fail` code 514 "interrupt", `Exposure` `cancel`): `Stack` `fail` `error` 263 `cont_capt_frame: 5` (all five had too few stars), then `ContinuousExposure` `working`:
   the live view resumes by itself. The success terminal event (with stars) was not seen.

## Not seen

The terminal event when frames did stack; what the saved files are in this mode (sub-frames were not looked at).
