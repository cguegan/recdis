# 0008. Signal K input and an NMEA simulator in step 1

Date: 2026-11-30 · Status: Accepted (decided by the project owner)

## Context
Many yachts already run a Signal K server. Development of charts and own ship
should not wait for access to a boat.

## Decision
- `recdis-sensors` accepts IEC 61162-1, -2 and -450, plain NMEA over TCP/UDP,
  and Signal K deltas over WebSocket. Signal K values are tagged with their
  source, because an approved build will need IEC 61162 inputs.
- `recdis-sim` is a separate binary: scenario files drive own ship and AIS
  targets, output goes out as NMEA 0183, IEC 61162-450 and Signal K, and faults
  can be injected. First version in Phase 1.

## Consequences
- Every sensor input path can be tested without hardware.
- Each injected fault has an expected alert, which becomes a Phase 3 test.
