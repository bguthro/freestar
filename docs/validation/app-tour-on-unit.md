# The app's screens against the camera hand-over (2026-12-16)

The owner toured the app on stock (release 0.3.1-462) with the session recorder on, indoors. The recording is not in the repo.

## What the app sent that concerns the camera

| Screen | Requests | Hand-over today |
|---|---|---|
| Stargazing | `iscope_start_view {"mode":"star","selected_cam":"View"}`, `iscope_start_stack`, `iscope_stop_view` (stage `Stack`, or none), `set_setting {"stack":{"capt_type"/"capt_num"}}`, `is_stacked`, `iscope_match_target_name` | Works (record button, continuous capture). A start of the view already running answers 203 |
| Scenery | `iscope_start_view {"mode":"scenery"}`, `save_image`, `set_setting {"rtsp_roi_index"}`, `start_record_avi {"raw":false}`, `stop_record_avi`, `clear_app_state {"name":"AviRecord"}` | None of it: the start answers 207 |
| Planet (Jupiter) | `iscope_start_view {"mode":"solar_sys","target_type":"planet",...}`, `iscope_stop_view {"stage":"AutoGoto"}` | The start answers 207 |
| Reconnect | `iscope_get_app_state` | Goes to stock, which knows nothing of the hand-over's view or stack |

Moon, solar, dark, autofocus, albums and polar alignment were not exercised.

## What stock sent

- **Scenery:** `View working` (mode `scenery`, `exp_ms`, `manual_exp`, `timelapse`), the wheel to 1, then `RTSP working` (`port` 4554, `roi_index`): the picture is an RTSP stream, not the image socket. `save_image` gives `SaveImage working`/`complete` with the file name (`MyWorks/Scenery_photo/<stamp>-Scenery.jpg`). A new ROI restarts RTSP. Recording gives `DiskSpace`, `AviRecord working`/`cancel` with `saved_frames` and `file_saved` (84 frames in 10.6 s).
- **Planet:** `View working` (mode `solar_sys`), then `AutoGoto`: `ScopeGoto`, a 2 s exposure, `PlateSolve`, `AutoFocus`, and again. Indoors the solve failed and the owner stopped it, so the planet view after a goto was not seen.

## Step 1, on release 0.3.1-467 (2026-12-16)

Stock's answers, recorded first: a start of a running view answers 0; a start during a stack ends the stack and returns to the live view; `iscope_get_app_state` carries `View`, with `Stack` inside it while stacking. With the hand-over on, a test client then ran: start, start again, record, stop stage `Stack`, stop at once, start, state query, record, start during the record, start, state query, stop. Every request answered 0 within 1.4 s, and the view was working again at both state queries. Not yet checked from the app.


## Indoor app session (release 897, 2026-12-23, hand-over on)

- Album: folders holding only FITS files show no thumbnail, as expected; the others do. Deleting a video from the app worked.
- Scenery: brightness and manual exposure changed, app closed and reopened: the scope reported defaults and the view started in automatic
  exposure, so sliders and picture agreed (D62). Whether stock keeps the brightness across this is not known.
- `freestar-viewd` restarted under a running Scenery view: the picture froze with no event. Backing out sent `iscope_stop_view`, answered 0
  with `View cancel none`, and Scenery started again (D07).
- A photo and a short video taken in Scenery showed in the album with thumbnails and opened.
- `air_ble` stopped (it did not restart): the app, closed and reopened, connected over station Wi-Fi and Scenery worked (D25). Not tried:
  pairing or Wi-Fi setup without it.

2027-01-02, release 0.5.0-117: `freestar-viewd` restarted under the app's open Scenery view. The view service started the view again by itself
(working within 3 s), and the owner saw the picture come back and move, without backing out.

## Do not disturb: the lamps (release 901, 2026-12-23)

Stock alone, `dark_mode` true: a Scenery view switches GPIO 85, 86 (power lamp) and 110, 111, 116, 117 (battery lamps) low, and the stop
restores them; the owner saw both sets go out and come back. Under the hand-over before this release they stayed lit. With release 901, a
Scenery view started through the front: the same six lines low during the view, high after the stop, no `lamps.json` left behind. Not tried on
the unit: a stack, a goto, a front restart mid view, a charger change mid view.
