//! Sensor input: IEC 61162 (NMEA 0183, -450) and Signal K, integrity
//! checks and voyage log.
//!
//! Phase 1 holds the sentence layer that the simulator and the later
//! inputs share:
//! - [`nmea`]: checksums, building and parsing NMEA 0183 sentences.
//! - [`ais`]: AIS payload armour and class A position reports.
//! - [`fix`]: own ship (position, COG, SOG, heading, depth), AIS targets
//!   and integrity checks.
//! - [`net`]: NMEA lines from UDP and TCP.

pub mod ais;
pub mod fix;
pub mod net;
pub mod nmea;
