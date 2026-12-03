# `<module>`: <one-line purpose>

> Clean-room specification. Written from analysis of ZWO's shipped binary
> module(s) listed under "Sources", observation of a unit, and public
> documentation. Contains no ZWO code. Implementations must be written from
> this document, public datasheets and public GPL source only.

Status: draft | reviewed. Labels: **READ**, **OBSERVED** (date), **INFERRED**,
**DOC**, **unresolved** (see [README](README.md)).

## Sources

| build | file | sha256 | `.modinfo` (version, author, description, licence) |
|---|---|---|---|
| S50, package vX.Y.Z | `iscope/others/S50/<module>.ko` | `…` | |

## Purpose and hardware

What the driver controls: which pins and peripherals, and what is attached to
them on the S50 board.

## Loading

Module name, parameters (name, type, default, meaning), load order, and how it
is loaded (`/etc/rc.local` line).

## Device-tree binding

Compatible strings; each property read (name, type, required/optional,
default, meaning); the S50's node, as observed.

## Userspace interface

### Device nodes

| node | type (misc/char) | major:minor | mode | file operations |
|---|---|---|---|---|

### ioctls

| name | number | dir | arg size | argument fields | semantics | consumer |
|---|---|---|---|---|---|---|

### sysfs and module parameters

## Behaviour

State machines, timers and periods, step or pattern generation, timing
diagrams, and the limits the original enforces.

## Errors and log messages

| message text | condition | errno returned |
|---|---|---|

## Consumers

Stock daemons that use the interface: binary, version, function, and which
calls with which arguments.

## Model variants

Other models' builds of this module (sha256 group, differences in interface
or behaviour).

## Version history

sha256 of the module across firmware versions, and what changed.

## Open questions
