# Scenery view in daylight, 2026-12-18

Release 0.3.1-600, the owner's scope outside on trees, the arm open at the horizon, the Sun out of frame. Driven through the front; only the view, photo and settings
were used (no slew, park or open from here).

## The arm state (for the record)

The owner closed the arm with the joystick in stargazing mode; the app then showed it open, and "close arm" was pressed again. The mount then said `close: true`,
altitude -89.8, not moving. The mount's park flag and the arm's real position are separate things, and a joystick move does not update the flag.

## The purple picture and the strip on the left (release 490, unreproduced)

14 cycles of start, zoom (0, 1, 2), manual exposure with exposure and gain changes (0.3 to 20 ms, gain 0 to 300), photo, stop. Each photo measured: no purple cast
(red and blue against green 0.92 to 1.00; a purple picture sits well above 1) and no strip (the left 6 % against the next 6 %: 2 to 8 on every photo, 12 on one whose
left edge was a branch, which a look confirmed). 14 of 14 clean, so still not reproduced.

## Ours against stock, the same trees minutes apart, equal size

| | ours | stock |
|---|---|---|
| mean saturation (HSV, 0 to 255) | 55 | 65 |
| luma standard deviation | 53 | 62 |
| bright (sky) pixels, mean RGB | 225 236 240 | 245 235 239 |

Stock's picture has about 17 % more saturation and contrast and a pink-magenta tint in the highlights; ours is neutral and flatter. Which is better is the owner's call;
this is the first daylight measure for the "saturation, brightness and contrast" gaps on the deferred list. Not changed.

## Two small findings

- Stock's view-state `exp_ms` was **2115.0** in daylight, exactly the value it gave indoors on 2026-12-16, while its own manual-exposure reply gave a live `isp_exp_ms` of 2.074.
  So `exp_ms` there looks like a stale initial value in microseconds, not the live exposure. Ours reports the live exposure in milliseconds. Not changed until the app is
  seen to read it.
- The zoom the app (or a test) sets stays for the next view: after a zoom-1 test the next view opened at zoom 1 (536 x 960 photos). Stock does the same through `rtsp_roi_index`.

## Seven more photos, same trees, ours and stock interleaved (8:31 to 8:35)

| | saturation | luma spread | mean R / G / B |
|---|---|---|---|
| ours (3 photos) | 56 to 57 | 50 | 77 / 75 / 72 |
| stock (3 photos) | 60 | 60 | 86 / 73 / 75 |

Taken minutes apart, the saturation gap shrank to about 5 % (the earlier 17 % was light changing between shots, not a real gap), so `SATURATION` 1.4 stays.
What does hold in both sets: stock has about 20 % more contrast (luma spread 60 against 50) and a warmer balance (red 18 % above green; ours 4 %). Neither is changed;
a contrast curve and a warmer balance are the owner's call. One frame, the first photo after the hand-over came back on, was darker (mean 64) and far more saturated (79) than the next
(mean 79, saturation 56): the exposure and balance had not settled yet. Not purple, and gone a few seconds later.

## Release 604 (contrast), photos against stock

Eight photos on the trees as the owner re-aimed them: ours (5) saturation 57, luma spread 49, sharpness (mean gradient) 8.0; stock (3) 64, 54, 9.6. Stock's contrast is now 1.09 times ours
(1.20 before; a different scene, so not a clean before and after) and its picture is about 20 % sharper, which may be focus or stock's own sharpening; unchecked.
The first photo after a fresh view start was again dark and over-saturated (mean 64, saturation 94, against 79 and 57 for the next): exposure and white balance had not settled. Seen twice.

## The focus box (found by the owner)

The app draws a focus box from `center_xy` in the `AutoFocus` events. On stock it sits in the middle of the picture, red while the focus works and white when it is done. Ours
showed it small in the upper left. Stock's `AutoFocus working` and `complete` carry `center_xy` [540, 960] (the middle of the 1080 x 1920 picture) at zoom 0, [132, 240] at zoom 2
(the middle of the 264 x 480 picture); at zoom 1 it answered [540, 960] once, which looks stale (the picture there is 536 x 960), so zoom 1 uses its own middle, [268, 480], unverified.
Ours sent [360, 640], the middle of the 720 x 1280 stream, which the app takes to be a point a third of the way in. Fixed in the scenery view (`focus_center(roi)`)
and in the Moon sequence's `AutoFocus fail` (the front sent the same wrong value; its stock original is unknown, so it now uses the zoom-0 middle). A star view's own focus events are stock's,
relayed unchanged; ours sends none there.
Stock's focus sweep also sends `FocuserMove` events (a move of 40 steps about every 0.4 s) and an `AutoFocus working` per point with `result {x_scale, y_scale, points, status_flag}`; ours is built and host-tested to send the same shape; compare the two on the unit once the fix is installed.

## Release 606 on the unit (focus center)

Installed (current 606, previous 604); the arm was parked first and reopened to the horizon. Our autofocus in the scenery view sent `AutoFocus working` and `complete` both with `center_xy` [540, 960]
(11 working events with `result {points, status_flag, x_scale, y_scale}`, 10 points). One difference from stock remains: stock also sends a `FocuserMove` (`working`, then `complete`, `route` View and AutoFocus)
for each step of the sweep; ours sends none. Whether the app needs them is unknown (it draws the box from `AutoFocus`). The owner is to look at the box in the app: middle of the picture, red while it works, white when done.

## The focus box was still in the corner after 606: the second source

The owner saw the box still in the upper left. The app also reads `center_xy` from the settings: stock's `get_setting` and the `setting` block of `get_device_state` hold [540, 960] with
its camera open and **[0, 0] while it has none**, which is what the hand-over leaves, and (0, 0) is the corner. The front now fills that value (as it already fills the exposure and gain
ranges stock lacks without a camera): a [0, 0] becomes [540, 960] in both replies; any other value stock reports is left alone. Tests in `daemons/front/tests/merge.rs`.
The zoom-dependence of that setting on stock (the focus event follows the zoom) is not measured; the setting is filled with the zoom-0 middle.

## The focus box, third source (release 608 left it in the corner)

Stock's `get_view_state` has no `AutoFocus` member before a focus; while one runs `View.AutoFocus` is `{state "working", lapse_ms, center_xy [540, 960]}` (with a nested `FocuserMove {state, lapse_ms, position}` and
`stage` "FocuserMove" inside it from the first move on), and once it ends it **stays** there with `state` "complete" and the final lapse. `View.stage` stays "RTSP". Ours had no such member, so the app had nothing to place or colour
its box from (its colour follows `state`: red while working, white when complete). viewd's scenery state now carries `AutoFocus {state, lapse_ms, center_xy}` from the start of a focus (without the nested `FocuserMove`), keeps it
after the end with the end's state and lapse, and a new view clears it. Tests in `view/state.rs` and `view/control.rs`.

## Release 610: still in the corner. The recorded app session (recorder on, then deleted)

With the recorder on, the app's own autofocus was recorded under the hand-over and then on stock (the owner pressed autofocus in each; on stock the box was in the middle, went red, then white; under the hand-over it stayed in the corner).
The app received `AutoFocus working` with `center_xy` [540, 960], and the state carried `View.AutoFocus`, in both. Compared event by event, the only structural difference was that stock sends a `FocuserMove` pair
(`working` at the position the focuser was at, `complete` at the one it went to, `lapse_ms` 0 and about 64, `route` [View, AutoFocus]) for every step of the sweep and ours sent none. The scenery view now sends them.
The first `AutoFocus working` with a `result` on stock carries no `points`; ours had them. Not changed.

## Release 612: still in the corner; what was compared and ruled out (2026-12-18)

Ruled out as the cause, each compared on the unit with stock: the `AutoFocus` events (same keys and values, plus the `FocuserMove` pairs since 612); the `AutoFocus` member of the view state; `center_xy` in the settings;
the replies to `start_auto_focuse` and `stop_auto_focuse` (identical); the stream size (the box was also in the corner at zoom 1 and 2, where our stream is the same size as stock's); the RTSP session description (neither has a frame size).
Differences that remain and are not shown to matter: stock sends `View working` before `WheelMove start`, answers `iscope_start_view` after `WheelMove start` and sends `RTSP working` about 2 s after the wheel is done, while we send
the wheel events first and `View working` and `RTSP working` right after the answer; stock's view reports `exp_ms` 2115.0 (a stale value), ours the live 20.0.
Separate gap, bigger than the box: stock's stream is 1080 x 1920 at 30 fps (H.264 High) and ours 720 x 1280 at 10 fps or less, recordings included; see `deferred.md`.
The recordings made for this were deleted from the unit and the Mac; the recorder is off.
