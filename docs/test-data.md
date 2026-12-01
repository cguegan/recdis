# Test data

Chart data is never committed to this repository. Each developer downloads it
into `testdata/`, which is ignored by git.

| Data | Use | Where to get it | Local folder |
| --- | --- | --- | --- |
| NOAA ENCs (S-57, unencrypted, free) | Reader and renderer development, regression tests | NOAA Office of Coast Survey ENC downloads | `testdata/enc/` |
| IHO S-64 test datasets | Display and ECDIS behaviour tests (Phase 2 gate) | IHO website, S-64 publication page | `testdata/s64/` |
| IHO S-52 Presentation Library 4.0 | Look-up tables, symbols, colour tables | IHO website, S-52 publication page | `testdata/preslib/` |
| S-57 Object Catalogue | Object class and attribute mapping | IHO S-57 Appendix A (also in GDAL's `s57*.csv` files) | `crates/recdis-s57/catalogue/` (Phase 1, licence to check) |
| GDAL S-57 sample cell `1B5X02NE.000` (MIT, synthetic, 9 KB) | Committed reader tests, checked against GDAL `ogrinfo` | GDAL `autotest/ogr/data/s57/` | `crates/recdis-s57/tests/data/` (the one exception to "no chart data") |
| Synthetic `CATALOG.031` (811 bytes) | Committed catalogue reader test and fuzz seed. NOAA record layout with made-up cell names and no chart content | `crates/recdis-chart/tests/data/`, `fuzz/seeds/catalog/` |
| Recorded passages | Sensor replay tests | Recorded with `recdis-sim` or on board | `testdata/voyages/` |

Before any of this data is redistributed (for example in CI caches or release
packages), check the publisher's licence terms. Open item for Phase 0: confirm
the current editions and terms of S-64 and the Presentation Library.

## Long fuzz runs

The Phase 1 exit test is a clean fuzz run of 2 hours on each target, the
three run side by side. CI runs each target for 60 s on every change. The
corpus folders keep what each run learns, so later runs build on earlier ones.

Run on 2026-12-01 (MacBook, 7201 s each), no crashes, timeouts or
out-of-memory:

| Target | Executions | Coverage (edges) | Corpus |
|---|---|---|---|
| `iso8211_header` | 1,691,696,820 | 149 | 68 inputs |
| `s57_cell` | 36,776,712 | 2,876 | 1,796 inputs |
| `catalog` | 289,322,007 | 1,206 | 1,226 inputs |
