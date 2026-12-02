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

## Checking a region against GDAL

The Phase 1 gate is that every cell of one NOAA region reads exactly as GDAL
reads it. With GDAL installed (`ogrinfo` on the PATH), run:

```sh
cargo run --release -p recdis-tools -- gdal-compare testdata/enc/ENC_ROOT
```

It applies every cell's updates and compares each feature's record version,
attributes and geometry (kind, parts, points, area) with `ogrinfo`. It exits
with an error if anything differs; `--verbose` lists every difference. GDAL
drops two things that Recdis keeps, and these are normalised before the
comparison: unknown (empty) values, and empty positions in lists such as
`NATQUA`. Cells cancelled by their producer are skipped, because Recdis
refuses them and GDAL still reads them.

Result on 2026-12-01, NOAA Florida state package with GDAL 3.8: 697 cells and
398,964 features compared, no differences, 10 cancelled cells skipped. CI
runs the same check on the committed sample cell.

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

## S-64 loading tests

The S-64 unencrypted test data set (edition 3.0.2) checks how an ECDIS
loads base cells, updates, new editions, re-issues and cancellations. With
the data unzipped anywhere outside git (for example `s64/` next to the
repository, which is ignored), run:

```sh
cargo build --release -p recdis-tools
scripts/s64-loading.sh path/to/S-64_e3.0.2_ENC_Unencrypted_TDS
```

Each test starts from an empty chart library, installs the 2.1.1 base cells
and imports the test's exchange sets in order with `recdis-tools import`. It
prints what became of every file. Results on 2026-12-02:

| Test | Recdis |
| --- | --- |
| 2.1.1 Power up | 6 cells installed |
| 2.1.5 Corrupt data | GB5X01NE refused: CRC does not match the catalogue |
| 2.2.1 Corrupt update | 001 applied; 002 refused (CRC); 003 to 005 refused as out of sequence |
| 2.2.2 Loading of updates | 001 to 005 applied |
| 2.2.3 Invalid sequence | 004 refused before 003 (out of sequence). In this set 003 and 004 carry each other's contents (compared with 2.2.2), so after 003 the set's 004 does not apply and is refused |
| 2.2.4 / 2.2.5 New edition | Edition 2 replaces edition 1; the old edition 1 update is refused; the edition 2 update 001 is applied |
| 2.2.6 Re-issue | The re-issue (edition 1 with updates to 003) replaces the cell; 001 is reported as already applied; 004 applies on top |
| 2.2.7 Cancellation | GB4X0000 cancelled and removed |

The display tests (sections 3 to 7) all open, and `recdis-tools coverage`
finds a look-up entry for every feature in them (and in the NOAA Florida
set). New objects (NEWOBJ) draw their own SYMINS symbology.

## S-64 encrypted (S-63) tests

`scripts/s64-encrypted.sh path/to/S-64_e3.0.2_ENC_Encrypted_TDS` runs each
test in a fresh library with the S-63 test hardware identifier `12345`,
installing every `PERMIT.TXT` before the cells beside or below it, and
authenticating every cell with the scheme administrator's key (`IHO.PUB`
from test 6a, or the one given as third argument: `IHO.PUB` text or an
`IHO.CRT` certificate). The `IHO.CRT` and `IHO.PUB` an exchange set carries
are checked against the installed key. Results on 2026-12-02:

| Test | Recdis |
| --- | --- |
| 2a | empty permit file: nothing installed, reported |
| 2b | a 7-character cell name: that permit refused as malformed; its cell refused for want of a permit |
| 2c | a permit whose check value fails is refused |
| 2d to 2g | permits installed; expired subscriptions reported as warnings, the cells stay usable |
| 4a, 4f (DS2) | signed under a data server certificate from another authority (`UKHO.PUB`): every cell refused, the certificate is not signed by the IHO |
| 4d (Expired) | signed under a certificate the IHO key does not vouch for: refused; 4d (Current) loads |
| 4b, 4c, 4e, 4f (DS1) | signatures valid: cells load |
| 4b, 6e (`IHO.CRT`) | self-signed IHO certificates verify and hold the installed key; 4b's ended in 2013 and is reported as expired, 6e's runs to 2033 |
| 4e (`IHO.CRT`, `IHO.PUB`) | a byte of the key is missing from both: the certificate is refused (cut short) and the text key is refused (its y does not fit p, q, g) |
| 4d, 4f (`IHO.CRT`) | certificates of other data servers (PRIMAR, UKHO) placed as `IHO.CRT`: reported as a different key and not used |
| 5a to 5e | cells whose data server certificate or cell signature does not verify are refused (13 files); the rest load |
| 5f | signatures valid: cells load |
| 6a, 6e | cells decrypt and load |
| 6b | no permit file: cells refused |
| 6c | three cells do not open with their permit keys: refused |
| 6d | two files whose decrypted CRC does not match the catalogue: refused, with the updates that depend on them |
| 7a to 7k | bases, updates and new editions handled as in the unencrypted tests; cells without a permit refused |
| 8a to 8c | multi-volume and media sets load |

A supplier may move a cell to a new key with a new permit. Recdis keeps the
older permits, so cells installed under an earlier key still open.

## S-64 accuracy tests (section 4.6)

`scripts/s64-accuracy.sh path/to/S-64_e3.0.2_ENC_Unencrypted_TDS` converts
the two test documents to text (LibreOffice) and runs
`recdis-tools accuracy`, which computes every published point with
`recdis-route` and prints the largest difference per set. Results on
2026-12-02:

| Document | Sets with points | Largest difference |
| --- | --- | --- |
| Rhumb lines | 2, 3, 6, 7, 10, 11 (21 points each) | 0.116 m |
| Geodesics | 2 to 4, 7, 8, 12 to 14 (21 points), circles 6, 11, 16 (25 points) | 0.218 m |

The points are published to 0.0001' (0.19 m of latitude), so the
differences are at the rounding of the published figures. Sets along a
parallel, a meridian or the equator list no points; unit tests cover those
cases (a rhumb line along a meridian equals the geodesic, along the equator
it is a·Δλ).
