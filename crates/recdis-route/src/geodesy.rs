//! Distances, courses and positions on the WGS-84 ellipsoid.
//!
//! Two kinds of line join waypoints: the rhumb line (loxodrome), which
//! keeps a constant course and is straight on a Mercator chart, and the
//! geodesic (great circle on the ellipsoid), the shortest path.
//!
//! Geodesics use GeographicLib (C. Karney's algorithms, through the
//! `geographiclib-rs` port), accurate to a few nanometres. Rhumb lines are
//! computed here on the ellipsoid: a rhumb line is straight in isometric
//! latitude ψ and longitude λ, and its length follows from the meridian
//! arc. The meridian arc and its inverse use Krüger's series in the third
//! flattening n to n⁶, accurate to well below a millimetre.
//!
//! Courses are true, in degrees from 0 to 360. Distances are in metres;
//! 1 nautical mile is 1852 m.

use geographiclib_rs::{DirectGeodesic, Geodesic, InverseGeodesic};
use recdis_model::geometry::LonLat;

/// WGS-84 semi-major axis, metres.
pub const WGS84_A: f64 = 6_378_137.0;
/// WGS-84 flattening.
pub const WGS84_F: f64 = 1.0 / 298.257_223_563;
/// Metres in a nautical mile.
pub const METRES_PER_NM: f64 = 1852.0;

/// How a leg runs between two waypoints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LegKind {
    /// Constant course: straight on a Mercator chart.
    #[default]
    Rhumb,
    /// Shortest path on the ellipsoid (great circle sailing).
    Geodesic,
}

/// Distance and courses between two positions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Inverse {
    /// Distance in metres.
    pub distance: f64,
    /// Course at the start, degrees true.
    pub initial_course: f64,
    /// Course on arrival, degrees true. Equal to the initial course on a
    /// rhumb line.
    pub final_course: f64,
}

fn wrap360(deg: f64) -> f64 {
    let d = deg.rem_euclid(360.0);
    if d >= 360.0 { 0.0 } else { d }
}

/// Longitude difference wrapped to [-180, 180).
fn wrap180(deg: f64) -> f64 {
    (deg + 180.0).rem_euclid(360.0) - 180.0
}

fn geodesic() -> Geodesic {
    Geodesic::new(WGS84_A, WGS84_F)
}

/// Distance and courses along the geodesic from `a` to `b`.
pub fn geodesic_inverse(a: LonLat, b: LonLat) -> Inverse {
    let (s12, azi1, azi2, _a12): (f64, f64, f64, f64) =
        geodesic().inverse(a.lat, a.lon, b.lat, b.lon);
    Inverse {
        distance: s12,
        initial_course: wrap360(azi1),
        final_course: wrap360(azi2),
    }
}

/// The position `distance` metres from `a` along the geodesic that starts
/// on `course` degrees true.
pub fn geodesic_direct(a: LonLat, course: f64, distance: f64) -> LonLat {
    let (lat, lon): (f64, f64) = geodesic().direct(a.lat, a.lon, course, distance);
    LonLat {
        lon: wrap180(lon),
        lat,
    }
}

/// Constants of the meridian arc series.
struct Meridian {
    /// Rectifying radius: the meridian arc from the equator is A·μ.
    big_a: f64,
    /// Coefficients of μ → φ (rectifying to geodetic latitude).
    to_geodetic: [f64; 6],
    /// Coefficients of φ → μ.
    to_rectifying: [f64; 6],
    /// First eccentricity.
    e: f64,
}

/// Krüger's series to n⁶ for the meridian arc, as in GeographicLib's
/// transverse Mercator (Karney 2011, eqs. 14 and 15 at zero easting).
fn meridian() -> Meridian {
    let f = WGS84_F;
    let n = f / (2.0 - f);
    let (n2, n3) = (n * n, n * n * n);
    let (n4, n5, n6) = (n2 * n2, n2 * n3, n3 * n3);
    let big_a = WGS84_A / (1.0 + n) * (1.0 + n2 / 4.0 + n4 / 64.0 + n6 / 256.0);
    // φ → μ (rectifying latitude): μ = φ + Σ c_k sin 2kφ.
    let to_rectifying = [
        -3.0 / 2.0 * n + 9.0 / 16.0 * n3 - 3.0 / 32.0 * n5,
        15.0 / 16.0 * n2 - 15.0 / 32.0 * n4 + 135.0 / 2048.0 * n6,
        -35.0 / 48.0 * n3 + 105.0 / 256.0 * n5,
        315.0 / 512.0 * n4 - 189.0 / 512.0 * n6,
        -693.0 / 1280.0 * n5,
        1001.0 / 2048.0 * n6,
    ];
    // μ → φ: φ = μ + Σ d_k sin 2kμ.
    let to_geodetic = [
        3.0 / 2.0 * n - 27.0 / 32.0 * n3 + 269.0 / 512.0 * n5,
        21.0 / 16.0 * n2 - 55.0 / 32.0 * n4 + 6759.0 / 4096.0 * n6,
        151.0 / 96.0 * n3 - 417.0 / 128.0 * n5,
        1097.0 / 512.0 * n4 - 15543.0 / 2560.0 * n6,
        8011.0 / 2560.0 * n5,
        293_393.0 / 61440.0 * n6,
    ];
    Meridian {
        big_a,
        to_geodetic,
        to_rectifying,
        e: (f * (2.0 - f)).sqrt(),
    }
}

impl Meridian {
    /// Meridian arc from the equator to latitude φ (radians), metres.
    fn arc(&self, phi: f64) -> f64 {
        let mut mu = phi;
        for (k, c) in self.to_rectifying.iter().enumerate() {
            mu += c * (2.0 * (k as f64 + 1.0) * phi).sin();
        }
        self.big_a * mu
    }

    /// Latitude (radians) whose meridian arc is `m` metres.
    fn latitude(&self, m: f64) -> f64 {
        let mu = m / self.big_a;
        let mut phi = mu;
        for (k, d) in self.to_geodetic.iter().enumerate() {
            phi += d * (2.0 * (k as f64 + 1.0) * mu).sin();
        }
        phi
    }

    /// Isometric latitude ψ of latitude φ (radians).
    fn isometric(&self, phi: f64) -> f64 {
        let s = phi.sin();
        s.atanh() - self.e * (self.e * s).atanh()
    }

    /// dM/dψ at latitude φ: the radius of the parallel, N cos φ.
    fn parallel_radius(&self, phi: f64) -> f64 {
        let s = phi.sin();
        WGS84_A * phi.cos() / (1.0 - self.e * self.e * s * s).sqrt()
    }

    /// ΔM / Δψ between two latitudes. When they are close (under about
    /// 6 m apart) both differences lose their digits to cancellation, so
    /// the value at the mid latitude is used: it differs from the ratio by
    /// a part in 10¹³ there.
    fn ratio(&self, phi1: f64, phi2: f64) -> f64 {
        if (phi2 - phi1).abs() < 1e-6 {
            self.parallel_radius(0.5 * (phi1 + phi2))
        } else {
            (self.arc(phi2) - self.arc(phi1)) / (self.isometric(phi2) - self.isometric(phi1))
        }
    }
}

/// Distance and course along the rhumb line from `a` to `b`, the shorter
/// way round in longitude.
pub fn rhumb_inverse(a: LonLat, b: LonLat) -> Inverse {
    let m = meridian();
    let (phi1, phi2) = (a.lat.to_radians(), b.lat.to_radians());
    let dlambda = wrap180(b.lon - a.lon).to_radians();
    let dpsi = m.isometric(phi2) - m.isometric(phi1);
    let course = wrap360(dlambda.atan2(dpsi).to_degrees());
    let distance = m.ratio(phi1, phi2).abs() * dpsi.hypot(dlambda);
    Inverse {
        distance,
        initial_course: course,
        final_course: course,
    }
}

/// The position `distance` metres from `a` along the rhumb line on
/// `course` degrees true. A rhumb line that would pass a pole stops there.
pub fn rhumb_direct(a: LonLat, course: f64, distance: f64) -> LonLat {
    let m = meridian();
    let alpha = course.to_radians();
    let phi1 = a.lat.to_radians();
    let quarter = m.arc(std::f64::consts::FRAC_PI_2);
    let m2 = (m.arc(phi1) + distance * alpha.cos()).clamp(-quarter, quarter);
    let phi2 = m.latitude(m2);
    // Along a rhumb line dλ = tan α dψ = sin α ds / (dM/dψ).
    let dlambda = distance * alpha.sin() / m.ratio(phi1, phi2);
    LonLat {
        lon: wrap180(a.lon + dlambda.to_degrees()),
        lat: phi2.to_degrees(),
    }
}

/// Distance and courses from `a` to `b` along a leg of the given kind.
pub fn inverse(kind: LegKind, a: LonLat, b: LonLat) -> Inverse {
    match kind {
        LegKind::Rhumb => rhumb_inverse(a, b),
        LegKind::Geodesic => geodesic_inverse(a, b),
    }
}

/// The position `distance` metres along a leg of the given kind from `a`
/// towards `b`.
pub fn along(kind: LegKind, a: LonLat, b: LonLat, distance: f64) -> LonLat {
    let inv = inverse(kind, a, b);
    match kind {
        LegKind::Rhumb => rhumb_direct(a, inv.initial_course, distance),
        LegKind::Geodesic => geodesic_direct(a, inv.initial_course, distance),
    }
}

/// `count + 1` positions evenly spaced along a leg, ends included.
pub fn divide(kind: LegKind, a: LonLat, b: LonLat, count: usize) -> Vec<LonLat> {
    let total = inverse(kind, a, b).distance;
    (0..=count)
        .map(|i| {
            if i == count {
                b
            } else {
                along(kind, a, b, total * i as f64 / count as f64)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(lat: f64, lon: f64) -> LonLat {
        LonLat { lon, lat }
    }

    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    /// The quarter meridian of WGS-84 is 10 001 965.729 m.
    #[test]
    fn quarter_meridian() {
        let m = meridian();
        assert!(close(
            m.arc(std::f64::consts::FRAC_PI_2),
            10_001_965.729,
            0.001
        ));
        for deg in [-80.0, -33.3, 0.0, 12.5, 45.0, 89.0] {
            let phi = f64::to_radians(deg);
            assert!(close(m.latitude(m.arc(phi)), phi, 1e-14));
        }
    }

    /// A rhumb line along the equator or a parallel, and along a meridian,
    /// agrees with the geodesic (a meridian) or with the parallel's
    /// circumference.
    #[test]
    fn rhumb_special_cases() {
        let m = rhumb_inverse(p(30.0, -45.0), p(60.0, -45.0));
        let g = geodesic_inverse(p(30.0, -45.0), p(60.0, -45.0));
        assert!(close(m.distance, g.distance, 0.001));
        assert!(close(m.initial_course, 0.0, 1e-12));
        let e = rhumb_inverse(p(0.0, -60.0), p(0.0, -30.0));
        assert!(close(e.distance, WGS84_A * 30f64.to_radians(), 1e-6));
        assert!(close(e.initial_course, 90.0, 1e-12));
        let w = rhumb_inverse(p(45.0, -30.0), p(45.0, -60.0));
        assert!(close(w.initial_course, 270.0, 1e-12));
    }

    /// Direct and inverse rhumb calculations undo each other, also across
    /// the antimeridian and the equator.
    #[test]
    fn rhumb_round_trip() {
        let cases = [
            (p(30.0, -30.0), p(60.0, -60.0)),
            (p(15.0, -60.0), p(-15.0, -30.0)),
            (p(-45.2, 170.0), p(-40.0, -170.0)),
            (p(50.0, 1.0), p(50.000_001, 2.0)),
            (p(50.0, 1.0), p(50.000_06, 2.0)),
            (p(-10.0, 1.0), p(-10.000_057, -3.0)),
        ];
        for (a, b) in cases {
            let inv = rhumb_inverse(a, b);
            let c = rhumb_direct(a, inv.initial_course, inv.distance);
            assert!(close(c.lat, b.lat, 1e-9), "{a:?} {b:?} {c:?}");
            assert!(
                close(wrap180(c.lon - b.lon), 0.0, 1e-9),
                "{a:?} {b:?} {c:?}"
            );
        }
        assert!(rhumb_inverse(p(-45.2, 170.0), p(-40.0, -170.0)).initial_course < 90.0);
    }

    /// A short rhumb line is nearly the geodesic.
    #[test]
    fn short_rhumb_is_nearly_geodesic() {
        let (a, b) = (p(50.0, -1.0), p(50.05, -0.9));
        let r = rhumb_inverse(a, b);
        let g = geodesic_inverse(a, b);
        assert!(close(r.distance, g.distance, 0.01));
        assert!(close(r.initial_course, g.initial_course, 0.05));
    }

    /// GeographicLib's first test case (Karney's GeodTest): from 0°N 0°E
    /// to 1°N 1°E.
    #[test]
    fn geodesic_known_distance() {
        let g = geodesic_inverse(p(0.0, 0.0), p(1.0, 1.0));
        assert!(close(g.distance, 156_899.568_29, 0.001));
    }

    #[test]
    fn divides_legs() {
        let pts = divide(LegKind::Rhumb, p(30.0, -30.0), p(60.0, -60.0), 20);
        assert_eq!(pts.len(), 21);
        let d: Vec<f64> = pts
            .windows(2)
            .map(|w| rhumb_inverse(w[0], w[1]).distance)
            .collect();
        assert!(d.iter().all(|x| close(*x, d[0], 0.001)));
    }
}
