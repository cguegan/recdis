# Requirement register

Every requirement Recdis implements gets an ID here. Tests and pull requests
name the ID. Clause numbers are filled in from the current edition of each
standard when the requirement is worked on; until then the column says "to map".

Status: `planned`, `in progress`, `implemented`, `verified` (a test proves it).

| ID | Requirement (short) | Source | Clause | Phase | Status |
| --- | --- | --- | --- | --- | --- |
| REQ-CHART-001 | Read S-57 base cells (ISO 8211 encoded) | IHO S-57 Ed 3.1 | to map | 1 | in progress |
| REQ-CHART-002 | Apply S-57 update files in sequence, refuse gaps | IHO S-57 Ed 3.1 | to map | 1 | implemented |
| REQ-CHART-003 | Reject malformed input without crashing | IEC 63154 | to map | 1 | in progress |
| REQ-CHART-004 | Select cells by usage band and best scale, show overscale | IHO S-52 | to map | 1 | in progress |
| REQ-CHART-005 | Refuse encrypted cells clearly when no S-63 provider is installed | IHO S-63 | to map | 1 | implemented |
| REQ-CHART-006 | Read the exchange set catalogue and refuse files whose CRC does not match | IHO S-57 Ed 3.1 Part 3 | to map | 1 | implemented |
| REQ-DISP-001 | Portray ENC data with the S-52 Presentation Library | IHO S-52 | to map | 2 | planned |
| REQ-DISP-002 | Day, dusk and night colour tables | IHO S-52 | to map | 2 | in progress |
| REQ-DISP-003 | Safety contour, safety depth and depth shades set by the mariner | IEC 61174, IHO S-52 | to map | 2 | planned |
| REQ-DISP-004 | Display base, standard and other categories | IEC 61174, IHO S-52 | to map | 2 | planned |
| REQ-DISP-005 | Pass the S-64 display test datasets | IHO S-64 | to map | 2 | planned |
| REQ-DISP-006 | Correct physical symbol size for the display's pixel pitch | IHO S-52 | to map | 2 | in progress |
| REQ-DISP-007 | Hide features below their minimum display scale (SCAMIN) | IHO S-52 | to map | 1 | implemented |
| REQ-SENS-001 | Accept IEC 61162-1 and -2 serial input | IEC 61162-1, -2 | to map | 3 | planned |
| REQ-SENS-002 | Accept IEC 61162-450 network input | IEC 61162-450 | to map | 3 | planned |
| REQ-SENS-003 | Accept Signal K input, tagged by source | Project decision (ADR 0008) | n/a | 3 | planned |
| REQ-SENS-004 | Alert on position loss, invalid data and datum not WGS 84 | IEC 61174 | to map | 3 | planned |
| REQ-SENS-005 | Compare two position sources and alert on discrepancy | IEC 61174 | to map | 3 | planned |
| REQ-ROUTE-001 | Plan routes with waypoints, legs and cross-track limits | IEC 61174 | to map | 4 | planned |
| REQ-ROUTE-002 | Import and export routes in RTZ format | IEC 61174 | to map | 4 | planned |
| REQ-ROUTE-003 | Check a route against the safety contour and listed areas | IEC 61174 | to map | 4 | planned |
| REQ-MON-001 | Monitor cross-track error and approach to waypoint | IEC 61174 | to map | 4 | planned |
| REQ-MON-002 | Look-ahead check for safety contour and listed areas | IEC 61174 | to map | 4 | planned |
| REQ-MON-003 | Record the voyage (track, routes, alerts, actions) | IEC 61174 | to map | 4 | planned |
| REQ-ALERT-001 | Alert priorities, categories and states as in BAM | IEC 62923-1 | to map | 3 | in progress |
| REQ-UI-001 | Display layout, sizes and colours per bridge display rules | IEC 62288 | to map | 5 | planned |
| REQ-SEC-001 | No `unsafe` code outside reviewed wrappers | IEC 63154 | to map | 0 | implemented |
| REQ-SEC-002 | Fuzz every parser of outside input | IEC 63154 | to map | 0 | in progress |
| REQ-SEC-003 | Dependency licence and advisory checks on every change | IEC 63154 | to map | 0 | implemented |
| REQ-PLAT-001 | Build and test on macOS, Linux and Windows | Project decision (ADR 0007) | n/a | 0 | implemented |
