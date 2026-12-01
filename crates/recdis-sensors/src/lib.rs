//! Sensor input: IEC 61162 (NMEA 0183, -450) and Signal K, integrity
//! checks and voyage log.
//!
//! Phase 1 holds the sentence layer that the simulator and the later
//! inputs share:
//! - [`nmea`]: checksums, building and parsing NMEA 0183 sentences.
//! - [`ais`]: AIS payload armour and class A position reports.

pub mod ais;
pub mod nmea;
