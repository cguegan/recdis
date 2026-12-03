//! Own ship from NMEA 0183: position, course and speed over ground,
//! heading and depth, with the integrity checks an ECDIS needs (IEC 61174
//! section 11 and IEC 62065 style): position lost, invalid fix, position
//! jumps, heading lost and sentences with a bad checksum. AIS class A
//! position reports are kept as targets.
//!
//! Times are seconds on any monotonic clock the caller keeps; the sensor
//! state never reads the clock itself, so it can be tested and replayed.

use std::collections::BTreeMap;

use recdis_model::geometry::LonLat;

use crate::ais::PositionReport;
use crate::nmea::{self, ParseError};

/// A position older than this is lost, seconds.
pub const POSITION_TIMEOUT_S: f64 = 5.0;
/// A heading older than this is lost, seconds.
pub const HEADING_TIMEOUT_S: f64 = 5.0;
/// A depth older than this is lost, seconds.
pub const DEPTH_TIMEOUT_S: f64 = 10.0;
/// An AIS target not heard for this long is dropped, seconds (IEC 62388
/// keeps a lost target for six minutes).
pub const TARGET_TIMEOUT_S: f64 = 360.0;
/// A new position further than this from where course and speed put the
/// ship is a jump, metres, plus 50 m for each second since the last fix.
pub const JUMP_M: f64 = 250.0;
/// How long a position jump is reported, seconds.
const JUMP_SHOWN_S: f64 = 30.0;
/// How long bad checksums are reported after the last one, seconds.
const CHECKSUM_SHOWN_S: f64 = 10.0;

/// A value with the time it was received.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Timed<T> {
    /// The value.
    pub value: T,
    /// When it was received, seconds.
    pub at: f64,
}

/// An AIS target.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    /// The last position report.
    pub report: PositionReport,
    /// When it was received, seconds.
    pub at: f64,
}

/// Something wrong with the sensor input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Integrity {
    /// No position for [`POSITION_TIMEOUT_S`] (or never).
    PositionLost,
    /// The receiver says its fix is not valid.
    InvalidFix,
    /// The position moved further than course and speed allow.
    PositionJump,
    /// No heading for [`HEADING_TIMEOUT_S`] after one was received.
    HeadingLost,
    /// No depth for [`DEPTH_TIMEOUT_S`] after one was received.
    DepthLost,
    /// Sentences arrive with a checksum that does not match.
    BadChecksum,
}

impl Integrity {
    /// What it means, in words.
    pub fn text(self) -> &'static str {
        match self {
            Self::PositionLost => "Position lost",
            Self::InvalidFix => "Position fix not valid",
            Self::PositionJump => "Position jump",
            Self::HeadingLost => "Heading lost",
            Self::DepthLost => "Depth lost",
            Self::BadChecksum => "Sentences with bad checksums",
        }
    }
}

/// The own ship and targets as the sensors report them.
#[derive(Debug, Clone, Default)]
pub struct Sensors {
    /// Last valid position.
    pub position: Option<Timed<LonLat>>,
    /// Whether the last fix the receiver sent was valid.
    pub fix_valid: bool,
    /// Course over ground, degrees true.
    pub cog: Option<Timed<f64>>,
    /// Speed over ground, knots.
    pub sog: Option<Timed<f64>>,
    /// Heading, degrees true.
    pub heading: Option<Timed<f64>>,
    /// Depth below the transducer, metres.
    pub depth: Option<Timed<f64>>,
    /// AIS targets by MMSI.
    pub targets: BTreeMap<u32, Target>,
    /// Sentences read and refused.
    pub sentences: u64,
    /// Sentences refused for their checksum.
    pub bad_checksums: u64,
    last_bad_checksum: Option<f64>,
    last_jump: Option<f64>,
    last_fix_seen: Option<f64>,
}

impl Sensors {
    /// Reads one line. Lines that are not sentences are ignored; a bad
    /// checksum is counted and the sentence dropped.
    pub fn feed(&mut self, line: &str, now: f64) {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        let s = match nmea::parse(line) {
            Ok(s) => s,
            Err(ParseError::BadChecksum { .. }) => {
                self.bad_checksums += 1;
                self.last_bad_checksum = Some(now);
                return;
            }
            Err(_) => return,
        };
        self.sentences += 1;
        let f = |i: usize| s.fields.get(i).map_or("", String::as_str);
        let num = |i: usize| f(i).parse::<f64>().ok().filter(|v| v.is_finite());
        let pos = |lat: usize, lon: usize| {
            Some(LonLat {
                lat: nmea::parse_lat_lon(f(lat), f(lat + 1))?,
                lon: nmea::parse_lat_lon(f(lon), f(lon + 1))?,
            })
        };
        match s.kind.as_str() {
            "GGA" => {
                let valid = !matches!(f(5), "" | "0");
                self.fix(valid, pos(1, 3), now);
            }
            "RMC" => {
                // Status A, and mode (NMEA 2.3) not N (not valid).
                let valid = f(1) == "A" && f(11) != "N";
                self.fix(valid, pos(2, 4), now);
                if valid {
                    self.sog = num(6).map(|v| Timed { value: v, at: now });
                    self.cog = num(7).map(|v| Timed { value: v, at: now }).or(self.cog);
                }
            }
            "GLL" => {
                let valid = f(5) == "A" && f(6) != "N";
                self.fix(valid, pos(0, 2), now);
            }
            "VTG" => {
                if f(8) != "N" {
                    if let Some(v) = num(0) {
                        self.cog = Some(Timed { value: v, at: now });
                    }
                    if let Some(v) = num(4) {
                        self.sog = Some(Timed { value: v, at: now });
                    }
                }
            }
            "HDT" => {
                if let Some(v) = num(0) {
                    self.heading = Some(Timed {
                        value: v.rem_euclid(360.0),
                        at: now,
                    });
                }
            }
            "DPT" => {
                if let Some(v) = num(0) {
                    self.depth = Some(Timed { value: v, at: now });
                }
            }
            "DBT" => {
                if let Some(v) = num(2) {
                    self.depth = Some(Timed { value: v, at: now });
                }
            }
            "VDM" | "VDO" if s.start == '!' => {
                // Single-part class A reports only.
                if f(0) == "1"
                    && let Some(r) = PositionReport::decode(f(4))
                    && r.lat.is_some()
                    && r.lon.is_some()
                {
                    self.targets.insert(r.mmsi, Target { report: r, at: now });
                }
            }
            _ => {}
        }
    }

    fn fix(&mut self, valid: bool, pos: Option<LonLat>, now: f64) {
        // GGA and RMC both carry the fix: the first in a second decides.
        self.fix_valid = valid;
        self.last_fix_seen = Some(now);
        let Some(p) = pos.filter(|_| valid) else {
            return;
        };
        if let Some(prev) = self.position
            && now > prev.at
        {
            let dt = now - prev.at;
            let expected = match (self.cog, self.sog) {
                (Some(c), Some(s)) => dead_reckon(prev.value, c.value, s.value, dt),
                _ => prev.value,
            };
            if distance_m(expected, p) > JUMP_M + 50.0 * dt {
                self.last_jump = Some(now);
            }
        }
        self.position = Some(Timed { value: p, at: now });
    }

    /// The position if it is current and valid.
    pub fn current_position(&self, now: f64) -> Option<LonLat> {
        self.position
            .filter(|p| self.fix_valid && now - p.at <= POSITION_TIMEOUT_S)
            .map(|p| p.value)
    }

    /// What is wrong with the input now.
    pub fn integrity(&self, now: f64) -> Vec<Integrity> {
        let mut out = Vec::new();
        let seen = self
            .last_fix_seen
            .is_some_and(|t| now - t <= POSITION_TIMEOUT_S);
        if !seen {
            out.push(Integrity::PositionLost);
        } else if !self.fix_valid {
            out.push(Integrity::InvalidFix);
        }
        if self.last_jump.is_some_and(|t| now - t <= JUMP_SHOWN_S) {
            out.push(Integrity::PositionJump);
        }
        if self.heading.is_some_and(|h| now - h.at > HEADING_TIMEOUT_S) {
            out.push(Integrity::HeadingLost);
        }
        if self.depth.is_some_and(|d| now - d.at > DEPTH_TIMEOUT_S) {
            out.push(Integrity::DepthLost);
        }
        if self
            .last_bad_checksum
            .is_some_and(|t| now - t <= CHECKSUM_SHOWN_S)
        {
            out.push(Integrity::BadChecksum);
        }
        out
    }

    /// Drops targets not heard for [`TARGET_TIMEOUT_S`].
    pub fn expire(&mut self, now: f64) {
        self.targets.retain(|_, t| now - t.at <= TARGET_TIMEOUT_S);
    }
}

/// Where a ship gets from `p` on a course (degrees true) at a speed
/// (knots) in `dt` seconds, on a sphere: exact enough over seconds.
pub fn dead_reckon(p: LonLat, course: f64, speed_kn: f64, dt: f64) -> LonLat {
    let d = speed_kn * 1852.0 / 3600.0 * dt;
    let (s, c) = course.to_radians().sin_cos();
    let dlat = d * c / 111_120.0;
    let k = p.lat.to_radians().cos().max(0.01);
    LonLat {
        lat: p.lat + dlat,
        lon: p.lon + d * s / (111_120.0 * k),
    }
}

/// Distance between two positions on a sphere, metres (haversine).
pub fn distance_m(a: LonLat, b: LonLat) -> f64 {
    let (p1, p2) = (a.lat.to_radians(), b.lat.to_radians());
    let dp = p2 - p1;
    let dl = (b.lon - a.lon).to_radians();
    let h = (dp / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    2.0 * 6_371_008.8 * h.sqrt().asin()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn gga(lat: f64, lon: f64, quality: &str) -> String {
        let [la, ns] = nmea::lat_fields(lat);
        let [lo, ew] = nmea::lon_fields(lon);
        nmea::sentence(
            '$',
            "GPGGA",
            &[
                "120000.00".into(),
                la,
                ns,
                lo,
                ew,
                quality.into(),
                "09".into(),
                "0.9".into(),
                "5.0".into(),
                "M".into(),
                "-24.0".into(),
                "M".into(),
                String::new(),
                String::new(),
            ],
        )
    }

    #[test]
    fn reads_position_course_speed_heading_depth() {
        let mut s = Sensors::default();
        s.feed(&gga(24.5, -81.8, "1"), 0.0);
        s.feed(
            &nmea::sentence(
                '$',
                "GPVTG",
                &[
                    "185.0".into(),
                    "T".into(),
                    String::new(),
                    "M".into(),
                    "10.0".into(),
                    "N".into(),
                    "18.5".into(),
                    "K".into(),
                    "A".into(),
                ],
            ),
            0.0,
        );
        s.feed(
            &nmea::sentence('$', "HEHDT", &["183.5".into(), "T".into()]),
            0.0,
        );
        s.feed(
            &nmea::sentence('$', "SDDPT", &["12.3".into(), "0.0".into()]),
            0.0,
        );
        let p = s.current_position(1.0).unwrap();
        assert!((p.lat - 24.5).abs() < 1e-6 && (p.lon + 81.8).abs() < 1e-6);
        assert_eq!(s.cog.unwrap().value, 185.0);
        assert_eq!(s.sog.unwrap().value, 10.0);
        assert_eq!(s.heading.unwrap().value, 183.5);
        assert_eq!(s.depth.unwrap().value, 12.3);
        assert!(s.integrity(1.0).is_empty());
    }

    #[test]
    fn integrity_checks() {
        let mut s = Sensors::default();
        assert_eq!(s.integrity(0.0), [Integrity::PositionLost]);
        s.feed(&gga(24.5, -81.8, "1"), 0.0);
        s.feed(
            &nmea::sentence('$', "HEHDT", &["183.5".into(), "T".into()]),
            0.0,
        );
        // Invalid fix: no current position.
        s.feed(&gga(24.5, -81.8, "0"), 1.0);
        assert_eq!(s.current_position(1.0), None);
        assert!(s.integrity(1.0).contains(&Integrity::InvalidFix));
        // Lost after the timeout, heading too.
        assert!(s.integrity(7.0).contains(&Integrity::PositionLost));
        assert!(s.integrity(7.0).contains(&Integrity::HeadingLost));
        // A jump of 800 m in one second while stopped.
        let mut s = Sensors::default();
        s.feed(&gga(24.5, -81.8, "1"), 0.0);
        s.feed(&gga(24.5072, -81.8, "1"), 1.0);
        assert!(s.integrity(1.0).contains(&Integrity::PositionJump));
        assert!(!s.integrity(40.0).contains(&Integrity::PositionJump));
        // A corrupted checksum.
        let mut line = gga(24.5, -81.8, "1").trim_end().to_string();
        line.replace_range(line.len() - 2.., "00");
        s.feed(&line, 2.0);
        assert_eq!(s.bad_checksums, 1);
        assert!(s.integrity(3.0).contains(&Integrity::BadChecksum));
    }

    /// Moving at 10 knots is not a jump.
    #[test]
    fn steady_motion_is_not_a_jump() {
        let mut s = Sensors::default();
        let mut p = LonLat {
            lat: 24.5,
            lon: -81.8,
        };
        for t in 0..20 {
            let t = f64::from(t);
            s.feed(&gga(p.lat, p.lon, "1"), t);
            s.feed(
                &nmea::sentence(
                    '$',
                    "GPVTG",
                    &[
                        "90.0".into(),
                        "T".into(),
                        String::new(),
                        "M".into(),
                        "10.0".into(),
                        "N".into(),
                        "18.5".into(),
                        "K".into(),
                        "A".into(),
                    ],
                ),
                t,
            );
            p = dead_reckon(p, 90.0, 10.0, 1.0);
        }
        assert!(s.integrity(19.0).is_empty(), "{:?}", s.integrity(19.0));
    }

    #[test]
    fn keeps_ais_targets() {
        let mut s = Sensors::default();
        s.feed("!AIVDM,1,1,,B,177KQJ5000G?tO`K>RA1wUbN0TKH,0*5C", 0.0);
        assert!(s.targets.contains_key(&477_553_000));
        s.expire(400.0);
        assert!(s.targets.is_empty());
    }
}
