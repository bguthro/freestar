# Stage 2: plate solving from stored frames (design)

Roadmap: `docs/research/imager-roadmap.md`, stage 2 ("plate solving and annotation from stored frames; star detection and
matching"; proof: "solve stored frames; compare with stock results"). Reuse verdicts: `docs/research/imager-reuse.md`
(Plate solving, and the olive-solve narrow-field test).

## Intent

Freestar needs its own plate solver before it can take over goto, framing, annotation, stacking alignment or polar
alignment (stages 4 and 5). Stage 2 builds that solver and proves it on frames the scope has already saved, with no
camera and no change to what the app sees. The camera stays with the stock imager until stage 3, so nothing in stage 2
answers a 4700 method.

## Calls made for this design (owner: correct any)

The owner asked to proceed from the roadmap without a design discussion. These are my calls:

1. **Solver: olive-solve (Rust tetra3), using its own built-in star extractor**, built into a Freestar crate. (sycamore-extract
   is not needed: olive-solve's `tetra3` crate carries an extractor behind its default `extractor` feature.) Not
   astrometry.net. Reasons:
   - The stock imager does not run astrometry.net. The v3.5.0 firmware has no `astrometry-engine` and no index files;
     it ships `libstar_detection.so` and solve code inside `zwoair_imager` (READ, file and function names only). The
     roadmap's "astrometry.net packaged for armv7" was an assumption, and parity with stock does not need it.
   - olive-solve already solved two S50 stacks to within 2 arcsec in about 20 ms on the unit. It is Rust, in-process,
     Apache-2.0, with no index-file daemon.
   - astrometry.net stays on the Mac as the **reference** (truth) for the tests. A blind fallback is deferred (ASTAP first).
2. **Star database: regional tiles, chosen by a position hint.** A whole-sky tetra3 database at the S50's field (about
   0.71 × 1.26 degrees) is about 6 GB. It would fit on the album partition (48 GB free) but not in the unit's 1.7 GB of
   RAM, and one 45 MB tile takes about 5 s to load. Each tile covers a fixed sky region with a margin. The solver loads
   the tile containing the hint (the frame header's RA/Dec now; the mount position later). Stage 2 defines the tiling and
   builds only the tiles the test frames need. A whole-sky tile build is a separate batch job (deferred).
3. **Deliverable: a library crate plus a command-line tool, not a daemon.** `daemons/solver` (crate `freestar-solver`):
   a library and a `freestar-solve` binary installed in the image. With no camera and no 4700 methods in this stage, a
   daemon would have no caller. The 4700 solving methods (29 in `imager-request-surface.md`) are wired in stage 4.
4. **Annotation is in, small.** After a solve, list the catalogue objects inside the field with their pixel positions.
   The catalogue is OpenNGC (CC BY-SA 4.0), shipped as a data file with its attribution. Drawing on images, comets and
   planets are out.
5. **The proof uses the 611 saved frames** on the unit's album partition (single 10 s frames, 1080 × 1920 portrait,
   Bayer GRBG, IR-cut filter, BITPIX 16). These are single live frames, so this also covers most of night test 2
   (`docs/validation/night-tests.md`), apart from a sparse high-latitude field, which these frames do not include.

## Approaches considered (2026-12-11)

| option | why not chosen |
|---|---|
| olive-solve (Rust tetra3), **chosen by the owner** ("keep olive-solve unless there is reason to look elsewhere") | — |
| ASTAP (Pascal, MPL-2.0; whole sky from a ~900 MB database, no hint) | the strongest blind fallback; not needed while a hint exists. First candidate if hinted solving proves not enough |
| astrometry.net | slow on the unit, large index sets, not what stock uses; kept on the Mac as the test reference |
| StellarSolver | wraps astrometry.net internals with a Qt dependency |
| zodiacal, arcsec (Rust, astrometry.net method) | young and unproven |
| other Rust tetra3 ports | no advantage over olive-solve, which is already tested |
| cedar-detect (star detection) | FSL-1.1, not free for commercial use; olive-solve's own extractor instead |

"A reason to look elsewhere" is defined by the proof: if G3 fails on the saved frames, or hinted solving cannot cover the
cases the app needs, ASTAP is evaluated next (`docs/research/deferred.md`).

## Goals

- G1: `freestar-solve <frame.fit>` on the unit prints one JSON result: success or failure; centre RA/Dec (J2000); roll;
  pixel scale; field size; star and match counts; solve time; and the tile used.
- G2: `freestar-solve --annotate` adds the OpenNGC objects in the field, with pixel positions.
- G3: **Accuracy:** at least 95 % of the saved frames that astrometry.net solves are also solved by `freestar-solve`, with
  the centre within 10 arcsec of astrometry.net's, and no false solve (a reported solve more than 1 arcmin off).
- G4: **Speed:** median solve under 1 s on the unit with the tile already loaded. The one-time tile load is reported
  separately.
- G5: **Stock comparison:** a report of each frame's header RA/Dec (what the stock imager recorded) against Freestar's
  solve. This is reported, not gated, because it is not known whether stock writes the mount position or a solved
  position there.
- G6: Tile build is reproducible from a pinned Gaia DR3 extract and a pinned generator, scripted under `tools/`.

## Non-goals

- Any 4700 method, event or app-visible change (stage 4).
- Live frames, the camera, the ISP (stage 3).
- Blind whole-sky solving (deferred; astrometry.net or a whole-sky tile set).
- Stacking, alignment, polar alignment (stages 4 and 5).
- Comets, planets, drawing on images.

## Anti-goals (a failure even if it works)

- **A wrong solve reported as right.** A false match is worse than "no solve": later stages will slew on it. Every
  solve must pass a verification (enough matched stars and a low residual); otherwise the tool reports failure.
- **Leaking the owner's site.** The frames' headers carry `SITELAT` and `SITELONG`. No frame, header dump or value from
  those keys goes into the repo, a log, a test fixture or a report. Test fixtures are synthetic, or real frames with
  those keys removed and kept out of git.
- **Committing catalogue data without attribution**, or any ZWO binary, catalogue or capture.
- **Disturbing the stock world.** The tool reads frames; it never writes to the album, and it runs under a Freestar boot
  only.

## How it fits together

- `daemons/solver` (Rust, workspace conventions in `daemons/README.md`):
  - `fits`: read a 16-bit FITS image and the header keys the solver needs (size, `BAYERPAT`, `RA`, `DEC`, `FOCALLEN`,
    `XPIXSZ`). The site keys are never read into memory beyond skipping them.
  - `luma`: Bayer to a single luminance plane, 2 × 2 binned (960 × 540 portrait), which is enough for star centroids and
    four times less work.
  - `extract`: olive-solve's extractor on that plane; brightest *N* centroids (start at 60, as in the reuse test).
  - `tiles`: the tiling scheme and the tile index; load the tile for a hint.
  - `solve`: olive-solve's `tetra3` with the field width estimate from `FOCALLEN` and `XPIXSZ` (fallback 0.71 degrees);
    then verification. The hint chooses the tile only: tetra3's `attitude_hint` is a full attitude (including roll),
    which a frame header cannot give, so it is not used.
  - `annotate`: OpenNGC lookup inside the solved field.
  - `freestar-solve`: the command-line tool.
- `tools/solver/`: the tile builder (Python on the Mac: Gaia DR3 extract, then cedar-solve's database generator), and the
  comparison harness: run `freestar-solve` on the unit and astrometry.net `solve-field` on the Mac over the same frames,
  then write a report of counts, errors and timings, with no header values.
- The image build installs `/usr/lib/freestar/freestar-solve`. Tiles live on the album partition under
  `/boot/Image/freestar/solver/` (not in the root image: they are large and change separately).

## Constraints carried over

- Clean room: names only from ZWO binaries; no ZWO code, catalogue or capture in the repo.
- Rust stable, pinned; dependencies vendored; `cargo test --locked` and clippy clean. olive-solve is
  pinned by commit; the `generator` crate pinned to 0.8.5.
- Licences: olive-solve Apache-2.0; Gaia DR3 CC BY-SA 3.0 IGO and OpenNGC CC BY-SA 4.0, each with
  attribution in the image and the repo.
- Releases are packaged with `out/p3i/zImage`; the owner approves each install.

## Left to the builder

- The exact tile layout (size, overlap, magnitude limit), within the budget: a tile loads in under 5 s on the unit.
- The verification thresholds, as long as G3's no-false-solve rule holds on the test set.
- Star count *N* and the extraction threshold.
- The report format.
