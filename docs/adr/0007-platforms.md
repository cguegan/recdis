# 0007. macOS, Linux and Windows as first-class platforms

Date: 2026-11-30 · Status: Accepted (decided by the project owner)

## Context
Recdis is used for passage planning ashore and route monitoring on board, on
whatever computer the user has.

## Decision
macOS, Linux and Windows are all supported for both route monitoring and
passage planning. CI builds and tests all three on every change. A future
approved build will pick one hardware platform with a partner.

## Consequences
- No platform-only dependencies in layers 0 to 3.
- Serial and network code is tested on all three systems.
