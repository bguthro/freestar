# freestar-system

Freestar's answers to the stock imager's system methods. `freestar-front` sends it the methods the stage 1
classification gives to Freestar, on **loopback TCP 4706**. Everything else stays with the stock imager.

- Design: `docs/superpowers/specs/2026-12-10-system-methods-design.md`.
- Plan: `docs/superpowers/plans/2026-12-10-system-methods.md`.
- Classification and its schema: `classification.json` and `docs/validation/system-classification.md`.

Status: the core is built and host-tested (Task 3). No method handlers are registered yet, so every `answer` and
`write_through` method replies 103 `not built`. It has not been run on the unit.

## Wire

The daemon speaks the stock line protocol, as the guider writes it (`daemons/guider/src/protocol.rs`):
- Each line is plain JSON and ends in CRLF.
- A reply has the members `jsonrpc`, `Timestamp`, `method`, `result` or `error`, `code`, `id`, in that order. The `id` is
  echoed exactly, as the same JSON value.
- A batch (a JSON array) gets one line holding an array of element replies, in order.
- An event has `Event`, then `Timestamp`, then its members.

The daemon sends nothing on connect. Each connection has one reader that answers its requests one at a time, in order.
Events from `Broadcaster::send` go to every connection, under the same writer lock as replies.

## Dispatch

The classification decides each method's reply:

| disposition | reply |
|---|---|
| `answer`, `write_through` | the registered handler (`register(name, Box<dyn Handler>)`). Without one, 103 `not built` |
| `refuse` | the classification's stock refusal: the first non-zero code in `reply.codes`, with its `reply.errors` text (210 `not supported` today) |
| `stock`, `front`, or not listed | the top-level `errors["103"]`: 103 `method not found`, as stock answers a name in no table. The front never sends these, so the first one is logged once |

## Start-up

1. **Arguments.** Anything other than a loopback `--listen` or `--stock` address makes it exit 2.
2. **Classification.** It reads the classification. If the file is missing, is not valid JSON, has a `version` other than 1,
   or has a malformed entry, it logs one line and exits 1. The front then routes everything to stock.
3. **Bind.** It binds `127.0.0.1:4706`. It retries for 20 s if the port is still held.
4. **Seed.** It reads each `write_through` method's values from stock (`127.0.0.1:4700`, plain JSON lines) through that
   method's `seed_getter`. It keeps only the `owned_members`, so today `set_setting` is seeded from `get_setting`, keeping
   `lang` and `beep_volume`.
   - If stock is not up, it retries, waiting 1 s at first and doubling the wait up to 10 s, for as long as it takes. It
     never exits because stock is down.
   - An owned member that stock does not report keeps its stored value, and the daemon logs this once.
   - While it is seeding, every connection is accepted and closed at once, unanswered. The front treats that as
     `freestar-system` lost, and serves that client from stock.
5. **Ready.** After seeding, it serves requests and sends `READY=1` (sd_notify, `daemons/sdnotify`).

READY waits on stock, so the unit must not be ordered before the stock imager. It also needs a start timeout that
allows for a slow stock start (for example `TimeoutStartSec=infinity`).

## State

`/home/pi/freestar/system.json` is a JSON object of named values. A write-through method's values sit under the method's
name, for example `"set_setting": {"lang": ..., "beep_volume": ...}`. They are re-read from stock at every start, so stock
wins over the file.

Each save writes `.system.json.tmp` in the same folder (mode 0600), fsyncs it, renames it over the file, then fsyncs the
folder. A crash before the rename leaves the old file intact. A missing or malformed file loads as an empty state and
never stops the daemon.

## Logging

The daemon logs method names, codes and counts. It never logs request or reply bodies.

## Running and testing

    freestar-system [--listen 127.0.0.1:4706] [--stock 127.0.0.1:4700] \
        [--classification /usr/share/freestar/system-classification.json] [--state /home/pi/freestar/system.json]

    cargo test
    cargo clippy --all-targets -- -D warnings

`tests/blackbox.rs` runs the binary against a fake stock. It checks that the daemon:
- serves on loopback only;
- exits on a bad classification;
- sends READY only after it has seeded from a stock that starts late.

## Layout

| file | what |
|---|---|
| `src/protocol.rs` | framing, the reply, event and dispatcher-error text, the line reader |
| `src/classification.rs` | loads and checks the classification |
| `src/server.rs` | `Handler`, `Reply`, `Ctx`, `Broadcaster`, `register`, `Router`, the accept loop |
| `src/state.rs` | `State::load` and `State::save` (atomic, 0600) |
| `src/stock.rs` | `StockClient::call`, a plain JSON-lines client for stock |
| `src/seed.rs` | `seed::run`, `seed::until_seeded`, and the backoff |
| `src/main.rs` | arguments, start-up order, READY |
