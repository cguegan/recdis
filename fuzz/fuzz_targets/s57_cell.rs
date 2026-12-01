//! Fuzz target: reading an S-57 cell and building every feature's geometry
//! must never panic or hang, whatever the bytes.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(cell) = recdis_s57::s57::read_cell(data) {
        for f in &cell.features {
            let _ = recdis_s57::geometry::feature_geometry(&cell, f);
        }
    }
});
