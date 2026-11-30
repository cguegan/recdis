//! Reads a small synthetic exchange set catalogue (built from the record
//! layout of a NOAA `CATALOG.031`, with made-up cell names).

use recdis_chart::catalog::read_catalog;

#[test]
fn req_chart_006_catalogue_entries_read() {
    let bytes = include_bytes!("data/CATALOG.031");
    let entries = read_catalog(bytes).expect("reads");
    assert_eq!(entries.len(), 4);
    assert_eq!(entries[0].file, "CATALOG.031");
    assert!(!entries[0].is_cell());
    let cells: Vec<_> = entries.iter().filter(|e| e.is_cell()).collect();
    assert_eq!(cells.len(), 2);
    let c = cells[0];
    assert_eq!(c.file, "XX5TST01/XX5TST01.000");
    assert_eq!(c.implementation, "BIN");
    assert_eq!(c.volume, "V01X01");
    assert!(c.crc.is_some());
    let b = c.bbox.expect("coverage");
    assert!((b.south - 17.791_497).abs() < 1e-9 && (b.west + 98.0).abs() < 1e-9);
    assert!(b.north > b.south && b.east > b.west);
    assert!(entries.iter().any(|e| e.implementation == "TXT"));
}

#[test]
fn req_chart_003_truncated_catalogue_is_an_error() {
    let bytes = include_bytes!("data/CATALOG.031");
    for n in [0, 10, 100, 300, bytes.len() - 1] {
        assert!(read_catalog(&bytes[..n]).is_err(), "length {n}");
    }
}
