//! A route: waypoints joined by legs, with cross-track limits.

use recdis_model::geometry::LonLat;

use crate::geodesy::{self, Inverse, LegKind};

/// A route waypoint. The leg settings belong to the leg that arrives at
/// this waypoint, as in RTZ (IEC 61174): the first waypoint's are unused.
#[derive(Debug, Clone, PartialEq)]
pub struct Waypoint {
    /// Name shown on the chart and in the route table.
    pub name: String,
    /// Position.
    pub pos: LonLat,
    /// How the leg to this waypoint runs.
    pub leg: LegKind,
    /// Cross-track limit to port of the leg to this waypoint, metres.
    pub xtd_port: f64,
    /// Cross-track limit to starboard of the leg to this waypoint, metres.
    pub xtd_starboard: f64,
    /// Turn radius at this waypoint, metres (0 for none).
    pub turn_radius: f64,
}

impl Waypoint {
    /// A waypoint reached by a rhumb line, with 0.1 NM cross-track limits
    /// each side and no turn radius.
    pub fn new(name: impl Into<String>, pos: LonLat) -> Self {
        Self {
            name: name.into(),
            pos,
            leg: LegKind::Rhumb,
            xtd_port: 185.2,
            xtd_starboard: 185.2,
            turn_radius: 0.0,
        }
    }
}

/// A leg of a route, from one waypoint to the next.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Leg {
    /// Index of the waypoint the leg starts from.
    pub from: usize,
    /// Rhumb line or geodesic.
    pub kind: LegKind,
    /// Distance and courses.
    pub inverse: Inverse,
}

/// Where a position lies relative to a route.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrossTrack {
    /// The leg nearest to the position.
    pub leg: usize,
    /// Cross-track distance in metres: positive to starboard of the leg,
    /// negative to port.
    pub xtd: f64,
    /// Distance along the leg from its start to the point abeam, metres.
    pub along: f64,
    /// Whether the position is inside the leg's cross-track limits.
    pub inside: bool,
}

/// A named route.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Route {
    /// Route name.
    pub name: String,
    /// Waypoints in order.
    pub waypoints: Vec<Waypoint>,
}

impl Route {
    /// The legs between consecutive waypoints.
    pub fn legs(&self) -> Vec<Leg> {
        self.waypoints
            .windows(2)
            .enumerate()
            .map(|(i, w)| Leg {
                from: i,
                kind: w[1].leg,
                inverse: geodesy::inverse(w[1].leg, w[0].pos, w[1].pos),
            })
            .collect()
    }

    /// Total length of the route, metres.
    pub fn length(&self) -> f64 {
        self.legs().iter().fold(0.0, |s, l| s + l.inverse.distance)
    }

    /// Where `pos` lies relative to the route: its nearest leg, the
    /// cross-track distance from it, and whether that is inside the
    /// leg's limits. `None` for a route of fewer than two waypoints.
    pub fn cross_track(&self, pos: LonLat) -> Option<CrossTrack> {
        (0..self.waypoints.len().saturating_sub(1))
            .filter_map(|i| self.cross_track_on(i, pos).map(|c| (c.xtd.abs(), c)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, c)| c)
    }

    /// Where `pos` lies relative to one leg (0 for the leg from the
    /// first waypoint to the second): the cross-track distance from its
    /// nearest point, the distance along it, and whether that is inside
    /// the leg's limits. `None` if there is no such leg.
    pub fn cross_track_on(&self, leg: usize, pos: LonLat) -> Option<CrossTrack> {
        let a = self.waypoints.get(leg)?;
        let b = self.waypoints.get(leg + 1)?;
        let (along, dist) = nearest_on_leg(b.leg, a.pos, b.pos, pos);
        // Port or starboard: the course to the position against the
        // course of the leg at the point abeam.
        let abeam = geodesy::along(b.leg, a.pos, b.pos, along);
        let rest = geodesy::inverse(b.leg, abeam, b.pos);
        let leg_course = if rest.distance < 1.0 {
            geodesy::inverse(b.leg, a.pos, b.pos).final_course
        } else {
            rest.initial_course
        };
        let to_pos = geodesy::geodesic_inverse(abeam, pos).initial_course;
        let starboard = (to_pos - leg_course).rem_euclid(360.0) < 180.0;
        let xtd = if starboard { dist } else { -dist };
        let inside = if starboard {
            dist <= b.xtd_starboard
        } else {
            dist <= b.xtd_port
        };
        Some(CrossTrack {
            leg,
            xtd,
            along,
            inside,
        })
    }
}

/// The point of a leg nearest to `pos`: its distance along the leg and
/// its distance from `pos`, both in metres. The distance from `pos` to a
/// point running along the leg has a single minimum on any leg shorter
/// than half the earth, so a golden-section search finds it; 80 steps
/// bring the interval below a micrometre on the longest leg.
pub(crate) fn nearest_on_leg(kind: LegKind, a: LonLat, b: LonLat, pos: LonLat) -> (f64, f64) {
    let inv = geodesy::inverse(kind, a, b);
    let course = inv.initial_course;
    let point = |s: f64| match kind {
        LegKind::Rhumb => geodesy::rhumb_direct(a, course, s),
        LegKind::Geodesic => geodesy::geodesic_direct(a, course, s),
    };
    let dist = |s: f64| geodesy::geodesic_inverse(point(s), pos).distance;
    let ratio = (5f64.sqrt() - 1.0) / 2.0;
    let (mut lo, mut hi) = (0.0, inv.distance);
    let mut x1 = hi - ratio * (hi - lo);
    let mut x2 = lo + ratio * (hi - lo);
    let (mut f1, mut f2) = (dist(x1), dist(x2));
    for _ in 0..80 {
        if f1 <= f2 {
            hi = x2;
            x2 = x1;
            f2 = f1;
            x1 = hi - ratio * (hi - lo);
            f1 = dist(x1);
        } else {
            lo = x1;
            x1 = x2;
            f1 = f2;
            x2 = lo + ratio * (hi - lo);
            f2 = dist(x2);
        }
        if hi - lo < 1e-6 {
            break;
        }
    }
    let s = 0.5 * (lo + hi);
    // The ends themselves may be nearer than any inner point.
    [
        (0.0, dist(0.0)),
        (inv.distance, dist(inv.distance)),
        (s, dist(s)),
    ]
    .into_iter()
    .fold(
        (0.0, f64::INFINITY),
        |best, c| if c.1 < best.1 { c } else { best },
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::geodesy::METRES_PER_NM;

    fn p(lat: f64, lon: f64) -> LonLat {
        LonLat { lon, lat }
    }

    fn route() -> Route {
        Route {
            name: "Test".into(),
            waypoints: vec![
                Waypoint::new("A", p(43.0, 7.0)),
                Waypoint::new("B", p(43.0, 8.0)),
                Waypoint {
                    leg: LegKind::Geodesic,
                    ..Waypoint::new("C", p(42.0, 9.0))
                },
            ],
        }
    }

    #[test]
    fn legs_and_length() {
        let r = route();
        let legs = r.legs();
        assert_eq!(legs.len(), 2);
        assert!((legs[0].inverse.initial_course - 90.0).abs() < 1e-9);
        assert_eq!(legs[1].kind, LegKind::Geodesic);
        // One degree of longitude along 43°N: N cos φ Δλ = 81 541.8 m,
        // 44.03 NM.
        let nm = legs[0].inverse.distance / METRES_PER_NM;
        assert!((nm - 44.0286).abs() < 0.0001, "{nm}");
        assert!((r.length() - legs[0].inverse.distance - legs[1].inverse.distance).abs() < 1e-6);
    }

    /// On an eastbound leg along a parallel, north is port and south is
    /// starboard.
    #[test]
    fn cross_track_side_and_limits() {
        let r = route();
        // 0.05 NM north of the first leg, a third of the way along.
        let north = geodesy::geodesic_direct(p(43.0, 7.33), 0.0, 92.6);
        let c = r.cross_track(north).unwrap();
        assert_eq!(c.leg, 0);
        assert!((c.xtd + 92.6).abs() < 1.0, "{c:?}");
        assert!(c.inside);
        let south = geodesy::geodesic_direct(p(43.0, 7.33), 180.0, 500.0);
        let c = r.cross_track(south).unwrap();
        assert!((c.xtd - 500.0).abs() < 2.0, "{c:?}");
        assert!(!c.inside);
        assert!(c.along > 0.3 * r.legs()[0].inverse.distance);
    }

    #[test]
    fn cross_track_on_a_geodesic_leg() {
        let r = route();
        let mid = geodesy::along(LegKind::Geodesic, p(43.0, 8.0), p(42.0, 9.0), 50_000.0);
        let c = r.cross_track(mid).unwrap();
        assert_eq!(c.leg, 1);
        assert!(c.xtd.abs() < 0.01, "{c:?}");
        assert!((c.along - 50_000.0).abs() < 0.01);
    }

    #[test]
    fn short_routes_have_no_cross_track() {
        let mut r = route();
        r.waypoints.truncate(1);
        assert!(r.cross_track(p(43.0, 7.0)).is_none());
        assert!(r.legs().is_empty());
    }
}
