//! The display list: what to draw, in drawing order, in geographic
//! coordinates and physical sizes. Renderers project and scale it.

use std::sync::Arc;

use recdis_model::geometry::{LonLat, Polygon};

/// A colour role. Renderers turn it into a colour through a [`Palette`], so
/// day, dusk and night only swap the palette (REQ-DISP-002).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColourToken {
    /// Screen background outside chart data.
    NoData,
    /// Drying area (depth below zero).
    DepthDrying,
    /// Water shallower than the shallow contour.
    DepthVeryShallow,
    /// Between the shallow and the safety contour.
    DepthMediumShallow,
    /// Between the safety and the deep contour.
    DepthMediumDeep,
    /// Deeper than the deep contour.
    DepthDeep,
    /// Land.
    Land,
    /// Built-up area.
    BuiltUp,
    /// Coastline and shoreline constructions.
    Coastline,
    /// Depth contours.
    DepthContour,
    /// Other chart lines (bridges, pontoons).
    ChartLine,
    /// Buoys, beacons and lights.
    AidToNavigation,
    /// Isolated dangers: rocks, wrecks, obstructions.
    Danger,
    /// Soundings.
    Sounding,
    /// A colour already looked up in a portrayal library's colour tables:
    /// day, dusk and night, with any transparency in the alpha channel.
    Fixed([Rgba; 3]),
}

/// An 8-bit sRGB colour with alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgba(pub [u8; 4]);

/// A colour table. The colours of the plain portrayal are placeholders
/// chosen to look familiar; S-52 colour tables replace them in Phase 2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Palette {
    /// Bright daylight.
    #[default]
    Day,
    /// Dusk: darker, lower contrast.
    Dusk,
    /// Night: very dark, to keep night vision.
    Night,
}

impl Palette {
    /// The colour of a role in this palette.
    pub fn colour(self, t: ColourToken) -> Rgba {
        use ColourToken as T;
        if let T::Fixed(c) = t {
            return c[match self {
                Self::Day => 0,
                Self::Dusk => 1,
                Self::Night => 2,
            }];
        }
        let day = match t {
            T::Fixed(_) => unreachable!("handled above"),
            T::NoData => [0x9a, 0x9a, 0x9a],
            T::DepthDrying => [0x8c, 0xbf, 0x8c],
            T::DepthVeryShallow => [0x73, 0xb6, 0xef],
            T::DepthMediumShallow => [0x98, 0xc5, 0xf2],
            T::DepthMediumDeep => [0xba, 0xd5, 0xe1],
            T::DepthDeep => [0xd4, 0xea, 0xee],
            T::Land => [0xc9, 0xb9, 0x7a],
            T::BuiltUp => [0xb4, 0x9a, 0x5c],
            T::Coastline => [0x4d, 0x4d, 0x4d],
            T::DepthContour => [0x76, 0x89, 0x95],
            T::ChartLine => [0x5a, 0x5a, 0x5a],
            T::AidToNavigation => [0xb5, 0x2f, 0xa5],
            T::Danger => [0x1c, 0x1c, 0x1c],
            T::Sounding => [0x76, 0x89, 0x95],
        };
        let [r, g, b] = match self {
            Self::Day => day,
            Self::Dusk => day.map(|c| (u16::from(c) * 55 / 100) as u8),
            Self::Night => day.map(|c| (u16::from(c) * 18 / 100) as u8),
        };
        Rgba([r, g, b, 0xff])
    }
}

/// A stroked line of a glyph.
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphStroke {
    /// Points in millimetres.
    pub points: Vec<[f32; 2]>,
    /// Line width in millimetres.
    pub width_mm: f32,
    /// Joins the last point to the first.
    pub closed: bool,
}

/// One colour of a symbol, drawn at a fixed size on the screen: shapes in
/// millimetres, x right and y up, around the symbol's pivot point.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Glyph {
    /// Filled areas; each is a set of rings filled even-odd.
    pub fills: Vec<Vec<Vec<[f32; 2]>>>,
    /// Lines.
    pub strokes: Vec<GlyphStroke>,
}

/// The geometry of one draw item.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    /// A filled polygon with holes.
    Area(Polygon),
    /// A line of a given width in millimetres on the screen.
    Line {
        /// Points of the line.
        points: Vec<LonLat>,
        /// Width in millimetres.
        width_mm: f32,
        /// Dashes in millimetres on the screen, `None` for a solid line.
        dash: Option<Dash>,
    },
    /// A symbol part at a position, rotated clockwise by degrees from
    /// north (screen up while the chart is north up). Shared glyphs let
    /// renderers tessellate each symbol once.
    Glyph {
        /// Pivot position.
        pos: LonLat,
        /// Rotation in degrees, clockwise.
        rotation_deg: f32,
        /// Shapes.
        glyph: Arc<Glyph>,
    },
    /// An area filled with a pattern (hatching or dots) in one colour, its
    /// spacing kept in millimetres on the screen.
    Pattern {
        /// The area.
        area: Polygon,
        /// The pattern.
        hatch: Hatch,
    },
    /// A symbol repeated along a line, its spacing kept in millimetres on
    /// the screen, each copy turned to the line's direction: the symbol's
    /// x axis along the line, its y axis to the left of it. Area
    /// boundaries come with the area's inside on the left.
    LineGlyphs {
        /// Points of the line.
        points: Vec<LonLat>,
        /// The symbol part.
        glyph: Arc<Glyph>,
        /// Distance between copies, mm.
        spacing_mm: f32,
        /// Largest display scale (smallest denominator) the copies are
        /// laid out for; at larger scales they spread further apart. Keeps
        /// the count down: the cell's compilation scale over 4 is enough.
        finest_scale: u32,
    },
    /// A filled dot of a given diameter in millimetres on the screen.
    Dot {
        /// Centre.
        pos: LonLat,
        /// Diameter in millimetres.
        diameter_mm: f32,
    },
}

/// A dash pattern in millimetres on the screen: `on` drawn, then `off`
/// left out, repeating along the line. Renderers keep these sizes at
/// every display scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dash {
    /// Length drawn, mm.
    pub on_mm: f32,
    /// Gap, mm.
    pub off_mm: f32,
}

impl Dash {
    /// S-52 dashed lines: 3.6 mm dashes, 1.8 mm gaps.
    pub const DASHED: Self = Self {
        on_mm: 3.6,
        off_mm: 1.8,
    };
    /// S-52 dotted lines: 0.6 mm dots, 1.2 mm gaps.
    pub const DOTTED: Self = Self {
        on_mm: 0.6,
        off_mm: 1.2,
    };
}

/// What an area pattern draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HatchKind {
    /// Lines rising to the right at 45 degrees.
    Diagonal,
    /// Diagonal lines both ways.
    Cross,
    /// Dots on a square grid.
    Dots,
}

/// An area pattern in millimetres on the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hatch {
    /// What it draws.
    pub kind: HatchKind,
    /// Distance between lines or dots, mm.
    pub spacing_mm: f32,
    /// Line width or dot diameter, mm.
    pub width_mm: f32,
}

/// One thing to draw.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawItem {
    /// Colour role.
    pub colour: ColourToken,
    /// Smallest display scale at which the item is shown (S-57 SCAMIN, the
    /// denominator). `None` shows it at every scale. Renderers apply it at
    /// draw time, so zooming needs no new display list.
    pub scamin: Option<u32>,
    /// Geometry.
    pub shape: Shape,
}

/// Draw items in drawing order: later items are drawn over earlier ones.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DisplayList {
    /// The items.
    pub items: Vec<DrawItem>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn night_is_darker_than_day() {
        for t in [ColourToken::DepthDeep, ColourToken::Land] {
            let d = Palette::Day.colour(t).0;
            let n = Palette::Night.colour(t).0;
            assert!(n[..3].iter().zip(&d[..3]).all(|(n, d)| n < d));
        }
    }
}
