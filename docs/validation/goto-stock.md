# How stock reports a goto

Recorded 2026-12-16 on the unit (release 0.3.1-510), hand-over off, arm open, indoors, from a test client on 4705. Two runs: one left to run
(ended with a stop after 150 s), one stopped 8 s in. `lapse_ms` values and the mount's positions are replaced by `…`.

Request: `iscope_start_view {"mode":"star","target_ra_dec":[0.712,41.27],"target_name":"GotoTest","lp_filter":false}` → code 0.

## Start

```json
{"Event":"View","state":"working","lapse_ms":0,"mode":"star","cam_id":0,"target_ra_dec":[0.712,41.27],"target_name":"GotoTest","lp_filter":false,"gain":0,"route":[]}
{"Event":"AutoGoto","state":"working","lapse_ms":0,"count":0,"hint":false,"route":["View"]}
{"Event":"AutoGoto","page":"preview","tag":"Exposure","func":"goto_ra_dec","state":"start","target_ra_dec":[0.712,41.27],"target_name":"GotoTest"}
```

## Each attempt (`count` 1, 2, 3, …)

```json
{"Event":"AutoGoto","state":"working","lapse_ms":…,"count":1,"hint":false,"route":["View"]}
{"Event":"AutoGoto","page":"preview","tag":"Exposure","func":"goto_ra_dec","state":"working","count":1}
{"Event":"ScopeGoto","state":"working","lapse_ms":…,"cur_ra_dec":[…,…],"dist_deg":…,"route":["View","AutoGoto"]}
{"Event":"ScopeGoto","state":"complete","lapse_ms":…,"cur_ra_dec":[…,…],"dist_deg":…,"route":["View","AutoGoto"]}
{"Event":"PlateSolve","state":"working","lapse_ms":0,"route":["View","AutoGoto"]}
{"Event":"PlateSolve","page":"preview","tag":"Exposure-AutoGoto","ac_count":1,"state":"start"}
{"Event":"PlateSolve","page":"preview","tag":"Exposure-AutoGoto","ac_count":1,"state":"solving","star_number":2092}
```

The guider's own `ScopeGoto` (`working`/`complete` with `close`) and `ScopeTrack` events arrive among them.

## A solve that fails (indoors)

About 31 s after `solving`:

```json
{"Event":"PlateSolve","page":"preview","tag":"Exposure-AutoGoto","ac_count":1,"error":"solve failed","code":251,"state":"fail","result":{"star_number":2092,"duration_ms":31077}}
{"Event":"PlateSolve","state":"fail","error":"solve failed","code":251,"lapse_ms":…,"route":["View","AutoGoto"]}
```

Stock then ran an auto-focus (which failed, 279) and tried again, at least three times; it had not given up when stopped at 150 s.

## Stop: `iscope_stop_view {"stage":"AutoGoto"}` → code 0

The mount stops (`ScopeGoto` ends with `state` `cancel`), the view stays and its continuous exposure starts again.

```json
{"Event":"AutoGoto","page":"preview","tag":"Exposure","func":"goto_ra_dec","state":"fail","error":"aborted","code":253}
{"Event":"AutoGoto","state":"cancel","lapse_ms":…,"count":1,"hint":false,"route":["View"]}
```

A stop with no `stage` sends the same two, then ends the view.

## Not recorded (needs stars)

A goto that succeeds: `PlateSolve` `complete` and `AutoGoto` `complete`. The terminal `AutoGoto` `fail` stock sends when it gives up
on its own was not seen either.
