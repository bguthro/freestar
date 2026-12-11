# freestar-solver

Freestar's plate solver, `freestar-solve`: it reads frames the Seestar saved and solves them with
[olive-solve](https://github.com/mconsidine/olive-solve) (the `tetra3` crate, Apache-2.0), pinned to revision
`03a72e2b9d7b3e10dc40eab816640a4498b2245f`.

- Design: `docs/superpowers/specs/2026-12-11-solver-design.md`.
- Plan: `docs/superpowers/plans/2026-12-11-solver.md`.

Status: Task 1 is built and host-tested: the crate, FITS reading (`src/fits.rs`) and the armv7 cross-build step in
`os/build.sh`. There is no command line yet and nothing is installed in the image.

## FITS reading

`fits::read_frame` reads a 16-bit, two-axis primary image (`BITPIX` 16, `NAXIS` 2, `BSCALE` 1, `BZERO` 32768 or 0)
into row-major physical values, `pixels[y * width + x]`. Anything else is `Unsupported`; a short file is `Truncated`.

Only `BAYERPAT`, `RA`, `DEC`, `FOCALLEN`, `XPIXSZ` and `EXPTIME` are kept. Every other card is skipped without its
value being read, so the site keys `SITELAT` and `SITELONG` never reach a struct, a debug print or an error message.
The tests build their FITS bytes in code; no real frame is in the repository.

## Building

- Host: `cargo test --locked`, `cargo clippy --all-targets -- -D warnings`.
- Unit (armhf): `os/build.sh` runs `cargo build --release --locked --target armv7-unknown-linux-gnueabihf` in its
  build container, with the persistent cargo cache.

`generator` is a direct dependency pinned to `=0.8.5`: olive-solve pulls it in, and 0.8.13 needs Rust 1.95 (the
toolchain here is 1.94.1). olive-solve's build-dependencies (`pyo3-build-config`, `tonic-build`) are never built,
since `tetra3` has no `build.rs`; no `[patch]` is needed.

## Annotation

With `--annotate`, the OpenNGC objects (`data/openngc.csv`, tag `v20260501`, CC BY-SA 4.0; see
`data/OPENNGC-LICENSE.md`) within the tile's radius of the hint go to tetra3 as `target_sky_coord`. A solved frame's
report then carries `"objects": [{"name", "type", "ra_deg", "dec_deg", "x", "y"}]` with the ones that land inside the
frame, in original pixels; the list is empty when none does. Without `--annotate` there is no `objects` key.
