# The JPEG beside a stack: ZWO's stretch, measured (2026-12-24)

OBSERVED on a workstation, on six of stock's own stacks from an S50 (not the maintainer's unit) and the JPEGs stock wrote beside
them: NGC 2264 (580 frames), M 42 (34), M 44 (22), M 81 (310), M 51 (361), M 106 (128). The JPEG is what the app shows. The files
stay outside git; only numbers are recorded.

## What ZWO's curve is

Each JPEG was compared with its FITS pixel by pixel (same size, same orientation: correlation 0.82 as is, under 0.14 flipped any
way), per color plane: the JPEG level against the counts above that plane's sky. A midtone transfer function
`(m - 1) t / ((2m - 1) t - m)` with a black point under the sky fits every plane to 0.5 to 3.9 levels of 255.

| stack | sky spread (red, green, blue), counts | black under the sky, counts (red, green, blue) | in green's spreads | half grey above black, counts | JPEG sky level |
|---|---|---|---|---|---|
| NGC 2264 | 4.4, 3.0, 3.0 | 8.2, 9.2, 7.8 | 2.7, 3.1, 2.6 | 50, 49, 49 | 35, 39, 34 |
| M 42 | 28.2, 17.8, 20.8 | 41.1, 51.7, 49.9 | 2.3, 2.9, 2.8 | 260, 300, 305 | 36, 38, 37 |
| M 44 | 41.5, 29.7, 35.6 | 83.6, 81.4, 81.0 | 2.8, 2.7, 2.7 | 472, 466, 468 | 38, 38, 38 |
| M 81 | 17.8, 16.3, 22.2 | 41.8, 45.3, 47.2 | 2.6, 2.8, 2.9 | 238, 247, 257 | 38, 39, 39 |
| M 51 | 25.2, 19.3, 20.8 | 50.1, 55.0, 64.4 | 2.6, 2.9, 3.3 | 289, 292, 306 | 38, 40, 41 |
| M 106 | 22.2, 17.8, 20.8 | 49.2, 54.0, 63.9 | 2.8, 3.0, 3.6 | 279, 276, 294 | 37, 39, 39 |

So within a picture the three planes share one curve, in counts above each plane's own sky: the same black offset (about 2.9 of
the green plane's spread; in red's own spread it would be 1.5 to 2.4, so it is not per plane) and the same half-grey point, 5 to
6 times the black offset, which is what puts the sky at 15% (37 to 41 of 255). The white end is poorly fixed by the data (the
fitted white runs from 1200 to 43000 counts) and matters little: everything above about a thousand counts is near white.

The stock imager's `stack` settings read `brightness`, `contrast` and `saturation` 0 on this unit today; what they were when
these stacks were made is not known.

## What ours did, and does now

The second version of `imaging::stretch` gave each plane its own curve: black 4 of that plane's own spreads under its sky, white
at that plane's 99.999th percentile, the sky at 10%. The red plane of a stack is the noisiest (it is scaled up the most), so its
curve was the flattest. NGC 2264, our stack (the build of PR 14) through each stretch, against stock's JPEG:

| | JPEG sky (red, green, blue) | mean level | what is seen |
|---|---|---|---|
| stock's JPEG | 35, 39, 34 | 37 | red nebula, white stars, a green cast down one side |
| ours, second version | 25, 26, 26 | 27 | darker; stars and nebula green; the nebula barely there |
| ours, third version | 35, 39, 39 | 40 | red nebula, white stars, a neutral sky |
| stock's FITS through the third version | 39, 40, 38 | 40 | as stock's JPEG |

The third version is one curve for the three planes: black 2.9 of green's spread under each plane's sky, white the highest of
the planes' 99.999th percentiles above its sky, the sky at 15%. M 42 through it: sky 37, 38, 37 against stock's 36, 38, 37.

## Not known

- The second version was fitted on 14 stacks of another unit with the sky at 10%, and checked on 12 more (4.6 levels from ZWO's,
  the sky within two). Here ZWO's sky is at 15% on all six. The two sets disagree; a firmware or a setting may be why. The third
  version was not run on those stacks.
- Sub-frames and single-plane pictures take the same curve from their one plane; no ZWO JPEG of a sub-frame was compared.
- The JPEG is made from the stack file, which holds whole counts; a faint nebula a few counts above the sky has that many levels.
