# The app's slew progress and stack title, on the unit

2026-12-24 and 25, an S50 under a Freestar boot with the hand-over on, the Seestar app connected through the front. Night, outdoors,
target M 42.

## What was wrong

- **No progress during a slew.** Stock sends a `ScopeGoto` `working` event about once a second (`cur_ra_dec`, `dist_deg`, route
  `["View", "AutoGoto"]`). The front sent none, so the app showed no distance and the atlas marker jumped at the end.
- **"Unknown Target" as the title of a stack.** The title was the target's name through the goto and changed to "Unknown Target" as
  the stack began.

## What the session recorder showed

One recorded session (`handover.sh record on`), a goto and a 60 s stack. Only method names, states and the name members were read;
the recording was deleted from the unit afterwards.

| Line | Target in it |
|---|---|
| app `iscope_start_view` | `target_name` and `target_ra_dec` |
| `View working` of the goto | both |
| app `iscope_match_target_name`, then our reply | `original_name` and `matched_name` the target, `changed` false |
| app `iscope_start_stack {"restart": true}` | none (as with stock) |
| `View working` sent as the stack starts | **none** |

During a stack the app asks nothing on the control connection but its 5 s `test_connection`, so the title can only come from what is
sent around the start. Answering `iscope_match_target_name` (it was refused with 103 before) and naming the target in the merged
`get_view_state` did not change the title. Naming it in the `View` event that opens the stack did.

## Results

| Check | Seen |
|---|---|
| Slew progress | the app shows "Distance to target" counting down, the atlas marker moves, and the refine step shows |
| Title during a stack | "M 42" (owner's screenshot), where it read "Unknown Target" on the three releases before |
| `iscope_match_target_name` | answered with the name of the view (recorded) |
| `get_stack_state` of the stack daemon | `target_name` "M 42" while stacking |

## Not checked here

- Whether stock's `View` event at a stack start carries the target: inferred from the app's behaviour, not recorded on a stock boot.
- A stack started with no goto before it (no target): the event keeps its old shape.
- The view daemon's `View working` after a stack is stopped has no target either; the title after a stop was not looked at.
