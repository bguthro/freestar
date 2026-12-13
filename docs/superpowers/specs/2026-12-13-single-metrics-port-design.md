# Single metrics port: design

Date: 2026-12-13. Approved by the owner in conversation. Builds on [`2026-12-13-battery-metrics-design.md`](2026-12-13-battery-metrics-design.md).

## Why

Metrics are on three ports (stackd 9477, camerad 9478, system 9479): one Prometheus target each, three ports to open on the LAN, and a target that reads `up = 0`
whenever imaging is off. `freestar-system` always runs under a Freestar boot, so it can be the one endpoint.

## Goal

With `freestar-system --metrics ADDR`, one `GET /metrics` returns the system's own series plus whatever `freestar-stackd` and `freestar-camerad` serve on loopback.
Prometheus scrapes one target (port 9479); the imaging daemons are given `--metrics 127.0.0.1:9477` and `127.0.0.1:9478` and are not reachable from the LAN.

## Behaviour

- Each source is fetched with a plain HTTP/1.0 `GET /metrics` on loopback, one after another, with a 500 ms limit each. A source that is down or slow is left out of
  that scrape. It never fails or noticeably delays the response (refused loopback connections return at once).
- Every sample gets a `daemon` label first (`system`, `stackd`, `camerad`), so the same metric from two daemons does not clash
  (`freestar_soc_temperature_celsius` is exported by both stackd and camerad).
- The merged text has one `# HELP` and one `# TYPE` per metric name, with all that name's samples under it, which the exposition format requires.
- Sources default to `stackd=127.0.0.1:9477` and `camerad=127.0.0.1:9478`; `--source NAME=ADDR` (repeatable) replaces the defaults, and only loopback addresses are accepted.

## Anti-goals

- No change to the series names, so the dashboard's queries are unchanged (a `daemon` label is added, not required).
- No port opens unless `--metrics` is given. The imaging daemons' flags and behaviour are unchanged: only the documented address moves to loopback.
- No retry, cache or background thread for the sources: the scrape fetches them when asked.

## Approaches considered

- Keep three ports: works, but more LAN surface and an always-down target. Rejected by the owner.
- A shared file or socket the daemons write into: new moving parts, and stale values when a daemon dies. Rejected; fetching on scrape shows a dead daemon as absent.
