# Scenery view in daylight, 2026-12-18

Release 0.3.1-600, the owner's scope outside on trees, the arm open at the horizon, the Sun out of frame. Driven through the front; only the view, photo and settings
were used (no slew, park or open from here).

## The arm state (for the record)

The owner closed the arm with the joystick in stargazing mode; the app then showed it open, and "close arm" was pressed again. The mount then said `close: true`,
altitude -89.8, not moving. The mount's park flag and the arm's real position are separate things, and a joystick move does not update the flag.

## The purple picture and the strip on the left (release 490, unreproduced)

14 cycles of start, zoom (0, 1, 2), manual exposure with exposure and gain changes (0.3 to 20 ms, gain 0 to 300), photo, stop. Each photo measured: no purple cast
(red and blue against green 0.92 to 1.00; a purple picture sits well above 1) and no strip (the left 6 % against the next 6 %: 2 to 8 on every photo, 12 on one whose
left edge was a branch, which a look confirmed). 14 of 14 clean, so still not reproduced.

## Ours against stock, the same trees minutes apart, equal size

| | ours | stock |
|---|---|---|
| mean saturation (HSV, 0 to 255) | 55 | 65 |
| luma standard deviation | 53 | 62 |
| bright (sky) pixels, mean RGB | 225 236 240 | 245 235 239 |

Stock's picture has about 17 % more saturation and contrast and a pink-magenta tint in the highlights; ours is neutral and flatter. Which is better is the owner's call;
this is the first daylight measure for the "saturation, brightness and contrast" gaps on the deferred list. Not changed.

## Two small findings

- Stock's view-state `exp_ms` was **2115.0** in daylight, exactly the value it gave indoors on 2026-12-16, while its own manual-exposure reply gave a live `isp_exp_ms` of 2.074.
  So `exp_ms` there looks like a stale initial value in microseconds, not the live exposure. Ours reports the live exposure in milliseconds. Not changed until the app is
  seen to read it.
- The zoom the app (or a test) sets stays for the next view: after a zoom-1 test the next view opened at zoom 1 (536 x 960 photos). Stock does the same through `rtsp_roi_index`.

## Seven more photos, same trees, ours and stock interleaved (8:31 to 8:35)

| | saturation | luma spread | mean R / G / B |
|---|---|---|---|
| ours (3 photos) | 56 to 57 | 50 | 77 / 75 / 72 |
| stock (3 photos) | 60 | 60 | 86 / 73 / 75 |

Taken minutes apart, the saturation gap shrank to about 5 % (the earlier 17 % was light changing between shots, not a real gap), so `SATURATION` 1.4 stays.
What does hold in both sets: stock has about 20 % more contrast (luma spread 60 against 50) and a warmer balance (red 18 % above green; ours 4 %). Neither is changed;
a contrast curve and a warmer balance are the owner's call. One frame, the first photo after the hand-over came back on, was darker (mean 64) and far more saturated (79) than the next
(mean 79, saturation 56): the exposure and balance had not settled yet. Not purple, and gone a few seconds later.
