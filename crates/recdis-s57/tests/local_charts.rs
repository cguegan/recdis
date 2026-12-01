//! Reads every S-57 cell found under `testdata/enc/` at the repository root,
//! applying its update files in sequence.
//!
//! Chart data is not committed (see docs/test-data.md), so this test does
//! nothing on a clean checkout and in CI. On a developer machine with NOAA
//! ENCs downloaded, it checks that every base cell reads, that all of its
//! updates apply, and that every feature's geometry builds.

use std::path::{Path, PathBuf};

use recdis_s57::{geometry, s57, update};

fn base_cells(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            base_cells(&p, out);
        } else if p.extension().and_then(|x| x.to_str()) == Some("000") {
            out.push(p);
        }
    }
}

enum Outcome {
    Updated(usize),
    Cancelled,
}

/// Base cell plus every update file next to it, applied in order.
fn load(base: &Path) -> Result<Outcome, String> {
    let read = |p: &Path| -> Result<s57::CellFile, String> {
        let bytes = std::fs::read(p).map_err(|e| e.to_string())?;
        s57::read_cell(&bytes).map_err(|e| e.to_string())
    };
    let mut cell = read(base)?;
    let mut n = 0;
    for i in 1..1000 {
        let p = base.with_extension(format!("{i:03}"));
        if !p.exists() {
            break;
        }
        let u = read(&p)?;
        match update::apply(&mut cell, &u) {
            Ok(()) => n += 1,
            Err(update::UpdateError::CellCancelled) => return Ok(Outcome::Cancelled),
            Err(e) => return Err(format!("{}: {e}", p.display())),
        }
    }
    for f in &cell.features {
        geometry::feature_geometry(&cell, f)
            .map_err(|e| format!("{}: feature {}: {e}", base.display(), f.rcid))?;
    }
    Ok(Outcome::Updated(n))
}

#[test]
fn req_chart_002_every_local_chart_reads_updates_and_builds() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/enc");
    let mut cells = Vec::new();
    base_cells(&root, &mut cells);
    cells.sort();
    let mut failures = Vec::new();
    let (mut updates, mut cancelled) = (0, 0);
    for c in &cells {
        match load(c) {
            Ok(Outcome::Updated(n)) => updates += n,
            Ok(Outcome::Cancelled) => cancelled += 1,
            Err(e) => failures.push(format!("{}: {e}", c.display())),
        }
    }
    eprintln!(
        "read {} local cells, applied {updates} updates, {cancelled} cells cancelled, {} failed",
        cells.len(),
        failures.len()
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
