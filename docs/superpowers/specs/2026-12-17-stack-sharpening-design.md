# The stack's sharpening step: design (short)

Approved by the owner 2026-12-17 after the side-by-side of our stack and stock's (`docs/validation/stack-on-unit.md`, "Stock's stack is
sharper than ours"). The owner prefers stock's look.

**Why.** Stock's stacked stars are about 30% narrower than ours (half-flux diameter 2.63 px against 3.82) at the same flux; averaging more
frames does not narrow ours. Stock's stack stage sharpens.

**Goal.** Our stacked picture's stars match stock's width, with no more background noise than now. Non-goals: matching stock's extra lift
on stars above flux 5000 (report what is left), a setting in the app (stock has none), changing the saved sub-frames.

**Approaches tried** (host spike on the Double Cluster stack, star width at fixed positions): Richardson-Lucy with a Gaussian kernel, sigma
1.2 px and 10 iterations, gave 2.54 px and lower noise; sigma 1.5 gave 2.23. Unsharp mask reached 2.7 to 2.8 px but multiplied the noise by
about 3. Chosen: Richardson-Lucy, sigma 1.2 px, 10 iterations (constants, not settings).

**Design.**
- `daemons/imaging/src/sharpen.rs`: `sharpen(&mut Rgb)`. Changed on the unit check (2026-12-17): the luminance (mean of the planes) is
  deconvolved and the change is added to all three planes, because sharpening each plane alone gave bright stars magenta cores and blue rims
  (red and blue stars are wider than green after a bilinear debayer, so they gained more). The work is on the signal above the background
  median plus a pedestal of 5 background spreads, which keeps the noise below the median (a clip at the background flattened it, and
  doubled sharpening in `freestar-stack` was a wiring slip, also fixed: the switch is on `LiveStack`). Seven iterations, not ten, match
  stock's per-plane star widths. Missing (NaN) pixels are left as they are.
- It runs at the end of `LiveStack::finish_with`, after the gradient step, so the live preview, the saved stack and `finish` all get it.
  `freestar-stack` runs it too, unless given `--no-sharpen`.
- Tests first: a point source narrows, its flux is kept to 1%, a flat plane stays flat, NaN pixels stay NaN, a tiny image does not panic.
- Check on the unit: the Double Cluster stack's star width, the time it takes, then the side-by-side to the owner before a release.
