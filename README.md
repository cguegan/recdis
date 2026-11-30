# Recdis

Recdis is an open source Electronic Chart System (ECS) written in Rust. It reads
IHO S-57 ENCs, draws them to IHO S-52, takes IEC 61162 (NMEA) and Signal K
sensor input, and plans and monitors routes on macOS, Linux and Windows.

> **Not for primary navigation.** Recdis is an ECS, not a type-approved ECDIS.
> Use it for passage planning and as a backup only, alongside approved
> equipment and official charts.

The design keeps a later type approval (IEC 61174) open: navigation logic lives
in crates with no UI or GPU code, S-52 portrayal is driven by the IHO
Presentation Library files, alerts follow IEC 62923 (BAM), and S-63 decryption
plugs in as a separate closed provider behind an open interface.

## Status

Phase 0 (foundations). Nothing here displays a chart yet. See the
[roadmap](docs/roadmap.md).

## Workspace

| Layer | Crates |
| --- | --- |
| 4. Applications | `recdis-app`, `recdis-tools`, `recdis-sim` |
| 3. Drawing | `recdis-render`, `recdis-ui-spec` |
| 2. Core logic (no UI, no GPU) | `recdis-portrayal`, `recdis-route`, `recdis-monitor`, `recdis-alerts` |
| 1. Data services | `recdis-chart`, `recdis-sensors` |
| 0. Readers and model | `recdis-model`, `recdis-s57`, `recdis-s101`, `recdis-protection` |

A crate may depend only on crates in its own or a lower layer.
`cargo xtask layers` checks this, and CI runs it on every change.

## Build

```sh
cargo build --workspace
cargo test --workspace
cargo xtask layers
```

The toolchain is pinned in `rust-toolchain.toml`.

## Documents

- [Architecture decision records](docs/adr/)
- [Requirement register](docs/requirements/register.md)
- [Test data](docs/test-data.md)
- [Contributing](CONTRIBUTING.md)

## Licence

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or
[MIT licence](LICENSE-MIT) at your option. Unless you state otherwise, any
contribution you submit for inclusion is dual licensed as above, without
additional terms or conditions.
