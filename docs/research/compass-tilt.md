# Compass calibration and tilt: how the stock imager does it, and a 3D path

> Research note. Written from analysis of ZWO's shipped userspace binaries,
> read-only observation of a unit, and public documentation. Describes
> behaviour and maths only; contains no ZWO code. Labels: **READ** (static
> analysis; function address and binary sha256 prefix given), **OBSERVED**
> (on the unit, date given), **INFERRED**, **DOC** (public documentation or
> kernel source).

Question from the owner: the stock compass uses a 2×2 matrix, which is fine
for a level alt-az unit, but EQ mode tilts the base a lot. Does the
calibration mishandle tilt? Could a full 3D (3×3, tilt-compensated) approach
be added later without breaking what exists?

Short answer:
- Yes for the unit's imager (v3.2.0). Calibration is a 2D ellipse fit on x/y
  only. The heading is `atan2` of the corrected x/y. It ignores z and the
  accelerometer.
- ZWO's own later builds (v3.3.1 and later) added accelerometer tilt
  compensation. They still calibrate in 2D and never calibrate the z offset.
- An open 3D compass is feasible. Every input it needs is already exposed,
  even through the imager's own API. Feeding a corrected heading back to the
  stock imager through the driver is not safe.

## Sources

| binary | path | sha256 prefix | notes |
|---|---|---|---|
| imager v3.2.0 | `firmware/v3.2.0/iscope/deb/out/home/pi/ASIAIR/bin/zwoair_imager` | `61cee59a` | **Identical to the unit's imager** (OBSERVED 2026-12-04, `sha256sum` on the unit). Stripped. The analysis below uses this build. |
| imager v3.3.1 | `firmware/v3.3.1/iscope/deb/out/home/pi/ASIAIR/bin/zwoair_imager` | `8d08bd00` | Has symbols. Used for the "later builds" comparison. |
| imager v3.5.0 | `firmware/v3.5.0/iscope/deb/out/home/pi/ASIAIR/bin/zwoair_imager` | `00134ab9` | Strings only. |
| imager v2.6.1 to v3.3.0 | same path per version | — | Strings only: same calibration key set as v3.2.0. |
| seestar_alp | the owner's checkout, `device/seestar_device.py`, `front/app.py` | — | Open client. |

v3.2.0 is stripped, so functions are named here by address, plus the log tag
they print where there is one. Where v3.3.1 has a symbol for the same
function, that name is given as a label (INFERRED correspondence, from
matching strings and structure):

| v3.2.0 address | role | label |
|---|---|---|
| `0xa2518` | periodic sensor tick: balance and compass | log tag `sendSensorData` |
| `0xa6bf8` | settings load at start | log tag `LoadSetting` |
| `0x96f60` | compass fit, store and event | — |
| `0x2f5878` | 2D ellipse fit | v3.3.1 `msensor_cali` |
| `0x2f28f4` | conic least-squares helper used by the fit | — |
| `0x9b0c8` / `0x9b128` | start / stop compass calibration | API `start_compass_calibration` / `stop_compass_calibration` |
| `0x2fb954` | magnetometer reader thread | log tag `read_thread` |
| `0x2fbf38` | latest-sample getter for the magnetometer | v3.3.1 `msensor_value` |
| `0x2f0db4` | latest-sample getter for the accelerometer | v3.3.1 `gsensor_value` |
| `0xa2c38` | builds the `compass_sensor` JSON | — |
| `0x4698c` | `get_sensor_calibration` reply | — |
| `0x57784` | `set_sensor_calibration` handler | — |
| `0xe1df4` | equatorial-mode getter | log tag `GetEqMode` |
| `0xcc45c` | tilt offset for location calibration | log tag `GetCalibLocatOffset` |
| `0x9b528` | accelerometer zero calibration | log tag `CalibGSensorFunc` |

## 1. Calibration model

### Input samples

The reader thread (`0x2fb954`, READ `61cee59a`) handles each buffered
magnetometer record as follows:
- It takes the three 16-bit words and byte-swaps each one, reading them as
  big-endian.
- It scales each word by a fixed **0.15 µT**.
- It applies one of three axis permutations, chosen by model and hardware
  flags. In the default branch:
  - imager x = −(word 2);
  - imager y = +(word 0);
  - imager z = +(word 1).
  - So the imager's "z" is the chip's second register pair.
  - Which branch the S50 takes is **unresolved**. It depends on flags set
    from two hardware probes (`0x65dbc0`, `0x65dc94`) that were not
    decompiled.
- It caches the result as three floats, the "latest sample".

This also bears on open question 2 of the
[ak09915 spec](../specs/drivers/ak09915.md) (part byte order).
- After the swap and scale, the unit reads x 31.3, y −25.1, z 25.4 µT. That
  gives |B| = 47.5 µT (OBSERVED 2026-12-04, `get_device_state`), an
  Earth-like magnitude.
- The heading recomputed from these values matches to 0.01° (see §2).
- Both support the part sending its **high byte first**, i.e. the swap is
  right (INFERRED).

### Collection

- `start_compass_calibration` (`0x9b0c8`) clears two sample lists, one for x
  and one for y, and raises a "collecting" flag.
- `stop_compass_calibration` (`0x9b128`) drops the flag. Unless called with
  a "cancel" argument, it signals a worker. That the worker runs the
  fit-and-store at `0x96f60` is INFERRED: the signal target and the fit share
  the calibration state.
- On each tick (`0xa2518`), while collecting **and** the gate angle is below
  10°, the tick appends the raw (x, y) pair. It skips the pair if an existing
  sample is within 4 µT on both axes, and it stops adding at about 2000
  samples.
  - **Only x and y are collected. z is never stored** (READ).
- The gate angle is not the live tilt. It is the angle sent with the last
  `BalanceSensor` event. That value is refreshed only when the tilt crosses
  2° by more than 0.26° (READ `0xa2518`). The 10° gate therefore sees the
  tilt as it was at the last 2° crossing.
  - Consequence (INFERRED): tilting fast past 10° stops collection.
  - Tilting slowly can leave a stale value just above 2°, and collection
    then continues while the unit is well tilted.

The phone app drives the rotation: the user, or the app, spins the mount
through a full circle in azimuth. seestar_alp does not send the
start/stop/get compass calls. It only uses
`get_sensor_calibration` / `set_sensor_calibration` (READ, alp
`device/seestar_device.py`).

### Fit

READ `0x96f60`, `0x2f5878`, `0x2f28f4`:
- It needs at least **10** samples, or it emits the event
  `CompassCalibration`/`fail`.
- The fit is a **2D general-conic least-squares fit** to the (x, y) samples.
  - The design matrix has six columns, consistent with
    x², xy, y², x, y, 1 (INFERRED from the column layout).
  - The helper uses OpenCV and Eigen matrix routines.
- From the conic, with quadratic part A (2×2) and linear part b, it derives:
  - the **centre** o = −½·A⁻¹·b, the hard-iron offset in x/y;
  - a **2×2 symmetric matrix** W = (50 / r)·A^{1/2}, the matrix square root
    from an eigen-decomposition (square roots of the eigenvalues). The
    factor rescales so the corrected circle has radius **50**.
  - The exact normalising term r is INFERRED. The `50.0 / value` step is
    READ.
- The stored W is symmetric on the unit (x12 = y11, OBSERVED). This is
  consistent with a symmetric square root.
- If all outputs are finite, the results are stored. These are the globals
  `x, y, x11, x12, y11, y12`.
  - The calibration-present flag is set.
  - The raw samples are written to `/tmp/zwo/msensor_data.csv`. It was absent
    on the unit, OBSERVED 2026-12-04: no calibration since boot.
  - The six values are written to settings.
  - The event `CompassCalibration`/`complete` is emitted.

**Model: a 2D ellipse (2×2 soft-iron plus a 2-vector hard-iron) in the x/y
plane. It is not a sphere or ellipsoid. There is no z term at all.**

### Storage

The values are stored as XML settings in `/home/pi/.ZWO/ASIAIR_imager.xml` under
`setting2/imager/sensor_calibration/msensor/{x,y,x11,x12,y11,y12}`.
- Keys READ in `0xa6bf8`, `0x96f60`, `0x57784`.
- File and values OBSERVED 2026-12-04. The unit's values, dated 2024-03-15
  (a factory-era calibration):

| key | value |
|---|---|
| `x` | 27.9089 |
| `y` | 0.684183 |
| `x11` | 2.30661 |
| `x12` | −0.401666 |
| `y11` | −0.401666 |
| `y12` | 3.21083 |

- **`msensor/z` is dead in v3.2.0.**
  - `set_sensor_calibration` (`0x57784`) writes it.
  - `get_sensor_calibration` (`0x4698c`) returns the in-memory value.
  - `LoadSetting` (`0xa6bf8`) never reads it, and nothing uses it. The
    unit's file has no z key.
- At start, a missing key falls back to the identity matrix or a zero
  offset, and clears the calibration-present flag (READ `0xa6bf8`).
- The accelerometer zero offsets live next to these, under
  `.../gsensor/{x,y,z}`. On the unit they are −0.028, −0.003, 0.008 g
  (OBSERVED). Any offset above 0.2 g raises a `gsensor_abnormal` report
  (READ `0xa6bf8`).

### What `cali` means

`cali` is **not** "is calibrated". It is a **needs-calibration latch** (READ
`0xa2c38`, `0xa2518`).
- It is set when no calibration is loaded, **or** when the corrected
  horizontal vector's squared length u² + v² falls outside **400…6400**.
  That means the radius is outside 20…80, around the target of 50.
- It is cleared when the radius is back in range.
- It is evaluated only while the gate angle is between 0° and 10°.
- `code` in the same object is the inverse of "a sample was read".
- `get_sensor_calibration` reports the presence of a calibration separately,
  as `compassSensor.exist`.

On the unit the corrected radius is √7412 ≈ **86**, so `cali` = **1**
(computed below; matches OBSERVED `cali` 1). The stored 2024 calibration
fails ZWO's own plausibility check at the current site.

## 2. Heading computation

READ `0xa2518` (`61cee59a`). From the latest raw sample (x, y, z):

```
d = (x − o_x, y − o_y)                   # hard-iron, 2D
u = x11·d_x + x12·d_y
v = y11·d_x + y12·d_y                    # soft-iron, 2×2
direction = wrap360( atan2(u, −v)·180/π + 180 )
```

- **z is not used.** It is only copied into `compass_sensor.z`.
- **The accelerometer is not used.** There is no roll or pitch rotation.
- **No declination** is applied, and there is no mount matrix. The device
  tree has none, and the driver's `in_mount_matrix` is identity (OBSERVED
  2026-12-04). The only remap is the fixed axis permutation in the reader
  thread.
- `compass_sensor.{x,y,z}` are the **raw** values: after swap, scale and
  remap, but before calibration.

**Check against the unit** (OBSERVED 2026-12-04 plus the stored values above):
- d = (3.391, −25.784);
- u = 18.18, v = −84.15;
- atan2(18.18, 84.15) = 12.19°, plus 180 gives **192.19°**.
- The unit reported `direction` **192.2**, so the heading model is
  confirmed.
- u² + v² = 7412 > 6400 gives `cali` = 1, also confirmed.

Declination enters only from outside. seestar_alp's
`adjust_mag_declination` reads `get_sensor_calibration` and left-multiplies
the 2×2 matrix by a plane rotation R(θ), where θ is the declination plus a
fudge angle. It then writes the result back with `set_sensor_calibration`
(READ, alp `device/seestar_device.py`). Rotating (u, v) by θ shifts the
`atan2` result by θ, so the declination is baked into W. This too is only
correct for a level unit (see §4).

The balance angle is computed in the same tick (READ `0xa2518`):
- g = accelerometer + stored gsensor offsets;
- `angle` = acos(g_z / |g|), the tilt from vertical, in degrees;
- `balance_sensor.{x,y,z}` are those offset-corrected g components.

The accelerometer is used elsewhere, but not for the compass:
- `GetCalibLocatOffset` (`0xcc45c`) uses g_x, g_y, g_z to compute an
  alt/az pointing offset from base tilt;
- `CalibGSensorFunc` (`0x9b528`) averages 10 samples to zero the
  accelerometer, and refuses if the tilt is 20° or more.

**Internal consumers of `direction`.** In v3.2.0, the compass state is
referenced only by:
- the tick that writes it;
- the `compass_sensor` JSON builder (`0xa2c38`), called from the
  `get_device_state` code. Its literal pool sits next to the
  `"compass_sensor"` string (`0x77aa0`, `0x77dfc`).

No other code reads the heading (READ, xrefs; indirect access cannot be
fully excluded). The heading is **reported to the app**. The imager itself
does not use it for pointing.

## 3. EQ mode

READ `0xa2518`, `0xe1df4`:
- **The compass maths does not change in EQ mode.** The heading is computed
  and reported the same way at any tilt.
- EQ mode affects only one nearby behaviour.
  - In **alt-az** mode, a change of g_z larger than 0.1 g makes the imager
    send `clear_az_state` and emit `GSensorMove`: the base moved, so the
    azimuth state is dropped.
  - In EQ mode this reset is skipped.
- The 10° gate (stale, as noted above) is the only tilt awareness.
  - On a wedge (tilt = 90° − latitude, i.e. 30–60°), calibration normally
    collects nothing and ends in `fail`.
  - The needs-calibration check is skipped, so `cali` keeps its last value.
- Polar alignment does not use the compass:
  - `eqmode, skip 3PPACalib` (string, READ) shows that the 3-point PA
    calibration is skipped in EQ mode;
  - the only tilt-driven pointing aid is `GetCalibLocatOffset`, which uses
    the accelerometer.
  - Any "point the wedge north" guidance is in the phone app, reading
    `compass_sensor.direction` (INFERRED; the app was not analysed).
- How EQ mode is set: seestar_alp sends `scope_park` with
  `{"equ_mode": true|false}` and reads `mount.equ_mode` back from
  `get_device_state` (READ, alp `front/app.py`,
  `device/seestar_device.py`).

### Later ZWO builds

READ v3.3.1 `8d08bd00`, `sendSensorData` `0xb6a44` and
`compassCalibrationThreadFunc` `0xa9cdc`:

**Tilt compensation.**
- v3.3.1 **adds accelerometer tilt compensation**. When the accelerometer
  sample is valid and 0.8 g < |g| < 1.2 g:
  - it computes pitch and roll from g;
  - it builds a z term (z − o_z)·√|det W|, an isotropic z gain borrowed from
    the 2D matrix;
  - it applies the standard roll/pitch de-rotation before `atan2`.
- Otherwise it falls back to the 2D formula.
- It adds a low-pass filter on the heading.

**Calibration.**
- Calibration is still the same 2D x/y ellipse fit, now with sector
  coverage, a condition number of at most 10, and residual checks.
- It writes only `x, y, x11, x12, y11, y12, valid`.
- **`msensor/z` is now loaded and used, but no calibration ever computes
  it.** It is 0 unless set through `set_sensor_calibration`.
- So the later tilt compensation runs with an uncalibrated z hard-iron
  offset (INFERRED from the write list).
- The tilt gate for collection is now on the live tilt.

**v3.4.0 and v3.5.0** (strings only) add:
- `applyMagneticDeclination`;
- motor-driven auto-rotation for calibration (`start_compass_auto_calibration`);
- an InvenSense AGM library (`invn_algo_agm_*`). Whether the heading uses
  the AGM output was not checked.
- The calibration key set is unchanged: still 2×2 plus offsets.

`libsensor_tilt.so`, shipped since v3.3.1, is unrelated. Its exports work on
star lists, so it measures optical sensor tilt.

## 4. Consequence: does the suspicion hold?

**Yes, for the unit's firmware.** The errors come from three separate
sources.

### (a) Tilt error of a 2D compass

Let the base be tilted by θ, and let the local field have inclination I,
with horizontal part B_H and vertical part B_Z = B_H·tan I. For a pitch θ
with heading ψ, the sensor's x picks up B_Z·sin θ, which a 2D compass
mistakes for horizontal field:

```
ψ_meas = atan2( B_H·sinψ , B_H·cosψ·cosθ − B_Z·sinθ )
worst-case error ≈ tan(I)·θ        (θ small, radians or degrees alike)
```

Worst-case heading error (computed):

| inclination I | 1° | 2° | 5° | 10° | 20° tilt |
|---|---|---|---|---|---|
| 50° | 1.2° | 2.4° | 6.0° | 12.2° | 25.9° |
| 60° | 1.7° | 3.5° | 8.7° | 17.8° | 39.2° |
| 65° | 2.1° | 4.3° | 10.8° | 22.2° | 51.4° |
| 70° | 2.7° | 5.5° | 13.9° | 29.0° | 89.5° |

Once θ approaches 90° − I, the B_Z term dominates and the heading becomes
meaningless.
- Mid-latitudes typically have I ≈ 60–70°. There, even the "level" alt-az
  case with the observed 1.8° base tilt can be off by up to about 4°.
- On a wedge, tilted by 90° − latitude (≈ 30–60°), the 2D heading is not a
  ground azimuth at all.

### (b) What the 2D heading measures on a wedge

On a wedge the mount spins about the **polar axis**, so the sensor's x/y
plane is the equatorial plane. Take latitude φ and, for clarity, zero
declination.
- The field's in-plane part lies along the meridian direction. Its size is
  B·sin(φ + I), against B·cos I when level.
- The in-plane size is therefore 1.5–2.4 times larger (I = 50–65°,
  φ = 30–60°). After the level calibration, the corrected radius sits far
  outside 20–80.
  - That is the same signature as `cali` = 1.
  - The gate hides it, because the check is skipped when tilted.
- The angle the 2D formula returns is the **rotation of the RA body about
  the polar axis** relative to the meridian. It is not the azimuth of the
  polar axis.
  - A 2D compass cannot tell "polar axis aimed 5° east" from "RA body turned
    5°".
  - Only the accelerometer can provide the missing reference: the downhill
    direction of gravity within the plane.

### (c) Declination seen in a tilted plane

Projected into the equatorial plane, a declination D shrinks to

```
D' = atan2( sin D , cos D·sin φ + tan I·cos φ )
```

Examples:
- D = 10°, φ = 45°, I = 65°: D' = 4.5°.
- D = 10°, φ = 45°, I = 50°: D' = 6.4°.

So alp's "rotate W by D" correction over-corrects by about 4–6° on a wedge.

### (d) Calibration bias from z coupling

With real 3×3 soft iron S, the level spin sees x/y = S_xy·B_h + S_xz·B_Z + h.
- Body-frame B_z is constant during a level spin, so the fit absorbs
  S_xz·B_Z into the x/y offset.
- When tilted, body B_z changes, from B·sin I to about B·cos(φ + I) on a
  wedge. The absorbed offset is then wrong by S_xz·ΔB_z.
- Size: cross-axis soft iron is typically a few percent, so a few µT against
  a horizontal field of about 20–30 µT. That is a few degrees more
  (INFERRED; S_xz is unknown).

### This unit's data

The unit's own data cannot pin down I.
- The z hard-iron offset is unknown.
- The raw angle atan(25.4/39.9) is about 32°. Using x/y offset-corrected
  values, atan(25.4/26.0) is about 44°.
- Both include the unknown z offset, so neither is reliable.
- The sign mismatch (see Uncertain) must also be resolved first.

## 5. Feasibility of a 3D compass that keeps existing behaviour

### (a) Data availability

Everything needed is present.

**Magnetometer, all three axes.**
- The driver pushes X, Y and Z, and the imager enables all three (OBSERVED
  2026-12-04: `in_magn_{x,y,z}_en` = 1, buffer on).
- The imager reads z and reports it, though v3.2.0 discards it.

**Accelerometer, all three axes.**
- `mpu6500` is `iio:device2`, running the stock `inv_mpu6050` driver.
- Accel and gyro scan elements are all enabled and the buffer is on.
- `in_accel_scale` is 0.000598, and the mount matrix is identity (OBSERVED
  2026-12-04).

**Both buffers are held by the imager.** Its process has `/dev/iio:device1`
and `/dev/iio:device2` open (OBSERVED 2026-12-04, `/proc/<pid>/fd`).

**What a 3D calibration needs.**
- A level spin about azimuth cannot observe the z offset or the z gain,
  because body z is constant throughout the spin.
- A 3D fit needs orientation diversity, e.g.:
  - a level spin plus a spin on the wedge;
  - or level spins at two altitudes, if the sensor rides the altitude
    axis. It probably does not: the sensor is in the azimuth body, since
    the heading follows azimuth rotation (INFERRED).
- Two circles still condition a full 9-parameter ellipsoid poorly. Use:
  - a 3-vector offset;
  - the existing 2×2 x/y soft iron;
  - a z gain, plus optionally the two x/z and y/z couplings, fitted from the
    tilted spin (constrained model).

### (b) Access for a second consumer while the imager runs

Facts (DOC, Linux 4.19 IIO core; see
[kernel-source](../validation/kernel-source.md)):
- the IIO character device is **single-open**, so a second `open` of
  `/dev/iio:deviceN` returns `EBUSY`;
- 4.19 has **one buffer per device**; multiple buffers came in later
  kernels;
- `_raw` reads return `EBUSY` while the buffer is on (OBSERVED for the
  ak09915; `inv_mpu6050` claims direct mode the same way).

| option | how | pros | cons |
|---|---|---|---|
| **0. Use the imager's API** (no kernel change) | Poll `get_device_state` `compass_sensor.{x,y,z}` (raw µT, after swap and remap) and `balance_sensor.{x,y,z}` (g, offset-corrected) | Zero risk, works today, same frames the imager uses | Rate and latency set by the imager tick and JSON polling; values already permuted; depends on the stock imager running |
| **1. Cached-latest-sample attribute on ak09915** | The trigger handler also stores the last X/Y/Z, plus a timestamp, in driver memory. A new read-only **device attribute** (not a scan channel) prints it | Buffer bytes stay identical; scan_elements unchanged, so the imager's enumeration is unaffected; no extra I²C traffic; cheap | Magnetometer only. The accelerometer is in the stock `inv_mpu6050`, which needs either the same patch in a driver we don't own yet, or option 0 for g. Polled, not streamed |
| 2. Second IIO device from the ak09915 driver | Register a mirror IIO device fed from the same trigger handler | Real streaming buffer for the second consumer | Probe-order numbering: `mpu6500` would likely become `iio:device3` and its trigger `mpu6500-dev3`. The imager finds devices by name, but the spec's "keep numbering" rule and any trigger-name assumption would break. More code and more risk |
| 3. Userspace tap | e.g. an `LD_PRELOAD` shim on the imager's `read()` to tee bytes | No kernel change | Intrusive on a closed binary; fragile across versions; contrary to the "don't modify ZWO" spirit |
| 4. Replace the imager's compass | An open service owns both buffers; the imager is replaced or its sensor path disabled | Clean and full control | Only when the open imager or app stack exists; the stock app expects `compass_sensor` from the imager |

### (c) Feeding a corrected heading back through the driver

The stated constraint already rules this out: any transform breaks
"byte-identical output for the stock imager". It would also be technically
unsound:
1. **The order of operations is wrong.**
   - Hard iron lives in the body frame. The correct sequence is to correct
     the offset and soft iron first, then de-rotate by tilt.
   - The imager subtracts its offset and applies W **after** the driver. A
     pre-rotated vector minus a body-frame offset is not the corrected
     vector.
   - To cancel this, the driver would have to apply the inverse of the
     imager's W and o, which are stored in a userspace XML file. They can
     change at any time, through calibration or alp's declination rewrite,
     without the driver knowing.
2. **Calibration feedback.**
   - A calibration run would fit an ellipse to data the driver had already
     transformed with the old calibration and the live tilt.
   - The driver cannot tell when a calibration run is in progress.
   - The result is a fit of a moving target, and tilt and spin would be
     confounded.
3. **Encoding.**
   - The driver would have to reproduce the imager's model-dependent axis
     permutation and signs, and the byte swap.
   - It would also need the 0.15 µT quantisation and int16 saturation.
   - A wrong guess of the remap branch silently rotates the heading by
     multiples of 90°.
4. **Inputs.** The tilt comes from the accelerometer, in another driver.
   Cross-driver coupling in the kernel would be a new design.
5. **Semantics.** On a wedge the "correct" answer is the polar-axis azimuth.
   No 2D vector fed to a 2D compass can express that alongside the RA
   rotation the imager also infers from the same vector.

The only safe "feedback" is through the existing calibration API:
- `set_sensor_calibration` with a better 2×2 and offset, as alp already
  does for declination;
- and, on v3.3.1 and later, a real `msensor/z` offset.

This improves the level case only. It cannot add tilt compensation to
v3.2.0.

### (d) Recommendation: a minimal path to an open compass

1. **Now, with no kernel change:** an open compass service that polls
   `get_device_state` for the raw mag xyz and g xyz. Then:
   - solve the frame alignment first, with a tilt test (see Uncertain);
   - run a two-spin calibration (level, then on the wedge or at a known
     tilt) and fit the 3-vector offset plus the constrained soft iron of
     §5(a);
   - compute a tilt-compensated heading: de-rotate by roll and pitch from g,
     then `atan2` of the horizontal components;
   - on a wedge, report the **polar-axis azimuth**: use g for the in-plane
     downhill reference, and B for north;
   - apply declination in the level frame (true north = magnetic + D),
     never as a 2D matrix rotation.
   - Leave the stock imager and app untouched. Optionally push an improved
     2D x/y calibration back through `set_sensor_calibration` for the stock
     app's level-only benefit.
2. **Later, small driver addition:** if rate or latency of option 0 is
   insufficient, add the cached-latest-sample **device attribute** (option
   1) to the open ak09915 driver.
   - Keep the buffer bytes, scan elements, trigger and numbering identical.
   - Do the same for the accelerometer once an open `inv_mpu6050`
     replacement exists.
3. **Eventually:** when the open stack replaces the imager, the compass
   service owns both buffers (option 4). It can then serve
   `compass_sensor.direction` itself, tilt-compensated.

## Uncertain / open

- **Axis frames and signs.**
  - When level, the accelerometer reads z = +1.0 g, and the magnetometer's
    reported z is +25.4 µT.
  - In a z-up frame in the northern hemisphere the field's vertical
    component should read negative. So either the two frames' vertical axes
    differ in sign, or the z hard-iron offset is large.
  - The imager's "z" is a permuted chip axis, and which remap branch the S50
    takes is unresolved.
  - A controlled tilt test (read-only, watching `get_device_state` while
    tilting) must settle this before any tilt compensation.
- **Where the sensors ride.** The magnetometer is in the azimuth body
  (INFERRED: the heading follows azimuth). Whether the MPU-6500 is on the
  same board, so that it shares the magnetometer's frame, is INFERRED, not
  confirmed.
- **Fit details.** The exact conic-to-matrix normalisation is INFERRED
  (READ: the `50 / value` scaling). Which worker runs the fit on stop is
  INFERRED.
- **Stale tilt gate.** The behaviour in §1 is READ. Its practical effect
  (collection while slowly tilted) is INFERRED.
- **Later builds.**
  - v3.3.1's tilt compensation is READ.
  - Whether v3.4.0 and v3.5.0 heading uses the AGM fusion is not checked.
  - Whether the phone app uses `direction` in EQ setup is not checked.
- The unit's calibration dates from 2024 and fails ZWO's own radius check
  (`cali` = 1). A fresh level calibration at the current site would change
  the numbers above, but not the conclusions.
