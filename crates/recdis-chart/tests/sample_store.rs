//! Chart store tests on the committed GDAL sample cell.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use recdis_chart::ChartStore;
use recdis_chart::store::StoreError;
use recdis_model::{BBox, UsageBand};

fn sample() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../recdis-s57/tests/data/1B5X02NE.000")
}

/// A fresh folder holding a copy of the sample cell.
fn folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("recdis-chart-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("1B5X02NE")).expect("temp folder");
    std::fs::copy(sample(), dir.join("1B5X02NE/1B5X02NE.000")).expect("copy sample");
    dir
}

#[test]
fn req_chart_004_folder_without_catalogue_is_scanned() {
    let dir = folder("scan");
    let (store, issues) = ChartStore::open(&dir).expect("opens");
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(store.cells().len(), 1);
    let c = store.cell("1B5X02NE").expect("cell");
    assert_eq!(c.usage, Some(UsageBand::Harbour));
    assert!(c.updates.is_empty());
    // Coverage comes from the cell's geometry when there is no catalogue.
    let d = store.load("1B5X02NE").expect("loads");
    assert_eq!(Some(c.bbox), d.bbox);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn req_chart_004_selection_follows_display_scale() {
    let dir = folder("select");
    let (store, _) = ChartStore::open(&dir).expect("opens");
    let b = store.cells()[0].bbox;
    let view = BBox::new(b.south, b.west, b.north, b.east);

    // Harbour scale: the harbour cell is drawn.
    let s = store.select(view, 10_000);
    assert_eq!(s.cells.len(), 1);
    assert!(!s.finer_available);

    // General scale: the harbour cell is left out but reported.
    let s = store.select(view, 1_000_000);
    assert!(s.cells.is_empty());
    assert!(s.finer_available);

    // A view elsewhere finds nothing.
    let far = BBox::new(b.north + 1.0, b.east + 1.0, b.north + 2.0, b.east + 2.0);
    let s = store.select(far, 10_000);
    assert!(s.cells.is_empty() && !s.finer_available);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn loaded_cells_come_from_the_cache() {
    let dir = folder("cache");
    let (store, _) = ChartStore::open(&dir).expect("opens");
    let a = store.load("1B5X02NE").expect("loads");
    let b = store.load("1B5X02NE").expect("loads again");
    assert!(Arc::ptr_eq(&a, &b));
    assert!(matches!(
        store.load("NOPE"),
        Err(StoreError::UnknownCell(_))
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn req_chart_005_encrypted_cells_are_refused() {
    let dir = folder("encrypted");
    let mut bytes = std::fs::read(sample()).expect("sample");
    bytes[..8].copy_from_slice(&[0x8a, 0x13, 0xff, 0x00, 0x42, 0x99, 0x10, 0x01]);
    std::fs::write(dir.join("1B5X02NE/1B5X02NE.000"), bytes).expect("write");
    let (store, issues) = ChartStore::open(&dir).expect("opens");
    assert!(store.cells().is_empty());
    assert_eq!(issues.len(), 1);
    assert!(
        matches!(issues[0].error, StoreError::Protection { .. }),
        "{issues:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
