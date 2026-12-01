//! Fuzz target: reading an exchange set catalogue (`CATALOG.031`) must never
//! panic or hang, whatever the bytes.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = recdis_chart::catalog::read_catalog(data);
});
