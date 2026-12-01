//! Following a route along rhumb lines (constant course legs), on a
//! sphere. Good enough to feed a simulator; navigation code uses geodesics.

use std::f64::consts::FRAC_PI_4;

/// Mean earth radius in metres.
const R: f64 = 6_371_008.8;
/// Metres per nautical mile.
pub const NM: f64 = 1852.0;

/// Distance (metres) and course (degrees true) of the rhumb line a to b.
pub fn rhumb(a: [f64; 2], b: [f64; 2]) -> (f64, f64) {
    let (p1, p2) = (a[0].to_radians(), b[0].to_radians());
    let dp = p2 - p1;
    let mut dl = (b[1] - a[1]).to_radians();
    if dl.abs() > std::f64::consts::PI {
        dl -= dl.signum() * std::f64::consts::TAU;
    }
    let dpsi = ((FRAC_PI_4 + p2 / 2.0).tan() / (FRAC_PI_4 + p1 / 2.0).tan()).ln();
    let q = if dpsi.abs() > 1e-12 {
        dp / dpsi
    } else {
        p1.cos()
    };
    let d = (dp * dp + q * q * dl * dl).sqrt() * R;
    let course = dl.atan2(dpsi).to_degrees().rem_euclid(360.0);
    (d, course)
}

/// The point `metres` from `a` along a rhumb line on `course`.
pub fn destination(a: [f64; 2], course: f64, metres: f64) -> [f64; 2] {
    let delta = metres / R;
    let th = course.to_radians();
    let p1 = a[0].to_radians();
    let p2 = p1 + delta * th.cos();
    let dpsi = ((FRAC_PI_4 + p2 / 2.0).tan() / (FRAC_PI_4 + p1 / 2.0).tan()).ln();
    let q = if dpsi.abs() > 1e-12 {
        (p2 - p1) / dpsi
    } else {
        p1.cos()
    };
    let dl = delta * th.sin() / q;
    let lon = (a[1] + dl.to_degrees() + 540.0).rem_euclid(360.0) - 180.0;
    [p2.to_degrees(), lon]
}

/// Where a vessel is at a moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct State {
    /// Latitude, degrees.
    pub lat: f64,
    /// Longitude, degrees.
    pub lon: f64,
    /// Course over ground, degrees true.
    pub course: f64,
    /// Speed over ground, knots.
    pub speed_kn: f64,
}

/// A route sailed at constant speed.
#[derive(Debug, Clone)]
pub struct Track {
    legs: Vec<([f64; 2], f64, f64)>, // start, length (m), course
    length: f64,
    speed_ms: f64,
    speed_kn: f64,
    looped: bool,
    last: [f64; 2],
}

impl Track {
    /// Builds a track. A looping route returns to its first waypoint.
    pub fn new(route: &[[f64; 2]], speed_kn: f64, looped: bool) -> Self {
        let mut pts = route.to_vec();
        if looped && pts.len() > 1 {
            pts.push(pts[0]);
        }
        let legs: Vec<_> = pts
            .windows(2)
            .map(|w| {
                let (d, c) = rhumb(w[0], w[1]);
                (w[0], d, c)
            })
            .filter(|l| l.1 > 0.0)
            .collect();
        Self {
            length: legs.iter().map(|l| l.1).sum(),
            legs,
            speed_ms: speed_kn * NM / 3600.0,
            speed_kn,
            looped,
            last: pts.last().copied().unwrap_or([0.0, 0.0]),
        }
    }

    /// Seconds to sail the whole route once.
    pub fn duration_s(&self) -> f64 {
        if self.speed_ms > 0.0 {
            self.length / self.speed_ms
        } else {
            f64::INFINITY
        }
    }

    /// The state `t` seconds after the start.
    pub fn at(&self, t: f64) -> State {
        let mut d = self.speed_ms * t.max(0.0);
        if self.looped && self.length > 0.0 {
            d %= self.length;
        }
        for &(start, len, course) in &self.legs {
            if d < len {
                let p = destination(start, course, d);
                return State {
                    lat: p[0],
                    lon: p[1],
                    course,
                    speed_kn: self.speed_kn,
                };
            }
            d -= len;
        }
        // The route has ended: stopped at the last waypoint.
        State {
            lat: self.last[0],
            lon: self.last[1],
            course: self.legs.last().map_or(0.0, |l| l.2),
            speed_kn: 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_minute_of_latitude_is_about_a_mile() {
        let (d, c) = rhumb([24.0, -81.0], [24.0 + 1.0 / 60.0, -81.0]);
        assert!((d - 1853.2).abs() < 1.0, "{d}");
        assert!(c.abs() < 1e-9);
        let (_, west) = rhumb([24.0, -81.0], [24.0, -81.1]);
        assert!((west - 270.0).abs() < 1e-9);
    }

    #[test]
    fn destination_inverts_rhumb() {
        let a = [24.4, -81.8];
        let b = [24.55, -81.81];
        let (d, c) = rhumb(a, b);
        let p = destination(a, c, d);
        assert!((p[0] - b[0]).abs() < 1e-9 && (p[1] - b[1]).abs() < 1e-9);
    }

    #[test]
    fn track_follows_legs_then_stops() {
        let route = [[24.0, -81.0], [24.1, -81.0], [24.1, -81.1]];
        let t = Track::new(&route, 10.0, false);
        let half_first = t.at(0.5 * rhumb(route[0], route[1]).0 / (10.0 * NM / 3600.0));
        assert!((half_first.lat - 24.05).abs() < 1e-6 && half_first.course.abs() < 1e-9);
        let end = t.at(t.duration_s() + 100.0);
        assert_eq!((end.lat, end.lon, end.speed_kn), (24.1, -81.1, 0.0));
        let looped = Track::new(&route, 10.0, true);
        let again = looped.at(looped.duration_s() + 1.0);
        assert!((again.lat - 24.0).abs() < 1e-3 && again.speed_kn > 0.0);
    }
}
