//! Fuzz target: reading an S-57 cell must never panic, whatever the bytes.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = recdis_s57::s57::read_cell(data);
});
