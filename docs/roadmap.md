# Roadmap

Step 1 builds an open source ECS. Months are counted from the project start
and assume part-time work; they are estimates.

| Phase | Months | Delivers | Gate |
| --- | --- | --- | --- |
| 0. Foundations | 0 to 2 | Workspace, licence, CI with fuzzing and `cargo-deny`, requirement register, test data plan, ADRs | CI green on macOS, Linux and Windows |
| 1. Chart engine | 2 to 8 | ISO 8211 and S-57 reader with updates, feature model, chart store cache, plain wgpu view, first NMEA simulator | All NOAA ENCs of one region load and match GDAL; fuzzer clean for 2 hours on each target |
| 2. S-52 portrayal | 6 to 14 | Presentation Library import, conditional symbology, palettes, display categories, S-64 harness | All S-64 display tests pass by self-assessment |
| 3. Sensors and own ship | 10 to 16 | IEC 61162 and Signal K input, simulator fault scenarios, own ship, AIS targets, sensor integrity, alert manager | A recorded passage replays clean; each injected fault raises the right alert |
| 4. Routes and monitoring | 14 to 22 | Route editor, RTZ, route check, monitoring, voyage record | Route-related IEC 61174 tests in the internal plan pass |
| 5. Hardening, ECS 1.0 | 20 to 26 | IEC 62288 review, cyber basics, signed reproducible release, manual | Three months of sea trials as a backup, no open safety issues |

After 1.0 (approval track): S-101 reader and portrayal, closed S-63 provider,
BAM interface to a central alert system, ISO 9001 quality system, hardware partner.
