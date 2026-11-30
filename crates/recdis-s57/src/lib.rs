//! ISO 8211 and S-57 ENC reader for Recdis.
//!
//! Phase 0 holds only the ISO 8211 record leader and directory parser, so the
//! fuzzing pipeline has a real target from day one. Phase 1 adds field
//! decoding, S-57 records, updates and topology.

pub mod iso8211;
