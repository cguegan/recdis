//! Opens every exchange set found under `testdata/enc/` as a chart store and
//! loads every cell.
//!
//! Chart data is not committed (see docs/test-data.md), so this test does
//! nothing on a clean checkout and in CI. With NOAA ENCs downloaded, it
//! checks that the catalogue reads, that every file's CRC matches, that all
//! updates apply, and that selection returns cells for each cell's own area.

use std::path::Path;

use recdis_chart::ChartStore;
use recdis_chart::store::StoreError;

#[test]
fn req_chart_006_every_local_exchange_set_opens_and_loads() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/enc");
    let Ok(entries) = std::fs::read_dir(&root) else {
        return;
    };
    for e in entries.flatten().filter(|e| e.path().is_dir()) {
        let (store, issues) = ChartStore::open(&e.path()).expect("store opens");
        for i in &issues {
            assert!(
                matches!(i.error, StoreError::Cancelled(_)),
                "{}: {}",
                i.cell,
                i.error
            );
        }
        let mut features = 0;
        for c in store.cells() {
            let d = store
                .load(&c.name)
                .unwrap_or_else(|e| panic!("{}: {e}", c.name));
            features += d.features.len();
            let usage = c.usage.expect("usage band from the cell name");
            assert_eq!(d.usage, Some(usage), "{}", c.name);
            // The catalogue's coverage holds every feature.
            if let Some(b) = d.bbox {
                let tol = 1e-6;
                assert!(
                    b.south >= c.bbox.south - tol
                        && b.north <= c.bbox.north + tol
                        && b.west >= c.bbox.west - tol
                        && b.east <= c.bbox.east + tol,
                    "{}: features {b:?} outside coverage {:?}",
                    c.name,
                    c.bbox
                );
            }
            // The cell is selected for its own area at its own band's scale.
            let s = store.select(c.bbox, usage.max_scale_denominator().min(10_000_000));
            assert!(s.cells.iter().any(|x| x.name == c.name), "{}", c.name);
        }
        eprintln!(
            "{}: {} cells, {} left out, {features} features",
            e.path().display(),
            store.cells().len(),
            issues.len()
        );
    }
}
