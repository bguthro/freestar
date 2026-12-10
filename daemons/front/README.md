# freestar-front

Freestar's front for the stock imager's control port, **TCP 4700**. On a Freestar boot the stock imager requires outside
clients to complete the signed handshake (`get_verify_str`, `verify_client`), take a `key_envelope` and then send
`rpc1:` encrypted records (observed on the unit; see the design's evidence section). The front takes that seam over
without changing what a client sees: it answers the handshake and the `rpc1` encryption itself, keeps one encrypted
session per client, and relays plain JSON to the stock imager on `127.0.0.1:4700` (loopback connections are treated as
verified), one loopback connection per client. Later imager stages take over method groups by answering them in the
front instead of forwarding them.

Design: `docs/superpowers/specs/2026-12-10-front-daemon-design.md`. The handshake, key envelope and `rpc1` records
live in the shared crate `daemons/seestar-crypto`.

Status: built and host-tested (unit tests, loopback tests, the seestar_alp interop test
`tools/tests/test_front_interop.py`); not yet run on the unit.

## How it sits in front of 4700

`freestar-front` listens on **TCP 4705** on all interfaces. While it runs, an iptables-legacy rule redirects TCP 4700
arriving on any interface other than `lo` to 4705:

    iptables-legacy -t nat -A PREROUTING ! -i lo -p tcp --dport 4700 -j REDIRECT --to-ports 4705

`freestar-front.service` adds the rule after the daemon reports ready (`ExecStartPost=+/usr/lib/freestar/front-redirect.sh add`)
and removes every copy of it after any stop, crash or failed start (`ExecStopPost=+/usr/lib/freestar/front-redirect.sh del`),
so the rule never outlives the daemon. Loopback traffic does not pass PREROUTING, so `127.0.0.1:4700` is always the stock
imager itself (the front and Freestar's own daemons use it).

Direct outside access to 4705 is left open on purpose: a client that connects to 4705 gets exactly what it gets on 4700
through the redirect (the same handshake, the same cap), so blocking it would protect nothing (design open item 1).

Per client: the handshake is answered locally; before it completes only `test_connection` is forwarded. After it,
`rpc1:` records are decrypted and forwarded, and the plaintext methods the spec allows (R34) are forwarded as they are;
any other plaintext, a bad record or a replay closes the connection. Once verified, replies and events from the imager
go back encrypted, except replies to plaintext requests. Before verification a client gets the `test_connection` reply
and the imager's events in plaintext (spec events/envelope.md R13: an admitted connection still receives broadcasts),
but not the imager's `Version` greeting, which describes the front's own loopback connection, nor any other reply. A
client that sends no bytes for 15 s is closed, verified or not (spec R40, R41: the front's loopback connection to the
imager is internal and never idles out, so nothing else would free a vanished client's slot). At most `max_clients`
clients are served at once; one more gets the stock `Exceed the maximum number of connections` Alert and is closed.
Request and reply bodies, keys and session values are never logged.

## Config

`/home/pi/freestar/front.json` (another path with `--config <path>`). A missing file means the defaults; a bad member
keeps its default, with one log line.

| Member | Default | Meaning |
|---|---|---|
| `listen_port` | `4705` | the TCP port the front listens on; always 4705, the port the redirect targets: any other value is logged once and ignored |
| `upstream` | `"127.0.0.1:4700"` | the stock imager it relays to (`ip:port`) |
| `public_key` | none | absolute path of the PEM RSA public key clients' signatures are checked against (the same file the guider's `public_key` names) |
| `max_clients` | `2` | clients served at once, 1 to 8 |

Without a readable `public_key` the front refuses to start (fail closed): it exits before reporting ready, the redirect
is never added, and 4700 stays direct to the stock imager. Keys and `front.json` are never committed; the only PEM files
in the repository are the throwaway test keys.

The unit starts only if `/home/pi/freestar/front.json` exists (`ConditionPathExists`), so a fresh image leaves it
inactive and 4700 direct. After creating `front.json` (with `public_key`), run `sudo systemctl start freestar-front`
or reboot.

## Rollback

    sudo systemctl stop freestar-front

stops the front and removes the redirect, so outside clients reach the stock imager on 4700 directly again.
`systemctl disable freestar-front` keeps it off across boots.

## Building

`os/build.sh` cross-builds it for armhf (`--locked`, from the crates `Cargo.lock` pins), installs it as
`/usr/lib/freestar/freestar-front` and enables `freestar-front.service`. On the host: `cargo test`.
