# The album's Mark button, our own

Status: approved by the owner 2026-12-31 (deep-sky objects first).

**Why.** The app's album has a Mark button that labels the objects in a picture. It sends `get_annotate_result {"file_path": "MyWorks/..."}`. Stock
answers it by running its own plot tool; Freestar is replacing stock, so it answers the method itself.

**What.** Under the hand-over the front sends the method to `freestar-stackd`. It reads the plate solution (`CRVAL`, `CRPIX`, the `CD` matrix) from the
file's header, projects the OpenNGC objects the solver already carries onto the picture, and answers in stock's shape:
`{"image_size": [w, h], "annotations": [{"type": "ngc", "names": [...], "pixelx", "pixely", "radius", "ra_dec_j2000"}], "wide_cam": false}`.
`names` is the catalog name, the common names, then the Messier number; `radius` is half the major axis in pixels. An object is listed when its center
is inside the picture. No solving, no camera, no thread. SIP distortion in a stock-written file is ignored.

**Errors** (stock's codes): no `file_path` 207 (we cache no live result); not a string 105; a path outside `MyWorks`, a missing file or a file with no
plate solution 220.

**Stars (added the same day).** From HYG (CC BY-SA 4.0, like OpenNGC): a proper name, Bayer letter or Flamsteed number, magnitude 7 or brighter,
generated into `daemons/solver/data/stars.csv`. They come first, as `{"type": "star", "name", "names", "pixelx", "pixely", "ra_dec_j2000"}`.

**Later, not now.** Constellation lines (stock gave none for any picture compared; the S50 field is narrow), the live stacking screen's button (`start_annotate`,
the `Annotate` event; not yet recorded).

**Approaches considered.** Writing SIP terms so stock labels our files (done too, but it needs stock); running stock's plot tool from our daemon
(same problem); our own projection (chosen).

**Check.** Compare our answer with stock's on the same files (its own M42 stack and our M81), then the app's album.
