//! Reads every S-57 file found under `testdata/enc/` at the repository root.
//!
//! Chart data is not committed (see docs/test-data.md), so this test does
//! nothing on a clean checkout and in CI. On a developer machine with NOAA
//! ENCs downloaded, it checks that every base cell and update file reads.

use std::path::{Path, PathBuf};

fn s57_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            s57_files(&p, out);
        } else if p
            .file_stem()
            .is_some_and(|s| s.eq_ignore_ascii_case("CATALOG"))
        {
            // CATALOG.031 is the exchange set catalogue, read by the chart store.
        } else if p
            .extension()
            .and_then(|x| x.to_str())
            .is_some_and(|x| x.len() == 3 && x.bytes().all(|b| b.is_ascii_digit()))
        {
            out.push(p);
        }
    }
}

#[test]
fn req_chart_001_every_local_chart_reads() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/enc");
    let mut files = Vec::new();
    s57_files(&root, &mut files);
    files.sort();
    let mut failures = Vec::new();
    for f in &files {
        match std::fs::read(f) {
            Ok(bytes) => {
                if let Err(e) = recdis_s57::s57::read_cell(&bytes) {
                    failures.push(format!("{}: {e}", f.display()));
                }
            }
            Err(e) => failures.push(format!("{}: {e}", f.display())),
        }
    }
    eprintln!(
        "read {} local S-57 files, {} failed",
        files.len(),
        failures.len()
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
