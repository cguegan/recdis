//! Mariner settings (S-52 Part I, section 14 and the "mariner's selection"
//! parameters of the conditional symbology procedures).

use crate::display::Palette;

/// Display categories (S-52 Part I 14.2; IMO performance standard). The
/// base display cannot be removed; standard adds to it; other adds the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum DisplayCategory {
    /// Display base: always shown.
    Base,
    /// Standard display: shown when the chart is first displayed.
    #[default]
    Standard,
    /// All other information.
    Other,
}

/// How point features are symbolised (the look-up table choice).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PointStyle {
    /// Simplified symbols (look-up table `SIMPLIFIED`).
    Simplified,
    /// Traditional paper chart symbols (`PAPER_CHART`).
    #[default]
    PaperChart,
}

/// How area boundaries are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BoundaryStyle {
    /// Plain lines (`PLAIN_BOUNDARIES`).
    #[default]
    Plain,
    /// Symbolised lines (`SYMBOLIZED_BOUNDARIES`).
    Symbolized,
}

/// The settings a mariner can change. Defaults follow S-52: safety contour
/// 30 m, shallow 2 m, deep 30 m, safety depth 30 m, four depth shades,
/// standard display, day palette.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarinerSettings {
    /// Safety contour in metres. Contours at or deeper than this, and the
    /// shading boundary, follow it.
    pub safety_contour: f64,
    /// Shallow contour in metres (four-shade mode only).
    pub shallow_contour: f64,
    /// Deep contour in metres (four-shade mode only).
    pub deep_contour: f64,
    /// Safety depth in metres: soundings shallower than this are drawn bold.
    pub safety_depth: f64,
    /// Two depth shades instead of four.
    pub two_shades: bool,
    /// Pattern shallow water (DIAMOND1) as well as shading it.
    pub shallow_pattern: bool,
    /// Highest display category shown.
    pub category: DisplayCategory,
    /// Point symbol style.
    pub points: PointStyle,
    /// Area boundary style.
    pub boundaries: BoundaryStyle,
    /// Colour scheme.
    pub palette: Palette,
    /// Show isolated dangers in water deeper than the safety contour too.
    pub isolated_dangers_in_deep_water: bool,
    /// Show full-length light sector lines instead of 25 mm legs.
    pub full_light_sectors: bool,
    /// Show text (names, light descriptions, notes).
    pub text: bool,
    /// Draw features whose SCAMIN is smaller than the display scale.
    pub ignore_scamin: bool,
}

impl Default for MarinerSettings {
    fn default() -> Self {
        Self {
            safety_contour: 30.0,
            shallow_contour: 2.0,
            deep_contour: 30.0,
            safety_depth: 30.0,
            two_shades: false,
            shallow_pattern: false,
            category: DisplayCategory::Standard,
            points: PointStyle::PaperChart,
            boundaries: BoundaryStyle::Plain,
            palette: Palette::Day,
            isolated_dangers_in_deep_water: false,
            full_light_sectors: false,
            text: true,
            ignore_scamin: false,
        }
    }
}

impl MarinerSettings {
    /// Settings for a vessel: the safety contour and depth from her draught
    /// and an under-keel allowance (squat and margin), in metres.
    pub fn for_draught(draught: f64, allowance: f64) -> Self {
        let safe = draught + allowance;
        Self {
            safety_contour: safe,
            safety_depth: safe,
            deep_contour: safe.max(30.0),
            ..Self::default()
        }
    }

    /// Whether features of a display category are shown.
    pub fn shows(&self, category: DisplayCategory) -> bool {
        category <= self.category
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories_nest() {
        let s = MarinerSettings::default();
        assert!(s.shows(DisplayCategory::Base) && s.shows(DisplayCategory::Standard));
        assert!(!s.shows(DisplayCategory::Other));
        let yacht = MarinerSettings::for_draught(3.2, 1.8);
        assert!((yacht.safety_contour - 5.0).abs() < 1e-9);
        assert!((yacht.deep_contour - 30.0).abs() < 1e-9);
    }
}
