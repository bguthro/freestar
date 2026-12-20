# CPU pinning on the unit: not worth it (2026-12-20)

Question (deferred 2026-12-13): would pinning the daemons to their own cores help? Measured on the unit: release 0.3.1-669, hand-over on
(stock running without the camera), indoors on the charger, 4 cores, `ondemand` governor, SoC 37 to 45 C. Affinity was set on the running
processes with `taskset -a -p` and put back afterwards; no unit file was changed. "Loaded" is four processes copying memory, which is heavier
than anything the unit normally runs.

**Result: no `CPUAffinity`.** It halves the video stream, does nothing for the star view, and gains a few tens of milliseconds on a solve.

## Video stream (scenery view, RTSP, 1080 x 1920, 10 ms manual exposure)

30 s of packet timestamps read with `ffprobe` over TCP, pictures a second:

| camerad and viewd | idle | loaded |
|---|---|---|
| unpinned | 22.9, 22.9 | 8.4, 8.3 |
| pinned (camerad core 1, viewd core 2) | 10.0, 10.0 | 4.7, 5.1 |

Then idle, one daemon at a time: viewd pinned alone 9.8; camerad pinned alone 20.7. viewd uses 1.9 to 2.4 cores when free, so one core
throttles it.

## Star view (0.5 s frames on the 4800 protocol, read on the unit)

60 s per condition, pinned as above. All four held 2.0 frames a second with no missed frame.

| condition | 95th percentile gap, ms | longest gap, ms |
|---|---|---|
| idle, unpinned | 508 | 516 |
| idle, pinned | 510 | 536 |
| loaded, unpinned | 611 | 692 |
| loaded, pinned | 626 | 675 |

## Solver (`tools/validation/pin_bench.py`, six saved M35 sub-frames, 10 rounds, extract plus solve, ms)

| condition | median / p95, pinned to core 0 run | median / p95, pinned to core 2 run |
|---|---|---|
| idle, unpinned | 88 / 95 | 89 / 97 |
| idle, pinned | 74 / 80 | 73 / 78 |
| loaded, unpinned | 146 / 175 | 142 / 180 |
| loaded, pinned | 117 / 154 | 120 / 144 |

Pinning the solver is 16 to 20% faster on the median, which is 15 to 29 ms on a step that runs once per stacked frame (10 s on the sky).
This timed the `freestar-solve` command. `freestar-stackd` solves inside its own process and was not measured pinned, and neither was a
stack running under load.
