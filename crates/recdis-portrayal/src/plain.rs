//! A fixed, simple portrayal for Phase 1. Not S-52.

use recdis_model::feature::{Dataset, Feature};
use recdis_model::geometry::Geometry;

use crate::display::{ColourToken, DisplayList, DrawItem, Shape};

/// Mariner settings the plain portrayal uses. The defaults are the S-52
/// defaults (shallow 2 m, safety 30 m, deep 30 m); a small vessel sets the
/// safety contour from its draught.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlainSettings {
    /// Shallow contour in metres.
    pub shallow_contour: f64,
    /// Safety contour in metres.
    pub safety_contour: f64,
    /// Deep contour in metres.
    pub deep_contour: f64,
    /// Draw soundings as dots (figures come with S-52 symbols).
    pub soundings: bool,
}

impl Default for PlainSettings {
    fn default() -> Self {
        Self {
            shallow_contour: 2.0,
            safety_contour: 30.0,
            deep_contour: 30.0,
            soundings: true,
        }
    }
}

impl PlainSettings {
    /// The depth shade for an area whose shallowest depth is `drval1`.
    pub fn depth_shade(&self, drval1: f64) -> ColourToken {
        if drval1 < 0.0 {
            ColourToken::DepthDrying
        } else if drval1 < self.shallow_contour {
            ColourToken::DepthVeryShallow
        } else if drval1 < self.safety_contour {
            ColourToken::DepthMediumShallow
        } else if drval1 < self.deep_contour {
            ColourToken::DepthMediumDeep
        } else {
            ColourToken::DepthDeep
        }
    }
}

/// Draw passes, in order. Each cell is drawn pass by pass, so a finer cell
/// covers a coarser one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Pass {
    Fill,
    Contour,
    Coast,
    Point,
}

const AIDS: [&str; 12] = [
    "BOYLAT", "BOYCAR", "BOYSAW", "BOYSPP", "BOYISD", "BOYINB", "BCNLAT", "BCNCAR", "BCNSAW",
    "BCNSPP", "BCNISD", "LIGHTS",
];
const DANGERS: [&str; 3] = ["UWTROC", "WRECKS", "OBSTRN"];
const COAST: [&str; 2] = ["COALNE", "SLCONS"];
const STRUCTURES: [&str; 3] = ["BRIDGE", "PONTON", "CAUSWY"];

fn fill_colour(f: &Feature, s: &PlainSettings) -> Option<ColourToken> {
    match f.class.as_str() {
        // An unknown DRVAL1 is shaded as the shallowest water, the safe side.
        "DEPARE" | "DRGARE" => Some(
            s.depth_shade(
                f.attribute("DRVAL1")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(-1.0),
            ),
        ),
        "LNDARE" => Some(ColourToken::Land),
        "BUAARE" => Some(ColourToken::BuiltUp),
        "UNSARE" => Some(ColourToken::NoData),
        _ => None,
    }
}

fn line_style(f: &Feature) -> Option<(Pass, ColourToken, f32)> {
    let c = f.class.as_str();
    if c == "DEPCNT" {
        Some((Pass::Contour, ColourToken::DepthContour, 0.2))
    } else if COAST.contains(&c) {
        Some((Pass::Coast, ColourToken::Coastline, 0.3))
    } else if STRUCTURES.contains(&c) {
        Some((Pass::Coast, ColourToken::ChartLine, 0.3))
    } else {
        None
    }
}

fn push_feature(f: &Feature, s: &PlainSettings, pass: Pass, out: &mut Vec<DrawItem>) {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let scamin = f
        .attribute("SCAMIN")
        .and_then(|v| v.as_f64())
        .filter(|v| *v > 0.0)
        .map(|v| v as u32);
    match (&f.geometry, pass) {
        (Geometry::Area(polys), Pass::Fill) => {
            if let Some(colour) = fill_colour(f, s) {
                out.extend(polys.iter().map(|p| DrawItem {
                    colour,
                    scamin,
                    shape: Shape::Area(p.clone()),
                }));
            }
        }
        (Geometry::Area(polys), _) => {
            // Outlines of land areas and structures given as areas.
            if let Some((_, colour, width_mm)) = line_style(f).filter(|(p, ..)| *p == pass) {
                for poly in polys {
                    for ring in std::iter::once(&poly.exterior).chain(&poly.holes) {
                        out.push(DrawItem {
                            colour,
                            scamin,
                            shape: Shape::Line {
                                points: ring.clone(),
                                width_mm,
                                dash: None,
                            },
                        });
                    }
                }
            }
        }
        (Geometry::Lines(lines), _) => {
            if let Some((_, colour, width_mm)) = line_style(f).filter(|(p, ..)| *p == pass) {
                out.extend(lines.iter().map(|l| DrawItem {
                    colour,
                    scamin,
                    shape: Shape::Line {
                        points: l.clone(),
                        width_mm,
                        dash: None,
                    },
                }));
            }
        }
        (Geometry::Point(pos), Pass::Point) => {
            let c = f.class.as_str();
            let style = if AIDS.contains(&c) {
                Some((ColourToken::AidToNavigation, 1.6))
            } else if DANGERS.contains(&c) {
                Some((ColourToken::Danger, 1.2))
            } else {
                None
            };
            if let Some((colour, diameter_mm)) = style {
                out.push(DrawItem {
                    colour,
                    scamin,
                    shape: Shape::Dot {
                        pos: *pos,
                        diameter_mm,
                    },
                });
            }
        }
        (Geometry::Soundings(snd), Pass::Point) if s.soundings => {
            out.extend(snd.iter().map(|x| DrawItem {
                colour: ColourToken::Sounding,
                scamin,
                shape: Shape::Dot {
                    pos: x.pos,
                    diameter_mm: 0.5,
                },
            }));
        }
        _ => {}
    }
}

/// Portrays cells, given coarsest first, into one display list.
pub fn portray(cells: &[&Dataset], settings: &PlainSettings) -> DisplayList {
    let mut items = Vec::new();
    for d in cells {
        for pass in [Pass::Fill, Pass::Contour, Pass::Coast, Pass::Point] {
            // Skin-of-earth areas first, so other areas lie over them.
            if pass == Pass::Fill {
                for f in d.features.iter().filter(|f| f.skin_of_earth) {
                    push_feature(f, settings, pass, &mut items);
                }
                for f in d.features.iter().filter(|f| !f.skin_of_earth) {
                    push_feature(f, settings, pass, &mut items);
                }
            } else {
                for f in &d.features {
                    push_feature(f, settings, pass, &mut items);
                }
            }
        }
    }
    DisplayList { items }
}

#[cfg(test)]
mod tests {
    use super::*;
    use recdis_model::feature::{Attribute, AttributeValue, Primitive};
    use recdis_model::geometry::{LonLat, Polygon};

    fn square() -> Polygon {
        let p = |lon, lat| LonLat { lon, lat };
        Polygon {
            exterior: vec![
                p(0.0, 0.0),
                p(1.0, 0.0),
                p(1.0, 1.0),
                p(0.0, 1.0),
                p(0.0, 0.0),
            ],
            holes: Vec::new(),
        }
    }

    fn feature(class: &str, attrs: &[(&str, AttributeValue)], geometry: Geometry) -> Feature {
        Feature {
            id: None,
            class: class.into(),
            primitive: Primitive::Area,
            skin_of_earth: true,
            attributes: attrs
                .iter()
                .map(|(c, v)| Attribute {
                    code: (*c).into(),
                    value: v.clone(),
                })
                .collect(),
            geometry,
            relations: Vec::new(),
            boundary: None,
        }
    }

    #[test]
    fn depth_shades_follow_the_mariners_contours() {
        let s = PlainSettings {
            shallow_contour: 2.0,
            safety_contour: 5.0,
            deep_contour: 20.0,
            soundings: true,
        };
        assert_eq!(s.depth_shade(-0.5), ColourToken::DepthDrying);
        assert_eq!(s.depth_shade(1.0), ColourToken::DepthVeryShallow);
        assert_eq!(s.depth_shade(2.0), ColourToken::DepthMediumShallow);
        assert_eq!(s.depth_shade(5.0), ColourToken::DepthMediumDeep);
        assert_eq!(s.depth_shade(20.0), ColourToken::DepthDeep);
    }

    #[test]
    fn unknown_depth_is_shaded_shallow() {
        let f = feature(
            "DEPARE",
            &[("DRVAL1", AttributeValue::Unknown)],
            Geometry::Area(vec![square()]),
        );
        assert_eq!(
            fill_colour(&f, &PlainSettings::default()),
            Some(ColourToken::DepthDrying)
        );
    }

    #[test]
    fn fills_come_before_lines_and_points() {
        let ds = Dataset {
            name: "T".into(),
            edition: 1,
            update: 0,
            issue_date: String::new(),
            usage: None,
            compilation_scale: 0,
            bbox: None,
            features: vec![
                feature(
                    "BOYLAT",
                    &[],
                    Geometry::Point(LonLat { lon: 0.5, lat: 0.5 }),
                ),
                feature("COALNE", &[], Geometry::Lines(vec![square().exterior])),
                feature(
                    "DEPARE",
                    &[("DRVAL1", AttributeValue::Real(10.0))],
                    Geometry::Area(vec![square()]),
                ),
            ],
        };
        let dl = portray(&[&ds], &PlainSettings::default());
        let kinds: Vec<_> = dl
            .items
            .iter()
            .map(|i| match i.shape {
                Shape::Area(_) | Shape::Pattern { .. } => 'a',
                Shape::Line { .. } => 'l',
                Shape::Dot { .. } | Shape::Glyph { .. } | Shape::LineGlyphs { .. } => 'p',
            })
            .collect();
        assert_eq!(kinds, vec!['a', 'l', 'p']);
    }
}
