//! WGS 84 geographic positions.

use core::fmt;

/// A geographic position on WGS 84, in decimal degrees.
///
/// Latitude is in `-90.0..=90.0`, longitude is normalised to `-180.0..180.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Position {
    lat: f64,
    lon: f64,
}

/// Why a position could not be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PositionError {
    /// Latitude outside -90..=90 degrees, or not a finite number.
    LatitudeOutOfRange,
    /// Longitude is not a finite number.
    LongitudeNotFinite,
}

impl fmt::Display for PositionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LatitudeOutOfRange => f.write_str("latitude outside -90..=90 degrees"),
            Self::LongitudeNotFinite => f.write_str("longitude is not a finite number"),
        }
    }
}

impl std::error::Error for PositionError {}

impl Position {
    /// Builds a position, normalising longitude into `-180.0..180.0`.
    pub fn new(lat: f64, lon: f64) -> Result<Self, PositionError> {
        if !lat.is_finite() || !(-90.0..=90.0).contains(&lat) {
            return Err(PositionError::LatitudeOutOfRange);
        }
        if !lon.is_finite() {
            return Err(PositionError::LongitudeNotFinite);
        }
        let lon = (lon + 180.0).rem_euclid(360.0) - 180.0;
        Ok(Self { lat, lon })
    }

    /// Latitude in decimal degrees, north positive.
    pub fn lat(&self) -> f64 {
        self.lat
    }

    /// Longitude in decimal degrees, east positive.
    pub fn lon(&self) -> f64 {
        self.lon
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_bad_latitude() {
        assert_eq!(
            Position::new(90.1, 0.0),
            Err(PositionError::LatitudeOutOfRange)
        );
        assert_eq!(
            Position::new(f64::NAN, 0.0),
            Err(PositionError::LatitudeOutOfRange)
        );
    }

    #[test]
    fn normalises_longitude() {
        let p = Position::new(43.7, 187.0).expect("valid");
        assert!((p.lon() - -173.0).abs() < 1e-12);
        let p = Position::new(43.7, 180.0).expect("valid");
        assert!((p.lon() - -180.0).abs() < 1e-12);
    }
}
