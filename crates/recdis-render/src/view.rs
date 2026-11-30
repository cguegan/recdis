//! The chart view: where the screen looks, at what scale, and the
//! conversions between screen pixels and positions.

use recdis_model::geometry::LonLat;
use recdis_model::mercator::{self, MAX_LAT, Projected, WGS84_A, WGS84_F};
use recdis_model::position::Position;

/// Pixels per millimetre of a typical desktop display (96 dpi). The app
/// replaces it with the measured pitch of the actual screen (REQ-DISP-006).
pub const DEFAULT_PX_PER_MM: f64 = 96.0 / 25.4;

/// What the chart view shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    /// Position at the centre of the view.
    pub centre: LonLat,
    /// Display scale denominator: 50 000 means 1 mm on the screen is
    /// 50 m on the earth, at the centre of the view.
    pub scale: f64,
    /// Width in physical pixels.
    pub width_px: u32,
    /// Height in physical pixels.
    pub height_px: u32,
    /// Physical pixels per millimetre on the screen.
    pub px_per_mm: f64,
}

/// Mercator point scale factor at a latitude (ellipsoidal).
fn point_scale(lat_deg: f64) -> f64 {
    let e2 = WGS84_F * (2.0 - WGS84_F);
    let phi = lat_deg.to_radians();
    (1.0 - e2 * phi.sin().powi(2)).sqrt() / phi.cos()
}

/// Projects a position for display (central meridian 0).
pub fn project(p: LonLat) -> Projected {
    let lat = p.lat.clamp(-MAX_LAT, MAX_LAT);
    Position::new(lat, p.lon)
        .ok()
        .and_then(|pos| mercator::forward(pos, 0.0))
        .unwrap_or(Projected { x: 0.0, y: 0.0 })
}

impl View {
    /// Projected metres per pixel at the centre of the view.
    pub fn metres_per_px(&self) -> f64 {
        self.scale / 1000.0 / self.px_per_mm * point_scale(self.centre.lat)
    }

    /// The position under a pixel (origin top left, y down).
    pub fn to_lonlat(&self, x_px: f64, y_px: f64) -> LonLat {
        let c = project(self.centre);
        let m = self.metres_per_px();
        let q = Projected {
            x: c.x + (x_px - f64::from(self.width_px) / 2.0) * m,
            y: c.y - (y_px - f64::from(self.height_px) / 2.0) * m,
        };
        let lon = (q.x / WGS84_A).to_degrees();
        let p = mercator::inverse(Projected { x: 0.0, y: q.y }, 0.0)
            .map_or(self.centre.lat, |p| p.lat());
        LonLat { lon, lat: p }
    }

    /// The pixel showing a position.
    pub fn to_px(&self, p: LonLat) -> (f64, f64) {
        let c = project(self.centre);
        let q = project(p);
        let m = self.metres_per_px();
        (
            (q.x - c.x) / m + f64::from(self.width_px) / 2.0,
            (c.y - q.y) / m + f64::from(self.height_px) / 2.0,
        )
    }

    /// Moves the view so that the content moves by (dx, dy) pixels.
    pub fn pan_px(&mut self, dx: f64, dy: f64) {
        let w = f64::from(self.width_px) / 2.0;
        let h = f64::from(self.height_px) / 2.0;
        self.centre = self.to_lonlat(w - dx, h - dy);
    }

    /// Zooms by a factor (2.0 shows twice as much detail) keeping the
    /// position under the pixel (x, y) in place.
    pub fn zoom_at(&mut self, factor: f64, x_px: f64, y_px: f64) {
        let anchor = self.to_lonlat(x_px, y_px);
        self.scale = (self.scale / factor).clamp(500.0, 50_000_000.0);
        // The scale is true at the centre, so moving the centre changes it
        // slightly; a few passes put the anchor back to well under a pixel.
        for _ in 0..3 {
            let (ax, ay) = self.to_px(anchor);
            self.pan_px(x_px - ax, y_px - ay);
        }
    }

    /// A view of a given size showing the whole box.
    pub fn fit(
        bbox: recdis_model::geometry::BBox,
        width_px: u32,
        height_px: u32,
        px_per_mm: f64,
    ) -> Self {
        let sw = project(LonLat {
            lon: bbox.west,
            lat: bbox.south,
        });
        let ne = project(LonLat {
            lon: bbox.east,
            lat: bbox.north,
        });
        let centre = mercator::inverse(
            Projected {
                x: (sw.x + ne.x) / 2.0,
                y: (sw.y + ne.y) / 2.0,
            },
            0.0,
        )
        .map_or(
            LonLat {
                lon: (bbox.west + bbox.east) / 2.0,
                lat: (bbox.south + bbox.north) / 2.0,
            },
            |p| LonLat {
                lon: p.lon(),
                lat: p.lat(),
            },
        );
        let m_per_px = ((ne.x - sw.x) / f64::from(width_px.max(1)))
            .max((ne.y - sw.y) / f64::from(height_px.max(1)))
            .max(1e-3);
        let scale = m_per_px * 1000.0 * px_per_mm / point_scale(centre.lat);
        Self {
            centre,
            scale: scale.clamp(500.0, 50_000_000.0),
            width_px,
            height_px,
            px_per_mm,
        }
    }

    /// The geographic box the view covers (approximate at small scales).
    pub fn bbox(&self) -> recdis_model::geometry::BBox {
        let a = self.to_lonlat(0.0, 0.0);
        let b = self.to_lonlat(f64::from(self.width_px), f64::from(self.height_px));
        recdis_model::geometry::BBox::new(b.lat, a.lon, a.lat, b.lon)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> View {
        View {
            centre: LonLat {
                lon: -81.8,
                lat: 24.55,
            },
            scale: 20_000.0,
            width_px: 800,
            height_px: 600,
            px_per_mm: 4.0,
        }
    }

    #[test]
    fn scale_means_ground_distance_per_screen_millimetre() {
        // At 1:20 000, 4 px (1 mm) span 20 m on the ground. One minute of
        // latitude is about 1843 m here, so it spans about 368.6 px.
        let v = view();
        let (_, y0) = v.to_px(LonLat {
            lon: -81.8,
            lat: 24.55,
        });
        let (_, y1) = v.to_px(LonLat {
            lon: -81.8,
            lat: 24.55 + 1.0 / 60.0,
        });
        let px = y0 - y1;
        assert!((px - 368.6).abs() < 1.0, "{px}");
    }

    #[test]
    fn pixel_round_trip_and_centre() {
        let v = view();
        let c = v.to_lonlat(400.0, 300.0);
        assert!((c.lon - v.centre.lon).abs() < 1e-9 && (c.lat - v.centre.lat).abs() < 1e-9);
        let p = v.to_lonlat(13.0, 577.0);
        let (x, y) = v.to_px(p);
        assert!((x - 13.0).abs() < 1e-6 && (y - 577.0).abs() < 1e-6);
    }

    #[test]
    fn fit_shows_the_whole_box() {
        let b = recdis_model::geometry::BBox::new(24.0, -82.0, 25.0, -80.0);
        let v = View::fit(b, 800, 600, 4.0);
        let shown = v.bbox();
        assert!(shown.south <= 24.0 + 1e-9 && shown.north >= 25.0 - 1e-9);
        assert!(shown.west <= -82.0 + 1e-9 && shown.east >= -80.0 - 1e-9);
        // Tight on the limiting side (here the width).
        assert!((shown.west + 82.0).abs() < 1e-6, "{shown:?}");
    }

    #[test]
    fn zoom_keeps_the_anchor_in_place() {
        let mut v = view();
        let before = v.to_lonlat(100.0, 100.0);
        v.zoom_at(2.0, 100.0, 100.0);
        assert!((v.scale - 10_000.0).abs() < 1e-9);
        let (x, y) = v.to_px(before);
        assert!(
            (x - 100.0).abs() < 1e-3 && (y - 100.0).abs() < 1e-3,
            "{x} {y}"
        );
    }
}
