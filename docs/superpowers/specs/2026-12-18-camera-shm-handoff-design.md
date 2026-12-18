# Camera frame hand-off in shared memory

Date: 2026-12-18. Status: implemented in release 637 (see `docs/validation/hardware-encoder-on-unit.md`).

## Why

The scenery stream at 1x ran at 16.7 pictures a second against stock's 30. With the colour stage in NEON and camerad's copy sped up, the
four cores were still full, with 39.5% of the time in the kernel: each 4 MB frame went through the camerad to viewd socket (copied in, copied
out, a fresh 4 MB buffer on each side faulting in). Shared memory removes those copies.

## Design

- A stream request may carry `"shm": true`. The service then creates a file in tmpfs (`/dev/shm`, override `FREESTAR_SHM_DIR`) of 4 places
  (`shm::SLOTS`), one frame each, and names it in the header as `"shm": {"path": ..., "slots": 4}`. Without the flag, or if the file cannot be
  made, the header has no `shm` and the frames go through the socket exactly as before (older clients, captures, the star view).
- The service unpacks each frame straight from the driver's buffer into a free place (`Device::next_frame_into`), then writes the line
  `{"slot":N}` to the socket. The client maps the file read-only and the frame is a view of the place (`FrameData::Shared`), read in place.
- A place belongs to the client until its frame is dropped, which sends `{"cmd":"release","slot":N}`. While the client holds every place
  the service skips frames (`skip_frame`), so a slow client gets the newest picture and never a backlog or an overwritten frame.
- The service removes the file when the stream ends. A crash leaves one file in tmpfs, which the next boot clears.
- Only the scenery view asks (`Stream::open_shared`); the viewer thread (`client::Latest`) keeps the newest frame and a frame it drops
  gives its place back.

## Not done

- The frame is still unpacked from uncached driver memory by the CPU (31 ms of camerad's time a frame); the ISP or RGA could do it.
- Other clients (stackd, the star view) keep the socket path. They make few frames.
