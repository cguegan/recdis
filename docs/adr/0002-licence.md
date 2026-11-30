# 0002. Dual licence Apache-2.0 and MIT

Date: 2026-11-30 · Status: Accepted (decided by the project owner)

## Context
The approval path needs a closed S-63 component and commercial partners
(hardware, a legal manufacturer). A copyleft licence would complicate shipping
an approved build on the same code.

## Decision
All Recdis code is licensed `MIT OR Apache-2.0`, the Rust ecosystem default.

## Consequences
- Anyone, including a future company, may ship closed builds that include Recdis.
- Dependencies must be compatible: `cargo-deny` allows only permissive licences.
- GPL code (for example OpenCPN) may be read for reference but not copied in.
