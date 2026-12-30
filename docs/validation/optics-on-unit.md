# The filter wheel and focuser under `freestar-optics`: seen on the unit

## Stock without the focuser (2026-12-29, release 0.4.0-2, indoors, hand-over on)

The design's first question (`superpowers/specs/2026-12-29-optics-design.md`): a changed `stock-world.sh` that also leaves `/dev/eaf-misc`
out of the stock world was run through a runtime unit override (gone at a reboot, and removed afterwards).

- The stock world started; `test_connection` answered and the imager was still up after a minute.
- `get_focuser_position` answered 318 `device not connected`; `get_device_state`'s `focuser` was `{"state": "close"}`.
- The wheel read 1. The camera, stack, view and front daemons stayed active.
- Restored: the focuser read 1563 again, stock's own answer and `eaf.xml`.
