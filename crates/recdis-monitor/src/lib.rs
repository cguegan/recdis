//! Route monitoring (IEC 61174 section 11): where the own ship is on the
//! route being followed, and the alerts that follow from it.
//!
//! - [`Monitor`] follows the active leg: cross-track distance against the
//!   leg's limits, distance, bearing and time to the next waypoint, time
//!   to the end of the route, and the switch to the next leg on arrival
//!   (inside the arrival circle, or past the waypoint).
//! - [`look_ahead`] checks the water ahead of the ship, along its course
//!   over ground for a few minutes, against the charts with the same
//!   check as route planning: land, the safety contour and hazards.
//! - [`raise_alerts`] turns monitoring, look-ahead and sensor integrity
//!   into conditions on the alert list.

use recdis_alerts::{AlertManager, Priority};
use recdis_model::Dataset;
use recdis_model::geometry::LonLat;
use recdis_route::check::{self, CheckSettings, Finding, Severity};
use recdis_route::geodesy::{self, LegKind};
use recdis_route::{METRES_PER_NM, Route, Waypoint};
use recdis_sensors::fix::Integrity;

/// Monitoring settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MonitorSettings {
    /// Arrival circle radius, metres, where the waypoint has no turn
    /// radius (IEC 61174 leaves it to the mariner).
    pub arrival_radius: f64,
    /// Time before a waypoint at which the approach is announced, seconds.
    pub approach_time: f64,
    /// How far ahead the look-ahead checks, minutes at the present speed.
    pub look_ahead_min: f64,
    /// Half width of the look-ahead area, metres.
    pub look_ahead_half_width: f64,
}

impl Default for MonitorSettings {
    fn default() -> Self {
        Self {
            arrival_radius: 0.1 * METRES_PER_NM,
            approach_time: 60.0,
            look_ahead_min: 6.0,
            look_ahead_half_width: 0.02 * METRES_PER_NM,
        }
    }
}

/// Where the ship is on the route now.
#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    /// The active leg (0 for the first).
    pub leg: usize,
    /// Waypoint the leg starts from and goes to.
    pub from: String,
    /// Waypoint the leg goes to.
    pub to: String,
    /// Cross-track distance, metres: positive to starboard of the leg.
    pub xtd: f64,
    /// The leg's cross-track limit on that side, metres.
    pub xtd_limit: f64,
    /// Outside the leg's cross-track limits.
    pub off_track: bool,
    /// Course of the leg at the point abeam, degrees true.
    pub track: f64,
    /// Distance to the waypoint, metres.
    pub dtw: f64,
    /// Bearing to the waypoint, degrees true.
    pub btw: f64,
    /// Time to the waypoint at the present speed, seconds.
    pub ttg: Option<f64>,
    /// Distance to the end of the route, metres.
    pub remaining: f64,
    /// Time to the end of the route at the present speed, seconds.
    pub ttg_end: Option<f64>,
    /// Course of the next leg, once the waypoint is near.
    pub next_course: Option<f64>,
    /// The next waypoint is less than the approach time away.
    pub approaching: bool,
    /// The last waypoint is reached.
    pub arrived: bool,
}

/// Follows a route.
#[derive(Debug, Clone)]
pub struct Monitor {
    /// The route followed.
    pub route: Route,
    /// Settings.
    pub settings: MonitorSettings,
    leg: Option<usize>,
    arrived: bool,
}

impl Monitor {
    /// Starts monitoring a route; the active leg is chosen on the first
    /// position (the nearest leg).
    pub fn new(route: Route, settings: MonitorSettings) -> Self {
        Self {
            route,
            settings,
            leg: None,
            arrived: false,
        }
    }

    /// Makes a leg the active one (the mariner's choice).
    pub fn set_leg(&mut self, leg: usize) {
        if leg + 1 < self.route.waypoints.len() {
            self.leg = Some(leg);
            self.arrived = false;
        }
    }

    fn arrival_radius(&self, wp: &Waypoint) -> f64 {
        if wp.turn_radius > 0.0 {
            wp.turn_radius
        } else {
            self.settings.arrival_radius
        }
    }

    /// Updates with the ship's position and speed over ground (knots).
    /// `None` for a route of fewer than two waypoints.
    pub fn update(&mut self, pos: LonLat, sog: Option<f64>) -> Option<Status> {
        let n = self.route.waypoints.len();
        if n < 2 {
            return None;
        }
        let mut leg = match self.leg {
            Some(l) => l.min(n - 2),
            None => self.route.cross_track(pos)?.leg,
        };
        // Switch legs on arrival: inside the arrival circle or past the
        // waypoint (the point abeam at the end of the leg).
        loop {
            let to = &self.route.waypoints[leg + 1];
            let len = geodesy::inverse(to.leg, self.route.waypoints[leg].pos, to.pos).distance;
            let x = self.route.cross_track_on(leg, pos)?;
            let dist = geodesy::geodesic_inverse(pos, to.pos).distance;
            let reached = dist <= self.arrival_radius(to) || x.along >= len - 0.5;
            if !reached {
                self.arrived = false;
                break;
            }
            if leg + 2 < n {
                leg += 1;
            } else {
                self.arrived = true;
                break;
            }
        }
        self.leg = Some(leg);
        let (a, b) = (&self.route.waypoints[leg], &self.route.waypoints[leg + 1]);
        let x = self.route.cross_track_on(leg, pos)?;
        let to_wp = geodesy::geodesic_inverse(pos, b.pos);
        let abeam = geodesy::along(b.leg, a.pos, b.pos, x.along);
        let rest = geodesy::inverse(b.leg, abeam, b.pos);
        let track = if rest.distance < 1.0 {
            geodesy::inverse(b.leg, a.pos, b.pos).final_course
        } else {
            rest.initial_course
        };
        let later: f64 = self.route.legs()[leg + 1..]
            .iter()
            .fold(0.0, |s, l| s + l.inverse.distance);
        let remaining = to_wp.distance + later;
        let speed = sog.filter(|s| *s > 0.1).map(|s| s * METRES_PER_NM / 3600.0);
        let ttg = speed.map(|v| to_wp.distance / v);
        let approaching = !self.arrived && ttg.is_some_and(|t| t <= self.settings.approach_time);
        let next_course = self
            .route
            .waypoints
            .get(leg + 2)
            .map(|c| geodesy::inverse(c.leg, b.pos, c.pos).initial_course);
        let xtd_limit = if x.xtd >= 0.0 {
            b.xtd_starboard
        } else {
            b.xtd_port
        };
        Some(Status {
            leg,
            from: a.name.clone(),
            to: b.name.clone(),
            xtd: x.xtd,
            xtd_limit,
            off_track: !x.inside,
            track,
            dtw: to_wp.distance,
            btw: to_wp.initial_course,
            ttg,
            remaining,
            ttg_end: speed.map(|v| remaining / v),
            next_course,
            approaching,
            arrived: self.arrived,
        })
    }
}

/// The water ahead: from the ship along its course over ground for the
/// look-ahead time at its speed (at least 0.1 NM), as wide as the
/// settings say, checked against the cells.
pub fn look_ahead(
    pos: LonLat,
    cog: f64,
    sog: f64,
    settings: &MonitorSettings,
    check: &CheckSettings,
    cells: &[&Dataset],
) -> Vec<Finding> {
    let length = (sog * METRES_PER_NM / 60.0 * settings.look_ahead_min).max(0.1 * METRES_PER_NM);
    let end = geodesy::rhumb_direct(pos, cog, length);
    let mut to = Waypoint::new("Ahead", end);
    to.leg = LegKind::Rhumb;
    to.xtd_port = settings.look_ahead_half_width;
    to.xtd_starboard = settings.look_ahead_half_width;
    let route = Route {
        name: "Look-ahead".into(),
        waypoints: vec![Waypoint::new("Ship", pos), to],
    };
    check::check_route(&route, cells, check)
}

/// Alert identifiers.
pub mod ids {
    /// Outside the cross-track limit.
    pub const OFF_TRACK: &str = "off-track";
    /// Approaching a waypoint.
    pub const WAYPOINT: &str = "waypoint-approach";
    /// End of the route.
    pub const END_OF_ROUTE: &str = "end-of-route";
    /// Danger ahead.
    pub const DANGER_AHEAD: &str = "danger-ahead";
    /// Area with special conditions ahead.
    pub const AREA_AHEAD: &str = "area-ahead";
}

fn minutes(s: f64) -> String {
    format!("{:.0} min", (s / 60.0).ceil())
}

/// Reports monitoring, look-ahead and sensor conditions to the alert list.
/// Pass `None` for what is not running (no route monitored, no
/// look-ahead result yet).
pub fn raise_alerts(
    alerts: &mut AlertManager,
    status: Option<&Status>,
    ahead: Option<&[Finding]>,
    integrity: &[Integrity],
    now: f64,
) {
    let st = status;
    let off = st.filter(|s| s.off_track);
    alerts.set(
        ids::OFF_TRACK,
        off.is_some(),
        Priority::Warning,
        &off.map_or_else(String::new, |s| {
            format!(
                "Off track: {:.2} NM to {} of leg {} (limit {:.2} NM)",
                s.xtd.abs() / METRES_PER_NM,
                if s.xtd >= 0.0 { "starboard" } else { "port" },
                s.leg + 1,
                s.xtd_limit / METRES_PER_NM
            )
        }),
        now,
    );
    let app = st.filter(|s| s.approaching && s.next_course.is_some());
    alerts.set(
        ids::WAYPOINT,
        app.is_some(),
        Priority::Caution,
        &app.map_or_else(String::new, |s| {
            format!(
                "Approaching {} in {}: next course {:05.1}°",
                s.to,
                minutes(s.ttg.unwrap_or(0.0)),
                s.next_course.unwrap_or(0.0)
            )
        }),
        now,
    );
    let end = st.filter(|s| s.arrived || (s.approaching && s.next_course.is_none()));
    alerts.set(
        ids::END_OF_ROUTE,
        end.is_some(),
        Priority::Warning,
        &end.map_or_else(String::new, |s| {
            if s.arrived {
                format!("End of route: {} reached", s.to)
            } else {
                format!(
                    "End of route: {} in {}",
                    s.to,
                    minutes(s.ttg.unwrap_or(0.0))
                )
            }
        }),
        now,
    );
    let ahead = ahead.unwrap_or(&[]);
    let first = |sev: Severity| ahead.iter().find(|f| f.severity == sev);
    let danger = first(Severity::Danger);
    alerts.set(
        ids::DANGER_AHEAD,
        danger.is_some(),
        Priority::Alarm,
        &danger.map_or_else(String::new, |f| {
            format!(
                "Danger ahead in {:.2} NM: {}",
                f.along / METRES_PER_NM,
                f.what
            )
        }),
        now,
    );
    let area = first(Severity::Caution);
    alerts.set(
        ids::AREA_AHEAD,
        area.is_some(),
        Priority::Caution,
        &area.map_or_else(String::new, |f| {
            format!("Ahead in {:.2} NM: {}", f.along / METRES_PER_NM, f.what)
        }),
        now,
    );
    for i in [
        Integrity::PositionLost,
        Integrity::InvalidFix,
        Integrity::PositionJump,
        Integrity::HeadingLost,
        Integrity::DepthLost,
        Integrity::BadChecksum,
    ] {
        let priority = match i {
            Integrity::PositionLost | Integrity::InvalidFix | Integrity::PositionJump => {
                Priority::Warning
            }
            _ => Priority::Caution,
        };
        alerts.set(
            &format!("sensor-{i:?}"),
            integrity.contains(&i),
            priority,
            i.text(),
            now,
        );
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn p(lat: f64, lon: f64) -> LonLat {
        LonLat { lon, lat }
    }

    /// East along 43°N to 7.1°E, then north to 43.1°N.
    fn route() -> Route {
        Route {
            name: "t".into(),
            waypoints: vec![
                Waypoint::new("A", p(43.0, 7.0)),
                Waypoint::new("B", p(43.0, 7.1)),
                Waypoint::new("C", p(43.1, 7.1)),
            ],
        }
    }

    #[test]
    fn follows_the_route_and_switches_legs() {
        let mut m = Monitor::new(route(), MonitorSettings::default());
        // On the first leg, 0.05 NM north (port), 10 knots.
        let s = m.update(p(43.000_8, 7.05), Some(10.0)).unwrap();
        assert_eq!(s.leg, 0);
        assert!(s.xtd < 0.0 && (s.xtd + 89.0).abs() < 5.0, "{}", s.xtd);
        assert!(!s.off_track);
        // 89 m north of the leg, 4 km from B: 1.3° to the right of 090.
        assert!((s.btw - 91.3).abs() < 0.3, "{}", s.btw);
        assert!((s.track - 90.0).abs() < 0.1);
        // 0.05° of longitude at 43°N is 4 077 m: 815 s at 10 knots.
        assert!((s.ttg.unwrap() - 793.0).abs() < 25.0, "{:?}", s.ttg);
        assert!(!s.approaching);
        // 0.3 NM south: off track to starboard.
        let s = m.update(p(42.995, 7.06), Some(10.0)).unwrap();
        assert!(s.off_track && s.xtd > 0.0);
        // Near B: approaching, next course north.
        let s = m.update(p(43.0, 7.097), Some(10.0)).unwrap();
        assert!(s.approaching);
        assert!((s.next_course.unwrap() - 0.0).abs() < 0.1);
        // Inside the arrival circle: the second leg is active.
        let s = m.update(p(43.0, 7.0995), Some(10.0)).unwrap();
        assert_eq!(s.leg, 1);
        assert_eq!(s.to, "C");
        // Past C: arrived.
        let s = m.update(p(43.101, 7.1), Some(10.0)).unwrap();
        assert!(s.arrived);
    }

    #[test]
    fn alerts_from_status_and_sensors() {
        let mut m = Monitor::new(route(), MonitorSettings::default());
        let mut a = AlertManager::default();
        let s = m.update(p(42.995, 7.06), Some(10.0)).unwrap();
        raise_alerts(&mut a, Some(&s), None, &[Integrity::HeadingLost], 0.0);
        let ids: Vec<&str> = a.list().iter().map(|x| x.id.as_str()).collect();
        assert_eq!(ids, ["off-track", "sensor-HeadingLost"]);
        assert!(
            a.list()[0]
                .text
                .starts_with("Off track: 0.30 NM to starboard of leg 1")
        );
        // Back on track: rectified, still listed until acknowledged.
        let s = m.update(p(43.0, 7.06), Some(10.0)).unwrap();
        raise_alerts(&mut a, Some(&s), None, &[], 1.0);
        a.acknowledge(ids::OFF_TRACK);
        a.acknowledge("sensor-HeadingLost");
        assert!(a.list().is_empty());
    }
}
