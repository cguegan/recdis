//! Fuzz target: the ISO 8211 leader and directory parser must never panic.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = recdis_s57::iso8211::parse_header(data);
});
