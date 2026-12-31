# What the mount does with a small move (2026-12-31, indoors, mount firmware 2.3.9)

Task 1 of `../superpowers/plans/2026-12-31-alpaca-stage1.md`. Raw commands on port 4030, readings `:GZ#` `:GA#` `:GR#` `:GD#` before and
after, the tracking drift taken off. Both modes were set by software with the scope on a level tripod, so this is what the motors are told to
do, not what the sky sees. "x" is multiples of sidereal; 10 s at 1x is 150". Every figure repeated in a second run.

## Answers

1. **`:Rg` / `:Mg` (guide pulse): nothing moves.** Not usable.
2. **Timed moves (`:MT`) and start/stop moves (`:Me`/`:Qe`) behave the same.**
3. **`:Qe#` / `:Qn#` stop cleanly and tracking carries on.** 4x stopped at 0.05, 0.1, 0.25 and 1 s moved 3", 6", 15", 60".
4. **The other motor can be given a new rate and started while one moves.** A second, longer move on the same motor extends it. Stopping one
   motor leaves the other.
5. **With tracking off, both motors move exactly as told**, both ways, at every rate tried.

## With tracking on, alt-az

| Rate | Base and arm |
|---|---|
| 1x, 2x, 4x | added to tracking, exactly, both ways (checked with the arm tracking too) |
| 0.5x (base) | **a west move goes east**: `e` and `w` both gave +75" over 10 s |

## With tracking on, wedge (`G`)

The arm's axis (declination, `n`/`s`) moves exactly as told. The tracking axis (right ascension, `e`/`w`) does not; in multiples of sidereal,
where 1 is tracking and `e` is its direction, the motor runs at:

| Commanded x | `e` | `w` |
|---|---|---|
| below 1 (0.5, 0.9) | x | -x |
| 1 and above (1, 1.5, 2, 2.5, 3, 4) | x - 1 | -(x + 1) |

So a 0.5x `e` move and a 0.5x `w` move both push the pointing the same way (+75" and +225" of right ascension over 10 s, not ±75"). This is
a likely cause of the one-direction dithering reported of ZWO's Alpaca server; that was not watched.

**What gives a clean pulse of g x sidereal, without reversing the motor** (measured at g = 0.5): east is `e` at `1 - g` (+75" in 10 s), west is
`e` at `2 + g` (-75" in 10 s).

## Not seen

- Alt-az where a motor tracks faster than sidereal (near the zenith).
- Anything under stars: backlash, the smallest step the optics see, gravity on a real wedge.
- Freestar's own dither and fine correction use `scope_fine_move` with these commands: deferred, D106.
