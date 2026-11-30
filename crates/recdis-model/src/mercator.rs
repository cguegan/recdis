//! Ellipsoidal Mercator projection on WGS 84, used for chart display.
//!
//! Distances and bearings for navigation must not be taken from projected
//! coordinates: they use geodesic algorithms (planned in a later phase).

use crate::Position;

/// WGS 84 semi-major axis in metres.
pub const WGS84_A: f64 = 6_378_137.0;
/// WGS 84 flattening.
pub const WGS84_F: f64 = 1.0 / 298.257_223_563;

/// Latitude limit used for display, in degrees. Beyond this Mercator is not usable.
pub const MAX_LAT: f64 = 85.0;

/// Projected coordinates in metres: easting (x) and northing (y).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Projected {
    /// Easting in metres.
    pub x: f64,
    /// Northing in metres.
    pub y: f64,
}

fn eccentricity() -> f64 {
    (WGS84_F * (2.0 - WGS84_F)).sqrt()
}

/// Projects a position to ellipsoidal Mercator, centred on longitude `lon0`.
///
/// Returns `None` above [`MAX_LAT`].
pub fn forward(p: Position, lon0: f64) -> Option<Projected> {
    if p.lat().abs() > MAX_LAT {
        return None;
    }
    let e = eccentricity();
    let phi = p.lat().to_radians();
    let mut dlon = p.lon() - lon0;
    dlon = (dlon + 180.0).rem_euclid(360.0) - 180.0;
    let x = WGS84_A * dlon.to_radians();
    let s = e * phi.sin();
    let y = WGS84_A
        * ((core::f64::consts::FRAC_PI_4 + phi / 2.0).tan()
            * ((1.0 - s) / (1.0 + s)).powf(e / 2.0))
        .ln();
    Some(Projected { x, y })
}

/// Inverse of [`forward`], iterating on latitude to 1e-12 radians.
pub fn inverse(q: Projected, lon0: f64) -> Option<Position> {
    let e = eccentricity();
    let t = (-q.y / WGS84_A).exp();
    let mut phi = core::f64::consts::FRAC_PI_2 - 2.0 * t.atan();
    for _ in 0..15 {
        let s = e * phi.sin();
        let next =
            core::f64::consts::FRAC_PI_2 - 2.0 * (t * ((1.0 - s) / (1.0 + s)).powf(e / 2.0)).atan();
        let done = (next - phi).abs() < 1e-12;
        phi = next;
        if done {
            break;
        }
    }
    let lon = lon0 + (q.x / WGS84_A).to_degrees();
    Position::new(phi.to_degrees(), lon).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_is_zero() {
        let q = forward(Position::new(0.0, 0.0).expect("valid"), 0.0).expect("in range");
        assert!(q.x.abs() < 1e-9 && q.y.abs() < 1e-9);
    }

    #[test]
    fn round_trip_is_sub_millimetre() {
        for &(lat, lon) in &[
            (43.695, 7.27),
            (-33.86, 151.21),
            (60.0, -5.0),
            (84.9, 179.9),
        ] {
            let p = Position::new(lat, lon).expect("valid");
            let back = inverse(forward(p, 0.0).expect("in range"), 0.0).expect("valid");
            // 1e-8 degrees is about 1 mm.
            assert!((back.lat() - lat).abs() < 1e-8, "lat {lat}");
            assert!((back.lon() - p.lon()).abs() < 1e-8, "lon {lon}");
        }
    }

    #[test]
    fn known_value_at_45_north() {
        // Ellipsoidal Mercator northing for 45 N is about 5 591 295.9 m.
        let q = forward(Position::new(45.0, 0.0).expect("valid"), 0.0).expect("in range");
        assert!((q.y - 5_591_295.9).abs() < 1.0, "got {}", q.y);
    }

    #[test]
    fn refuses_polar_latitudes() {
        assert!(forward(Position::new(86.0, 0.0).expect("valid"), 0.0).is_none());
    }
}
