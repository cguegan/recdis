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

**Sensors** listens for NMEA 0183 on a UDP port or reads it from a TCP
server (for example a Signal K server's NMEA 0183 output on port 10110).
The own ship is drawn with its heading line, a six-minute course and speed
vector and its past track, with AIS targets around it. **Monitor** in the
route panel follows the route: active leg, cross-track distance against
the limits, distance, bearing and time to the next waypoint and to the
end, with the leg switching on arrival. The water ahead is checked against
the charts every few seconds, and off track, waypoint approach, end of
route, danger ahead and sensor faults (position lost, invalid fix,
position jump, heading or depth lost, bad checksums) go to the alert list
in the navigation panel, to silence and acknowledge. To try it with the
simulator:

```sh
cargo run --release -p recdis-app -- --route crates/recdis-sim/scenarios/key-west-departure.rtz \
    --monitor --udp 10110 --follow --safety 8 &
cargo run --release -p recdis-sim -- crates/recdis-sim/scenarios/key-west.toml --udp 127.0.0.1:10110
```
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
