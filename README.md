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

Phase 1 (chart engine). Recdis reads S-57 cells with their updates and
draws them with a plain placeholder portrayal. S-52 portrayal comes in
Phase 2. See the [roadmap](docs/roadmap.md).

## Try it

Download unencrypted ENCs (for example a NOAA state package) and unzip them.
Then run:

```sh
cargo run --release -p recdis-app
```

The app opens its chart library. Use **Charts > Import exchange set** (or
drop a folder on the window) to add ENCs: updates, new editions, re-issues
and cancellations are applied as S-64 expects, and every refused file is
listed with its reason. For encrypted ENCs (S-63), set the hardware
identifier, install the IHO key (`IHO.CRT` or `IHO.PUB`) and the permits in
**Charts > S-63 settings** first. The library lives in
`~/Library/Application Support/Recdis/Charts` on macOS (set
`RECDIS_LIBRARY` to use another folder). **Route > New route** plans a route on
the chart: click to add waypoints, drag to move them, right-click to delete;
the route panel sets each leg (rhumb line or great circle, cross-track
limits) and **Route > Save RTZ** exchanges it with other systems (IEC 61174).
**Check route** in the route panel checks every leg's corridor against the
charts: land, water shallower than the safety contour, soundings and
hazards under the safety depth, unsurveyed areas, and areas with special
conditions (restricted, caution, military, anchorage, traffic lanes, fish
farms). Findings are listed and marked on the chart; click one to go to it.
`--route FILE.rtz` opens a route at start-up.
To view a folder of ENCs without
importing it, give its path: `cargo run --release -p recdis-app -- path/to/ENC_ROOT`.

Drag to pan, and use the scroll wheel or `+` and `-` to zoom. The status bar
shows the cursor position and the display scale. On Linux the app needs the
usual desktop libraries (`libxkbcommon-x11` on X11).

From the command line, `recdis-tools route-check path/to/ENC_ROOT route.rtz
--safety 5` prints the same check.

You can also render a chart to a PNG without a window:

```sh
cargo run --release -p recdis-tools -- render path/to/ENC_ROOT \
    --centre 24.555 -81.80 --scale 20000 --safety 5 --out keywest.png
```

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
