# Our stack against stock's on the same frames: color, depth, star width (2026-12-24)

OBSERVED on sub-frames an S50 (not the maintainer's unit) saved under a heavily light-polluted sky, and stock's own stacks of
them, which lie beside them in the album. Stock saves its sub-frames with the dark applied, so no dark was given. The frames stay
outside git; only numbers are recorded. This is the D34 comparison on a second unit and sky.

## The same 580 frames, stacked on the unit

NGC 2264, 580 frames of 10 s through the LP filter, the ones in stock's `Stacked_580`. `freestar-stack` on the unit, once as it
comes (gradient removal and sharpening on) and once with both off: 580 of 580 solved and stacked both times, 21.3 minutes for the
first. Stars are measured at the same places in all three pictures (226 isolated ones); noise is the spread of 5 x 5 pixel sums
over sky with every detected object masked.

| | stock | ours, as it comes | ours, both off |
|---|---|---|---|
| star half-flux diameter, px | 2.52 | 2.45 | 3.50 |
| green plane: star flux / stock's | 1 | 1.02 | 0.97 |
| green plane: noise / stock's | 1 | 0.97 | 0.99 |
| green plane: signal to noise / stock's | 1 | 1.05 | 0.98 |
| luminance: star flux / stock's | 1 | 0.70 | 0.66 |
| luminance: signal to noise / stock's | 1 | 0.91 | 1.02 |
| star color, red / green | 1.72 | 0.81 | 0.79 |
| star color, blue / green | 1.02 | 0.75 | 0.72 |
| background, largest difference between sixteenths of the picture (red, green, blue) | 3.2%, 1.3%, 1.3% | 0.3% each | 1.3%, 1.3%, 1.1% |

In green the two stacks are the same picture: flux and noise within 3%. The luminance flux at 0.7 of stock's is color and
nothing else: stock's red is 2.2 times ours and its blue 1.4 times, at every brightness from 100 to over 10000 counts.

## What stock's color is

Stock multiplies red and blue by the ratio of the green plane's mean to theirs, over the whole picture, and adds nothing. The
ratios in the sub-frames (raw color sites, averaged over a tenth of the frames) against what stock's stack shows:

| field | green / red and green / blue, by medians | by means | stock's gain on red, on blue |
|---|---|---|---|
| NGC 2264, LP | 2.13, 1.38 | 2.12, 1.38 | 2.16, 1.43 (from its stars against ours) |
| M 44, IR-cut | 1.73, 1.37 | 1.72, 1.37 | 1.70, 1.34 (from its stars) |
| M 42, LP | 2.00, 1.37 | 1.79, 1.40 | 1.80, 1.40 (from its sky: 385, 445, 452 where the sub-frames have 214, 443, 322) |

On a star field the mean and the median are the same number and stock's sky comes out neutral. On M 42 the bright nebula, which
is redder than the sky, pulls the mean: stock's red gain is 1.80 where the sky needs 2.00, and its sky comes out short of red
(385 against 445 and 452), a blue-green cast over the whole picture. (An earlier reading here, that the nebula fills the field
and the median is not sky, was wrong: nine tenths of the M 42 frame is sky, and its color is the same in the darkest tenth of the
blocks as at the median, 2.07 and 1.38.)

We shifted the channels, which gives a neutral sky and leaves the stars at the sensor's raw color. With the gains applied to our
stack (both off), luminance flux is 0.99 of stock's, noise 0.98, signal to noise 1.00, and star color 1.70 and 1.01 against 1.72
and 1.02.

## The change

`balance_background` scales red and blue to green's median (since the review: a sky within 2 noise widths of zero is shifted, mixing
into the scale up to 6, and the scale is held to 5 with a shift making up the rest; host-tested, the figures below are from before). That is stock's color on a star field, and a neutral sky where stock's is not. Restacked with that build:

| field | star red / green: ours, stock | star blue / green: ours, stock | sky (red, green, blue): ours, stock |
|---|---|---|---|
| NGC 2264 (42 of the frames) | 1.41, 1.45 | 1.00, 1.04 | 374, 374, 374; 375, 377, 376 |
| M 44 (22 frames) | 1.36, 1.32 | 0.89, 0.86 | 2462 each; 2430, 2444, 2439 |
| M 42 (34 frames) | 1.05, 0.93 | 1.08, 1.29 | 447, 451, 450; 385, 445, 452 |

Within 4% of stock's on the star fields. On M 42 ours differs from stock's on purpose: the sky is neutral and the nebula's core
is redder (red over green 2.39 above the sky, against stock's 2.10). A build that scales by the means instead reproduces stock's
M 42 (sky 394, 451, 457; core 2.11; star color 0.92 against 0.93) with its cast; it was tried and not kept. Which of the two is
wanted is a matter of the look, and the owner's to say: the median is one word away from the mean in `balance_background`.

The gradient removal keeps M 42's nebula (core above the sky in red: 836 with it, 852 without).

Limits: a stack made with no dark keeps the sensor's pedestal in every channel, and the ratio is then nearer 1 than the sky's.
The live stack was not run with this (host tests and saved frames only).

## Sharpening and color

The sharpening step added the luminance's change to every plane alike. In a star's wings that took more out than its weakest
color had there, and that plane went under the sky: a colored ring around every star. Color in the core (inside 1.5 px) and in the
wings (3 to 6 px) of 47 bright and 23 middling stars, on the 580 frames:

| | core, red / green | wings, red / green | wings, blue / green |
|---|---|---|---|
| stock | 1.00 to 1.28 | 1.48 to 1.50 | 0.95 to 0.98 |
| ours, not sharpened | 1.05 to 1.13 | 1.38 to 1.54 | 1.17 to 1.18 |
| ours, sharpened, the old way (and shifted color) | 0.63 to 0.67 | 0.05 to 0.18 | 0.60 to 0.66 |
| ours, sharpened, color kept | 1.03 to 1.12 | 1.39 to 1.43 | 1.17 to 1.18 |

Now each plane's light above its sky is multiplied by what the deconvolution did to the luminance at that pixel (added as before
only within a few spreads of the sky, where a ratio means nothing). The wings keep the color of the unsharpened stack.

The whole stack as it now comes (color scaled, sharpening that keeps color, gradient removed), all 580 frames, on a workstation in
49 s: star half-flux diameter 2.59 px against stock's 2.52; star flux 1.05 of stock's; star color 1.72 and 0.95 against 1.72 and
1.02; signal to noise 0.89 of stock's in luminance and 1.05 in green. Unsharpened it is stock's picture in flux (0.98), noise
(0.99) and color (1.74, 1.02), with stars 3.56 px wide.

Still to be seen in the picture: a dark ring between the core and the halo of the brighter stars (the deconvolution's undershoot,
now left at the sky's level; it was there before, as part of the colored ring). The gradient removal took the faint nebula with
it; that is the next section.

## Sharpening only around light

Stock's stars are as narrow as our sharpened ones over a sky as quiet as our unsharpened one. The maintainer's earlier work rules
out the debayer, the warp and drizzle as the reason, and here one frame stacked alone has stars as wide as the 580 (3.5 to 3.7 px
against 3.65), so the stack adds no blur either. What was left is where the sharpening is applied: ours deconvolved the whole
picture, the sky's noise with it. Now a pixel takes the change only when something within 8 px of it stands 6 spreads above the
sky; the sky away from every star is left bit for bit as the stack made it.

On the 580 frames (noise is the spread of 5 x 5 sums over masked sky; stars found at 6 times each picture's own noise):

| | stock | ours, not sharpened | sharpened everywhere | sharpened around light |
|---|---|---|---|---|
| star half-flux diameter, px | 2.22 | 3.65 | 2.57 | 2.55 |
| star flux / stock's | 1 | 0.98 | 1.05 | 1.04 |
| sky noise / stock's | 1 | 0.99 | 1.20 | 0.99 |
| signal to noise / stock's | 1 | 1.00 | 0.88 | 1.05 |
| stars found | 1002 | 880 | 847 | 1049 |

(The widths in this table are of stars found in each picture itself, ranked 20th to 120th by flux; the 2.52 and 2.59 above are at
the places of stock's stars. Stock is narrower by either measure.) Star color in cores and wings is what it was before this step.

## The dark ring inside a star's halo

A real star has a faint halo wider than the sharpening's kernel reaches. The deconvolution emptied the ring it could reach and
left the halo beyond it. Median brightness above the sky by distance from the star's center, 11 middling stars on the 580 frames:

| distance, px | 0-1 | 1-2 | 2-3 | 3-4 | 4-5 | 5-6 | 6-7 | 7-8 |
|---|---|---|---|---|---|---|---|---|
| stock | 2805 | 648 | 118 | 27.9 | 9.7 | 4.7 | 3.3 | 2.2 |
| ours, not sharpened | 1110 | 800 | 289 | 82.1 | 22.7 | 10.0 | 5.4 | 3.3 |
| ours, sharpened, before | 2196 | 868 | 135 | 18.1 | 2.8 | 3.8 | 5.6 | 4.0 |
| ours, sharpened, wings kept | 2089 | 864 | 135 | 32.5 | 8.7 | 4.4 | 5.7 | 4.0 |

Before, the light fell to 2.8 at 4 to 5 px (an eighth of what was there) and rose to 5.6 beyond: the ring. Now no pixel is left
with less than four tenths of its light above the sky (stock leaves a third to four tenths there), and what that puts back is
taken off what the deconvolution added to the cores within 8 px, so the light stays what it was (since the review each
pixel put back is charged to the cores near it in proportion to their gain, so a faint star beside a bright one is not charged
for the bright one's ring; host-tested, the figures here are from before). The 21 bright stars
fall steadily (545, 145, 39, 17, 17, 13). A rise of about one count is left at 6 to 7 px on the middling ones.

The whole stack after it: star flux 1.03 of stock's, sky noise 0.99, 1021 stars found (stock 1002), half-flux diameter 2.67 px
by the per-picture measure (2.55 before the step; stock 2.22). The step costs nothing measurable: 49.6 s for the 580 frames.

## Gradient removal and the nebula

The model of the sky was the 64 px block medians themselves, joined bilinearly, with blocks that stood above their neighbors
left out. A nebula a few hundred pixels wide is not above its neighbors, so the model followed it and it was subtracted. Now the
sky is a quadratic surface fitted to the block medians, and blocks above the surface are left out of the fit.

On the 580 frames, per 64 px block, in counts (the stack's sky is 373; the pictures are whole counts, so these are coarse). The
nebula's blocks are the 108 that stand above a first fit of the unremoved stack, the sky's the other 372:

| | nebula above the sky, red | green | blue | spread of the sky's blocks, red | green | blue |
|---|---|---|---|---|---|---|
| stock | 6 | 2 | 1 | 1.91 | 0.86 | 0.81 |
| ours, no removal | 6 | 2 | 2 | 1.89 | 0.89 | 0.80 |
| ours, the old removal | 0 | 0 | 0 | 0.42 | 0.05 | 0.05 |
| ours, the new removal | 5 | 2 | 1 | 1.06 | 0.59 | 0.62 |

The old removal left no nebula at all. The new one keeps it and takes out about half of the sky's unevenness (the green cast
down one side that stock's picture and our unremoved one show). It is less flat than the old one on purpose: a sky whose
unevenness is not smooth across the picture (a local glow, a cloud's edge) is no longer followed. Seen on this one field only.

## Star width and what it costs (42 frames, measured against "both off")

| | half-flux diameter, px | signal to noise |
|---|---|---|
| bilinear debayer, no sharpening | 3.63 | 1 |
| `--debayer mhc` | 3.05 | 0.92 |
| sharpening (the default) | 2.63 | 0.84 |
| both | 2.17 | 0.73 |

Stock's stars are 2.52 px wide at a signal to noise equal to our unsharpened stack, so its width does not come from sharpening
after the fact. Where it does come from (its debayer, its resampling, a finer registration) is not known.
