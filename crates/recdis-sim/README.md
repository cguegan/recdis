# recdis-sim

Plays a scenario as NMEA 0183, so Recdis (or any other navigation program)
can be tested without a boat. First version, Phase 1.

```
cargo run -p recdis-sim -- crates/recdis-sim/scenarios/key-west.toml --udp 127.0.0.1:10110
cargo run -p recdis-sim -- crates/recdis-sim/scenarios/key-west.toml --tcp 0.0.0.0:10110
cargo run -p recdis-sim -- crates/recdis-sim/scenarios/key-west.toml --fast --duration 600 > out.nmea
```

Options: `--udp HOST:PORT` and `--tcp ADDR:PORT` (both repeatable),
`--stdout` (default when nothing else is given), `--fast` (no waiting
between ticks) and `--duration SECS` (default: end of the route, or forever
on a looping route). Port 10110 is the usual NMEA-over-IP port, so OpenCPN
and most chart plotters pick it up directly.

## What it sends

Each own-ship tick (`rate_hz`, default 1 per second):

| Sentence | Content |
|---|---|
| `GPGGA` | Fix: time, position, quality, 9 satellites, HDOP 0.9 |
| `GPRMC` | Time, status, position, SOG, COG, date, mode |
| `GPVTG` | COG and SOG in knots and km/h |
| `GPZDA` | Date and time |
| `HEHDT` | True heading: course plus a slow 2° yaw |
| `SDDPT` | Depth, when `depth_m` is set, with a small swell |

Each AIS target sends a class A position report (`!AIVDM`, message type 1)
every `report_s` seconds (default 10).

Own ship and targets sail their routes along rhumb lines at a constant
speed. At the end of a route that does not loop the vessel stops at the
last waypoint.

## Faults

Each fault has a `kind`, a start `at_s` and a `duration_s`, in seconds
after the start. Phase 3 alerts should fire on each of them.

| Kind | Effect |
|---|---|
| `gps_loss` | GGA, RMC, VTG and ZDA stop |
| `invalid_fix` | GGA quality 0, RMC status V, mode N |
| `position_jump` | Reported position moves `metres` north |
| `bad_checksum` | Every sentence has a wrong checksum |
| `frozen_heading` | Heading stops changing |
| `depth_loss` | DPT stops |

## Scenario file

See [`scenarios/key-west.toml`](scenarios/key-west.toml). Waypoints are
`[latitude, longitude]` in degrees. Unknown keys are refused, so a typo is
an error rather than a silently ignored setting.

## Not yet

Signal K output, IEC 61162-450 (multicast UDP with tag blocks), class B and
static AIS messages, current and leeway, and recording a real NMEA log to
play back.
