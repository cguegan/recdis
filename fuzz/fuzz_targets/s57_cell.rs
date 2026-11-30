//! Fuzz target: reading an S-57 cell and converting it to the feature model
//! (geometry and typed attributes) must never panic or hang, whatever the
//! bytes.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(cell) = recdis_s57::s57::read_cell(data) {
        let _ = recdis_s57::convert::to_dataset(&cell);
    }
});
