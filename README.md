# Freestar

An open-source operating system for ZWO Seestar smart telescopes — a **right-to-repair / software-freedom** project. The goal is a Seestar that answers to its owner and does everything the stock device does today, with a path to owning the full Linux stack over time.

> **Status:** private, pre-implementation. Design approved; not yet built. Will be opened publicly once it works.

## Start here

- **[Back up your scope](docs/guides/backup.md)** — do this first: a step-by-step guide, for you or your AI agent, from a stock S50 to a checked backup, a second copy, a rehearsed USB recovery, and the backup marker Freestar's installer requires.
- **[Design document](docs/superpowers/specs/2026-11-13-freestar-design.md)** — intent, goals/non-goals, validated hardware facts (S50 / Rockchip RV1126), the parity contract, the brick-safe transition and recovery model (backup/restore + the proven USB-C download-mode lifeline), and the staged roadmap.

## Principles

- **Parity first, features later** — reproduce the stock device's behavior (measured against the clean-room [`seestar-spec`](https://github.com/)) before adding anything new.
- **Clean-room** — shipped code is written from the specification and from GPL driver source, never from decompiled proprietary binaries.
- **Never brick it** — every transition is reversible, with a proven recovery path back to a known-good state.

## Not affiliated with ZWO

This project is independent and not affiliated with, endorsed by, or supported by ZWO. "Seestar" and "ZWO" are trademarks of their owners, used only to identify what is described.
