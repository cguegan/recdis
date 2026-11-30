# 0003. Layered Cargo workspace

Date: 2026-11-30 · Status: Accepted

## Context
Navigation logic must be testable without a window or GPU, and must be reusable
behind a different UI in a certified build.

## Decision
One workspace of small crates in five layers (0 readers and model, 1 data
services, 2 core logic, 3 drawing, 4 applications). Each crate declares
`[package.metadata.recdis] layer = N` and may depend only on crates in the same
or a lower layer. `cargo xtask layers` enforces this in CI.

## Consequences
- Core logic runs headless in tests, replays and the S-64 harness.
- Swapping the UI toolkit touches only layer 4.
