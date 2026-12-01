//! Turns a scenario into sentences, tick by tick.

use recdis_sensors::ais::PositionReport;
use recdis_sensors::nmea;

use crate::motion::{self, State, Track};
use crate::scenario::{FaultKind, Scenario};
use crate::time;

/// The running simulation.
pub struct Sim {
    scenario: Scenario,
    start: f64,
    own: Track,
    targets: Vec<(u32, Track, f64)>, // MMSI, track, report interval
    frozen_heading: Option<f64>,
}

impl Sim {
    /// Starts a scenario.
    pub fn new(scenario: Scenario) -> Self {
        #[allow(clippy::cast_precision_loss)]
        let start = time::parse_utc(&scenario.start).unwrap_or(0) as f64;
        let o = &scenario.own_ship;
        let own = Track::new(&o.route, o.speed_kn, o.loop_route);
        let targets = scenario
            .target
            .iter()
            .map(|t| {
                (
                    t.mmsi,
                    Track::new(&t.route, t.speed_kn, t.loop_route),
                    t.report_s,
                )
            })
            .collect();
        Self {
            scenario,
            start,
            own,
            targets,
            frozen_heading: None,
        }
    }

    /// Seconds between own-ship ticks.
    pub fn tick_s(&self) -> f64 {
        1.0 / self.scenario.rate_hz
    }

    /// Seconds until own ship reaches the end of a route that does not loop.
    pub fn route_s(&self) -> f64 {
        if self.scenario.own_ship.loop_route {
            f64::INFINITY
        } else {
            self.own.duration_s()
        }
    }

    /// Whether a fault of this kind is active `t` seconds in.
    fn active(&self, kind: FaultKind, t: f64) -> Option<f64> {
        self.scenario
            .fault
            .iter()
            .find(|f| f.kind == kind && t >= f.at_s && t < f.at_s + f.duration_s)
            .map(|f| f.metres)
    }

    /// Own ship's true state `t` seconds in.
    pub fn own_state(&self, t: f64) -> State {
        self.own.at(t)
    }

    /// The heading: course with a slow yaw of about 2 degrees.
    fn heading(&mut self, t: f64, course: f64) -> f64 {
        let live = (course + 2.0 * (t / 20.0).sin()).rem_euclid(360.0);
        if self.active(FaultKind::FrozenHeading, t).is_some() {
            *self.frozen_heading.get_or_insert(live)
        } else {
            self.frozen_heading = None;
            live
        }
    }

    /// The sentences sent in the tick that starts `t` seconds in, each
    /// ending in CR LF. `dt` is the tick length, used to time AIS reports.
    pub fn tick(&mut self, t: f64, dt: f64) -> Vec<String> {
        let mut out = Vec::new();
        let utc = time::to_utc(self.start + t);
        let hms = format!("{:02}{:02}{:05.2}", utc.hour, utc.minute, utc.second);
        let s = self.own_state(t);
        let heading = self.heading(t, s.course);

        if self.active(FaultKind::GpsLoss, t).is_none() {
            let valid = self.active(FaultKind::InvalidFix, t).is_none();
            let mut pos = [s.lat, s.lon];
            if let Some(m) = self.active(FaultKind::PositionJump, t) {
                pos = motion::destination(pos, 0.0, m);
            }
            let [lat, ns] = nmea::lat_fields(pos[0]);
            let [lon, ew] = nmea::lon_fields(pos[1]);
            let (sog, cog) = (format!("{:.1}", s.speed_kn), format!("{:.1}", s.course));
            let mode = if valid { "A" } else { "N" };
            let gga = [
                hms.clone(),
                lat.clone(),
                ns.clone(),
                lon.clone(),
                ew.clone(),
                (if valid { "1" } else { "0" }).into(),
                "09".into(),
                "0.9".into(),
                "5.0".into(),
                "M".into(),
                "-24.0".into(),
                "M".into(),
                String::new(),
                String::new(),
            ];
            out.push(nmea::sentence('$', "GPGGA", &gga));
            let date = format!(
                "{:02}{:02}{:02}",
                utc.day,
                utc.month,
                utc.year.rem_euclid(100)
            );
            let rmc = [
                hms.clone(),
                (if valid { "A" } else { "V" }).into(),
                lat,
                ns,
                lon,
                ew,
                sog.clone(),
                cog.clone(),
                date,
                String::new(),
                String::new(),
                mode.into(),
            ];
            out.push(nmea::sentence('$', "GPRMC", &rmc));
            let kmh = format!("{:.1}", s.speed_kn * motion::NM / 1000.0);
            let vtg = [
                cog,
                "T".into(),
                String::new(),
                "M".into(),
                sog,
                "N".into(),
                kmh,
                "K".into(),
                mode.into(),
            ];
            out.push(nmea::sentence('$', "GPVTG", &vtg));
            let zda = [
                hms,
                format!("{:02}", utc.day),
                format!("{:02}", utc.month),
                format!("{:04}", utc.year),
                "00".into(),
                "00".into(),
            ];
            out.push(nmea::sentence('$', "GPZDA", &zda));
        }
        out.push(nmea::sentence(
            '$',
            "HEHDT",
            &[format!("{heading:.1}"), "T".into()],
        ));
        if let Some(depth) = self.scenario.own_ship.depth_m
            && self.active(FaultKind::DepthLoss, t).is_none()
        {
            let d = (depth + 0.3 * (t / 7.0).sin()).max(0.0);
            out.push(nmea::sentence(
                '$',
                "SDDPT",
                &[format!("{d:.1}"), "0.0".into()],
            ));
        }

        for (mmsi, track, every) in &self.targets {
            // A report is due when a multiple of its interval falls in this tick.
            let due = (t / every).ceil() * every;
            if due < t + dt {
                let ts = track.at(t);
                let second = time::to_utc(self.start + t).second;
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let report = PositionReport {
                    message_type: 1,
                    mmsi: *mmsi,
                    nav_status: if ts.speed_kn > 0.0 { 0 } else { 5 },
                    sog_kn: Some(ts.speed_kn),
                    lon: Some(ts.lon),
                    lat: Some(ts.lat),
                    cog: Some(ts.course),
                    heading: Some(ts.course.round() as u16 % 360),
                    second: second.floor() as u8,
                };
                out.push(report.sentence());
            }
        }

        if self.active(FaultKind::BadChecksum, t).is_some() {
            for line in &mut out {
                corrupt_checksum(line);
            }
        }
        out
    }
}

/// Changes the checksum digits so that it no longer matches.
fn corrupt_checksum(line: &mut String) {
    if let Some(star) = line.rfind('*')
        && let Some(hex) = line.get(star + 1..star + 3)
        && let Ok(v) = u8::from_str_radix(hex, 16)
    {
        line.replace_range(star + 1..star + 3, &format!("{:02X}", v ^ 0x5A));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use recdis_sensors::ais::PositionReport;

    const SCENARIO: &str = r#"
        name = "test"
        start = "2026-06-01T12:00:00Z"
        [own_ship]
        route = [[24.5, -81.8], [24.6, -81.8]]
        speed_kn = 12.0
        depth_m = 15.0
        [[target]]
        mmsi = 367000001
        route = [[24.55, -81.9], [24.55, -81.7]]
        speed_kn = 8.0
        [[fault]]
        kind = "gps_loss"
        at_s = 10.0
        duration_s = 5.0
        [[fault]]
        kind = "invalid_fix"
        at_s = 20.0
        duration_s = 5.0
        [[fault]]
        kind = "position_jump"
        at_s = 30.0
        duration_s = 2.0
        metres = 500.0
        [[fault]]
        kind = "bad_checksum"
        at_s = 40.0
        duration_s = 1.0
        [[fault]]
        kind = "frozen_heading"
        at_s = 50.0
        duration_s = 10.0
        [[fault]]
        kind = "depth_loss"
        at_s = 60.0
        duration_s = 5.0
    "#;

    fn sim() -> Sim {
        Sim::new(Scenario::parse(SCENARIO).expect("scenario parses"))
    }

    fn kinds(lines: &[String]) -> Vec<String> {
        lines
            .iter()
            .map(|l| {
                nmea::parse(l)
                    .map(|s| format!("{}{}", s.talker, s.kind))
                    .unwrap_or_else(|e| format!("{e:?}"))
            })
            .collect()
    }

    fn field(lines: &[String], kind: &str, i: usize) -> String {
        lines
            .iter()
            .filter_map(|l| nmea::parse(l).ok())
            .find(|s| format!("{}{}", s.talker, s.kind) == kind)
            .map(|s| s.fields[i].clone())
            .expect("sentence present")
    }

    #[test]
    fn normal_tick_is_valid_nmea() {
        let mut s = sim();
        let lines = s.tick(0.0, 1.0);
        assert_eq!(
            kinds(&lines),
            [
                "GPGGA", "GPRMC", "GPVTG", "GPZDA", "HEHDT", "SDDPT", "AIVDM"
            ]
        );
        assert!(lines.iter().all(|l| l.len() <= 82 && l.ends_with("\r\n")));
        assert_eq!(field(&lines, "GPGGA", 0), "120000.00");
        assert_eq!(field(&lines, "GPRMC", 8), "010626");
        assert_eq!(field(&lines, "GPZDA", 3), "2026");
        let lat = nmea::parse_lat_lon(&field(&lines, "GPGGA", 1), &field(&lines, "GPGGA", 2));
        assert!((lat.expect("lat") - 24.5).abs() < 1e-6);
        let ais = nmea::parse(lines.last().expect("ais")).expect("valid");
        let r = PositionReport::decode(&ais.fields[4]).expect("decodes");
        assert_eq!(r.mmsi, 367_000_001);
        assert!((r.lon.expect("lon") + 81.9).abs() < 1e-4);
        // Own ship moves north at 12 kn: 0.2 NM in a minute.
        let later = s.tick(60.0, 1.0);
        let lat = nmea::parse_lat_lon(&field(&later, "GPGGA", 1), "N").expect("lat");
        assert!((lat - 24.5 - 0.2 / 60.0).abs() < 1e-5, "{lat}");
    }

    #[test]
    fn ais_reports_every_ten_seconds() {
        let mut s = sim();
        let count = (0..60)
            .map(|t| s.tick(f64::from(t), 1.0))
            .filter(|l| l.iter().any(|s| s.starts_with("!AIVDM")))
            .count();
        assert_eq!(count, 6);
    }

    #[test]
    fn faults() {
        let mut s = sim();
        assert_eq!(kinds(&s.tick(12.0, 1.0)), ["HEHDT", "SDDPT"]);
        let invalid = s.tick(21.0, 1.0);
        assert_eq!(field(&invalid, "GPGGA", 5), "0");
        assert_eq!(field(&invalid, "GPRMC", 1), "V");
        let before = nmea::parse_lat_lon(&field(&s.tick(29.0, 1.0), "GPGGA", 1), "N").expect("lat");
        let jumped = nmea::parse_lat_lon(&field(&s.tick(30.0, 1.0), "GPGGA", 1), "N").expect("lat");
        assert!((jumped - before) * 60.0 * motion::NM > 450.0);
        assert!(
            kinds(&s.tick(40.0, 1.0))
                .iter()
                .all(|k| k.starts_with("BadChecksum"))
        );
        let h1 = field(&s.tick(50.0, 1.0), "HEHDT", 0);
        let h2 = field(&s.tick(58.0, 1.0), "HEHDT", 0);
        assert_eq!(h1, h2);
        assert_ne!(h2, field(&s.tick(61.0, 1.0), "HEHDT", 0));
        assert!(!kinds(&s.tick(62.0, 1.0)).contains(&"SDDPT".to_string()));
        assert!(kinds(&s.tick(70.0, 1.0)).contains(&"SDDPT".to_string()));
    }
}
