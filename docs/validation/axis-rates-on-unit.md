# Per-axis rates on the unit (release 0.3.1-561, 2026-12-17)

`scope_axis_rate`, `scope_get_axis_rates` and `scope_get_status` (PR 5, merged) run on the unit through the Freestar guider on its own
port (4400, from the unit itself), indoors, with the owner's approval for the arm to move. Rates are in multiples of sidereal (1x is
15.04 arcsec/s); 40x, the rate used, is 0.167 degrees per second. Only altitude and azimuth of the mount's own frame are noted.

| Step | Result |
|---|---|
| `scope_get_axis_rates` | both axes 1x to 400x sidereal (0.0042 to 1.67 deg/s), lease 10 s |
| arm rate down while parked (altitude -89.8) | refused, 270 |
| open arm (`scope_move_to_horizon`) | altitude 2.7 |
| arm +40x for about 4 s | altitude 2.73 to 3.49 (**positive arm rate raises the altitude**: the horizon guard's sign is right) |
| arm -40x for about 4 s | altitude 3.49 to 2.73 (negative lowers it) |
| base +40x, then -40x, about 4 s each | azimuth 0 to 0.76, then back to 0 (positive base rate raises the azimuth) |
| a base rate running, then `scope_goto` and `scope_park` | both refused, 207; `scope_abort_slew` ends the rate |
| a rate not renewed | stopped after 10 s, `stopped: "lapsed"`, rates 0 |
| the owner connection closed with a rate running | stopped within 2.5 s, `stopped: "client closed"` |
| arm driven down from 2.7 with the rate renewed | stopped by the guard at altitude -0.08 after 18.5 s, `stopped: "below horizon"`; a further downward rate refused, 270 |
| end | `scope_park`; the arm at altitude -89.8 |

Not seen: the Sun guard (host-tested, with the clock fixed; the unit was indoors and the check passed at every start), and EQ mode,
where the altitude guard does not apply. The same release also counts a rate as running before its commands go out (a host test with a
held send), so a goto beginning during the send is refused.
