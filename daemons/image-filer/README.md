# freestar-image-filer

Freestar's open replacement for the stock imager's album/file socket on **TCP 4801**: the thumbnails, JPEG
conversions, file downloads and log bundles the phone app fetches from the album.

Design: `docs/superpowers/specs/2026-12-07-image-filer-daemon-design.md`; plan:
`docs/superpowers/plans/2026-12-07-image-filer-daemon.md`; the stock replies it follows:
`docs/validation/image-filer-reference.md`.

Status: under construction (Task 1 of 7: the protocol layer).

## Credits

This software is based in part on the work of the Independent JPEG Group (through the `jpeg-encoder`
crate, licence `(MIT OR Apache-2.0) AND IJG`; its licence files are in `vendor/jpeg-encoder/`).
