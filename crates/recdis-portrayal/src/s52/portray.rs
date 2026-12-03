//! S-52 portrayal of cells into a display list.

use recdis_model::feature::{Dataset, Feature};
use recdis_model::geometry::{Geometry, LonLat};

use super::csp::{self, CellContext};
use std::collections::HashMap;
use std::sync::Arc;

use super::instruction::{Instruction, LinePattern, Rotation, TextSource, TextStyle};
use super::library::Library;
use super::lookup::Table;
use super::settings::MarinerSettings;
use super::symbols::Symbol;
use super::text;
use crate::display::{ColourToken, Dash, DisplayList, DrawItem, Palette, Rgba, Shape};

/// Body size of sounding figures, mm.
const SOUNDING_MM: f32 = 3.0;

/// One unit of `LS` width in millimetres (S-52: 0.32 mm).
const LINE_UNIT_MM: f32 = 0.32;

/// Drawing order inside one priority: areas, then lines, then points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    Area,
    Line,
    Point,
}

pub(crate) fn resolve(lib: &Library, token: &str, transparency: u8) -> ColourToken {
    let alpha = match transparency {
        0 => 255,
        1 => 191,
        2 => 128,
        _ => 64,
    };
    let get = |p| {
        let mut c = lib
            .colours
            .get(token, p)
            .unwrap_or(Rgba([0xff, 0x00, 0xff, 0xff]));
        c.0[3] = alpha;
        c
    };
    ColourToken::Fixed([get(Palette::Day), get(Palette::Dusk), get(Palette::Night)])
}

fn scamin(f: &Feature) -> Option<u32> {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    f.attribute("SCAMIN")
        .and_then(|v| v.as_f64())
        .filter(|v| *v > 0.0)
        .map(|v| v as u32)
}

/// Line work of a feature: line strings, the visible parts of an area's
/// boundary when some are hidden, or else the rings of areas.
fn lines(f: &Feature) -> Vec<&Vec<LonLat>> {
    if let Some(b) = &f.boundary {
        return b.iter().collect();
    }
    match &f.geometry {
        Geometry::Lines(l) => l.iter().collect(),
        Geometry::Area(polys) => polys
            .iter()
            .flat_map(|p| std::iter::once(&p.exterior).chain(&p.holes))
            .collect(),
        _ => Vec::new(),
    }
}

/// A placeholder for a point symbol until the symbol library is drawn:
/// a dot with a colour and size by kind.
fn symbol_dot(name: &str) -> (&'static str, f32) {
    match name {
        "SOUNDS" => ("SNDG2", 0.6),
        "SOUNDG" => ("SNDG1", 0.5),
        "QUESMRK1" => ("CHMGD", 1.2),
        _ => ("CHBLK", 1.4),
    }
}

struct Painter<'a> {
    lib: &'a Library,
    /// Items with their priority, rank and whether they are text.
    items: Vec<(u8, Rank, DrawItem, bool)>,
    /// Symbols built for this display list, shared by every use.
    built: HashMap<String, Option<Arc<Symbol>>>,
    /// Draw text.
    text: bool,
    /// Largest scale symbols along lines are laid out for.
    finest_scale: u32,
}

/// The middle of a ring's bounding box, for a symbol on an area.
fn centre(ring: &[LonLat]) -> Option<LonLat> {
    let first = ring.first()?;
    let (mut w, mut e, mut s, mut n) = (first.lon, first.lon, first.lat, first.lat);
    for p in ring {
        w = w.min(p.lon);
        e = e.max(p.lon);
        s = s.min(p.lat);
        n = n.max(p.lat);
    }
    Some(LonLat {
        lon: (w + e) / 2.0,
        lat: (s + n) / 2.0,
    })
}

impl Painter<'_> {
    fn text(&mut self, f: &Feature, priority: u8, t: &str, style: &TextStyle, sc: Option<u32>) {
        let pos = match &f.geometry {
            Geometry::Point(p) => Some(*p),
            Geometry::Area(polys) => polys.first().and_then(|p| centre(&p.exterior)),
            Geometry::Lines(l) => l.first().and_then(|l| l.get(l.len() / 2)).copied(),
            _ => None,
        };
        let Some(pos) = pos else { return };
        // CHARS: style, weight, width, then the body size in points.
        let size_pt: f32 = style
            .chars
            .get(3..)
            .and_then(|v| v.parse().ok())
            .unwrap_or(10.0);
        let size_mm = size_pt * text::MM_PER_PT;
        let h = match style.hjust {
            2 => text::HAlign::Right,
            3 => text::HAlign::Left,
            _ => text::HAlign::Centre,
        };
        let v = match style.vjust {
            1 => text::VAlign::Bottom,
            3 => text::VAlign::Top,
            _ => text::VAlign::Centre,
        };
        // Offsets are in body sizes, y down on the screen.
        #[allow(clippy::cast_precision_loss)]
        let offset = [
            style.x_offset as f32 * size_mm,
            -(style.y_offset as f32) * size_mm,
        ];
        let glyph = Arc::new(text::layout(t, size_mm, h, v, offset));
        let c = resolve(self.lib, &style.colour, 0);
        self.push(
            priority,
            Rank::Point,
            c,
            sc,
            Shape::Glyph {
                pos,
                rotation_deg: 0.0,
                glyph,
            },
        );
        if let Some(last) = self.items.last_mut() {
            last.3 = true;
        }
    }

    fn symbol(&mut self, name: &str) -> Option<Arc<Symbol>> {
        let lib = self.lib;
        self.built
            .entry(name.to_string())
            .or_insert_with(|| lib.symbol(name).map(|s| Arc::new(s.into_owned())))
            .clone()
    }

    fn push(
        &mut self,
        priority: u8,
        rank: Rank,
        colour: ColourToken,
        scamin: Option<u32>,
        shape: Shape,
    ) {
        self.items.push((
            priority,
            rank,
            DrawItem {
                colour,
                scamin,
                shape,
            },
            false,
        ));
    }

    fn draw(&mut self, f: &Feature, priority: u8, ins: &Instruction, sc: Option<u32>) {
        match ins {
            Instruction::AreaColour {
                colour,
                transparency,
            } => {
                if let Geometry::Area(polys) = &f.geometry {
                    let c = resolve(self.lib, colour, *transparency);
                    for p in polys {
                        self.push(priority, Rank::Area, c, sc, Shape::Area(p.clone()));
                    }
                }
            }
            Instruction::SimpleLine {
                pattern,
                width,
                colour,
            } => {
                let dash = match pattern {
                    LinePattern::Solid => None,
                    LinePattern::Dash => Some(Dash::DASHED),
                    LinePattern::Dot => Some(Dash::DOTTED),
                };
                let c = resolve(self.lib, colour, 0);
                for l in lines(f) {
                    self.push(
                        priority,
                        Rank::Line,
                        c,
                        sc,
                        Shape::Line {
                            points: l.clone(),
                            width_mm: f32::from(*width) * LINE_UNIT_MM,
                            dash,
                        },
                    );
                }
            }
            Instruction::AreaPattern { name, .. } => {
                if let (Geometry::Area(polys), Some(p)) = (&f.geometry, self.lib.patterns.get(name))
                {
                    let c = resolve(self.lib, &p.colour, 0);
                    for poly in polys {
                        self.push(
                            priority,
                            Rank::Area,
                            c,
                            sc,
                            Shape::Pattern {
                                area: poly.clone(),
                                hatch: p.hatch,
                            },
                        );
                    }
                }
            }
            Instruction::Leg {
                bearing_deg,
                length_nm,
            } => {
                let Geometry::Point(p) = &f.geometry else {
                    return;
                };
                let c = resolve(self.lib, "CHBLK", 0);
                self.push(
                    priority,
                    Rank::Line,
                    c,
                    sc,
                    Shape::Line {
                        points: leg(*p, *bearing_deg, *length_nm),
                        width_mm: LINE_UNIT_MM,
                        dash: Some(Dash::DASHED),
                    },
                );
            }
            Instruction::ComplexLine { name } => {
                // Drawn with the simple lines its style is made of, then
                // its symbol repeated along the line.
                if let Some(style) = self.lib.line_styles.get(name) {
                    for i in style.clone() {
                        self.draw(f, priority, &i, sc);
                    }
                }
                let Some(ls) = self.lib.line_symbols.get(name).cloned() else {
                    return;
                };
                let Some(sym) = self.symbol(&ls.symbol) else {
                    return;
                };
                for points in inside_left(f) {
                    for (token, transparency, glyph) in &sym.parts {
                        let c = resolve(self.lib, token, *transparency);
                        self.push(
                            priority,
                            Rank::Line,
                            c,
                            sc,
                            Shape::LineGlyphs {
                                points: points.clone(),
                                glyph: Arc::clone(glyph),
                                spacing_mm: ls.spacing_mm,
                                finest_scale: self.finest_scale,
                            },
                        );
                    }
                }
            }
            Instruction::Symbol { name, rotation } => {
                let pos = match &f.geometry {
                    Geometry::Point(p) => Some(*p),
                    Geometry::Area(polys) => polys.first().and_then(|p| centre(&p.exterior)),
                    _ => None,
                };
                let Some(pos) = pos else { return };
                #[allow(clippy::cast_possible_truncation)]
                let rotation_deg = match rotation {
                    Some(Rotation::Degrees(d)) => *d as f32,
                    Some(Rotation::Attribute(a)) => {
                        f.attribute(a).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32
                    }
                    None => 0.0,
                };
                if let Some(sym) = self.symbol(name) {
                    for (token, transparency, glyph) in &sym.parts {
                        let c = resolve(self.lib, token, *transparency);
                        self.push(
                            priority,
                            Rank::Point,
                            c,
                            sc,
                            Shape::Glyph {
                                pos,
                                rotation_deg,
                                glyph: Arc::clone(glyph),
                            },
                        );
                    }
                } else {
                    // A symbol the library lacks: a dot, so the feature is seen.
                    let (colour, diameter_mm) = symbol_dot(name);
                    let c = resolve(self.lib, colour, 0);
                    self.push(
                        priority,
                        Rank::Point,
                        c,
                        sc,
                        Shape::Dot { pos, diameter_mm },
                    );
                }
            }
            Instruction::Text {
                text: source,
                style,
            } if self.text => {
                let t = match source {
                    TextSource::Literal(t) => Some(t.clone()),
                    TextSource::Attribute(a) => f.attribute(a).map(ToString::to_string),
                };
                if let Some(t) = t.filter(|t| !t.trim().is_empty()) {
                    self.text(f, priority, &t, style, sc);
                }
            }
            Instruction::FormattedText {
                format,
                attributes,
                style,
            } if self.text => {
                let values: Vec<Option<String>> = attributes
                    .iter()
                    .map(|a| f.attribute(a).map(ToString::to_string))
                    .collect();
                if let Some(t) = text::printf(format, &values).filter(|t| !t.trim().is_empty()) {
                    self.text(f, priority, &t, style, sc);
                }
            }
            // Patterns and complex lines come next.
            _ => {}
        }
    }
}

/// Portrays cells, given coarsest first, into one display list. Within a
/// cell items are drawn by S-52 drawing priority; each cell is drawn over
/// the coarser ones before it.
pub fn portray(cells: &[&Dataset], lib: &Library, s: &MarinerSettings) -> DisplayList {
    let mut out = Vec::new();
    let mut labels = Vec::new();
    for cell in cells {
        let ctx = CellContext::new(cell, s);
        let mut p = Painter {
            lib,
            items: Vec::new(),
            built: HashMap::new(),
            text: s.text,
            finest_scale: (cell.compilation_scale / 4).max(1000),
        };
        for f in &cell.features {
            let sc = if s.ignore_scamin { None } else { scamin(f) };
            if let Geometry::Soundings(snd) = &f.geometry {
                if s.shows(super::settings::DisplayCategory::Other) {
                    for x in snd {
                        // Soundings at or shallower than the safety depth
                        // stand out (SOUNDG03).
                        let token = if x.depth <= s.safety_depth {
                            "SNDG2"
                        } else {
                            "SNDG1"
                        };
                        let c = resolve(lib, token, 0);
                        let glyph = Arc::new(text::sounding(x.depth, SOUNDING_MM));
                        p.push(
                            6,
                            Rank::Point,
                            c,
                            sc,
                            Shape::Glyph {
                                pos: x.pos,
                                rotation_deg: 0.0,
                                glyph,
                            },
                        );
                    }
                }
                continue;
            }
            let Some(table) = Table::for_feature(f.primitive, s) else {
                continue;
            };
            let Some(entry) = lib.lookup.find(f, table) else {
                continue;
            };
            let mut category = entry.category;
            let mut instructions = Vec::new();
            for ins in &entry.instructions {
                if let Instruction::Conditional { name } = ins {
                    if let Some(o) = csp::run(name, f, s, &ctx) {
                        category = o.category.unwrap_or(category);
                        instructions.extend(o.instructions);
                    }
                } else {
                    instructions.push(ins.clone());
                }
            }
            if !s.shows(category) {
                continue;
            }
            for i in &instructions {
                p.draw(f, entry.priority, i, sc);
            }
        }
        p.items.sort_by_key(|(pr, rank, _, _)| (*pr, *rank));
        for (pr, _, item, label) in p.items {
            if label {
                labels.push((out.len(), pr));
            }
            out.push(item);
        }
    }
    super::declutter::declutter(&mut out, &labels);
    DisplayList { items: out }
}

/// The lines of a feature for symbols along them: line features as they
/// are, area rings turned so the area's inside is on the left (exterior
/// rings anticlockwise, holes clockwise).
fn inside_left(f: &Feature) -> Vec<Vec<LonLat>> {
    if let Some(b) = &f.boundary {
        // S-57 boundaries have the area on their right.
        return b
            .iter()
            .map(|l| l.iter().rev().copied().collect())
            .collect();
    }
    let g = &f.geometry;
    fn signed_area(r: &[LonLat]) -> f64 {
        r.iter()
            .zip(r.iter().cycle().skip(1))
            .map(|(a, b)| a.lon * b.lat - b.lon * a.lat)
            .sum::<f64>()
            / 2.0
    }
    let turned = |r: &Vec<LonLat>, anticlockwise: bool| {
        let mut r = r.clone();
        if (signed_area(&r) > 0.0) != anticlockwise {
            r.reverse();
        }
        r
    };
    match g {
        Geometry::Lines(lines) => lines.clone(),
        Geometry::Area(polys) => polys
            .iter()
            .flat_map(|p| {
                std::iter::once(turned(&p.exterior, true))
                    .chain(p.holes.iter().map(|h| turned(h, false)))
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Points along a rhumb line from `from` on a true bearing for a distance
/// in nautical miles: close enough to a great circle over a light's
/// range. Several points, so the line stays straight on the chart.
fn leg(from: LonLat, bearing_deg: f64, length_nm: f64) -> Vec<LonLat> {
    let (sin, cos) = bearing_deg.to_radians().sin_cos();
    let n = 8;
    (0..=n)
        .map(|i| {
            let d = length_nm * f64::from(i) / f64::from(n) / 60.0;
            let lat = from.lat + d * cos;
            let k = from.lat.to_radians().cos().max(0.01);
            LonLat {
                lon: from.lon + d * sin / k,
                lat,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::s52::settings::DisplayCategory;
    use recdis_model::feature::{Attribute, AttributeValue, Primitive};
    use recdis_model::geometry::{Polygon, Sounding};

    fn square(a: f64, b: f64) -> Polygon {
        let p = |lon, lat| LonLat { lon, lat };
        Polygon {
            exterior: vec![p(a, a), p(b, a), p(b, b), p(a, b), p(a, a)],
            holes: Vec::new(),
        }
    }

    fn feature(
        class: &str,
        primitive: Primitive,
        attrs: &[(&str, f64)],
        geometry: Geometry,
    ) -> Feature {
        Feature {
            id: None,
            class: class.into(),
            primitive,
            skin_of_earth: false,
            attributes: attrs
                .iter()
                .map(|(c, v)| Attribute {
                    code: (*c).into(),
                    value: AttributeValue::Real(*v),
                })
                .collect(),
            geometry,
            relations: Vec::new(),
            boundary: None,
        }
    }

    fn cell() -> Dataset {
        Dataset {
            name: "T".into(),
            edition: 1,
            update: 0,
            issue_date: String::new(),
            usage: None,
            compilation_scale: 0,
            bbox: None,
            features: vec![
                feature(
                    "UNKOBJ",
                    Primitive::Point,
                    &[],
                    Geometry::Point(LonLat { lon: 0.5, lat: 0.5 }),
                ),
                feature(
                    "COALNE",
                    Primitive::Line,
                    &[],
                    Geometry::Lines(vec![square(0.0, 1.0).exterior]),
                ),
                feature(
                    "DEPCNT",
                    Primitive::Line,
                    &[("VALDCO", 30.0)],
                    Geometry::Lines(vec![square(0.2, 0.8).exterior]),
                ),
                feature(
                    "DEPCNT",
                    Primitive::Line,
                    &[("VALDCO", 10.0)],
                    Geometry::Lines(vec![square(0.3, 0.7).exterior]),
                ),
                feature(
                    "LNDARE",
                    Primitive::Area,
                    &[],
                    Geometry::Area(vec![square(0.0, 0.1)]),
                ),
                feature(
                    "DEPARE",
                    Primitive::Area,
                    &[("DRVAL1", 5.0), ("DRVAL2", 10.0)],
                    Geometry::Area(vec![square(0.0, 1.0)]),
                ),
                feature(
                    "SOUNDG",
                    Primitive::Point,
                    &[],
                    Geometry::Soundings(vec![Sounding {
                        pos: LonLat { lon: 0.4, lat: 0.4 },
                        depth: 4.2,
                    }]),
                ),
            ],
        }
    }

    fn kinds(l: &DisplayList) -> String {
        l.items
            .iter()
            .map(|i| match &i.shape {
                Shape::Area(_) | Shape::Pattern { .. } => 'a',
                Shape::Line { width_mm, .. } if *width_mm > 0.5 => 'L',
                Shape::Line { .. } => 'l',
                Shape::Dot { .. } | Shape::Glyph { .. } | Shape::LineGlyphs { .. } => 'p',
            })
            .collect()
    }

    #[test]
    fn priorities_categories_and_safety_contour() {
        let lib = Library::builtin();
        let s = MarinerSettings {
            safety_contour: 20.0,
            ..MarinerSettings::default()
        };
        // Standard display: depth area (1), land (2), safety contour at
        // 30 m (5, bold, base) and coastline (7); the unknown object is in
        // "other".
        assert_eq!(kinds(&portray(&[&cell()], &lib, &s)), "aaLl");
        // Other adds the 10 m contour and the sounding.
        let all = MarinerSettings {
            category: DisplayCategory::Other,
            ..s
        };
        assert_eq!(kinds(&portray(&[&cell()], &lib, &all)), "aaLlppl");
        // The 5-10 m area is inside a 20 m safety contour: medium shallow.
        let list = portray(&[&cell()], &lib, &s);
        let ColourToken::Fixed(c) = list.items[0].colour else {
            panic!("not fixed")
        };
        assert_eq!(Some(c[0]), lib.colours.get("DEPMS", Palette::Day));
    }

    #[test]
    fn area_rings_turn_inside_to_the_left() {
        use recdis_model::geometry::Polygon;
        let p = |lon, lat| LonLat { lon, lat };
        // Clockwise exterior, anticlockwise hole: both get turned.
        let poly = Polygon {
            exterior: vec![p(0.0, 0.0), p(0.0, 1.0), p(1.0, 1.0), p(1.0, 0.0)],
            holes: vec![vec![p(0.4, 0.4), p(0.6, 0.4), p(0.6, 0.6), p(0.4, 0.6)]],
        };
        let rings = inside_left(&feature(
            "RESARE",
            Primitive::Area,
            &[],
            Geometry::Area(vec![poly]),
        ));
        // Exterior now runs east along the bottom edge first (anticlockwise).
        assert_eq!(rings[0][0], p(1.0, 0.0));
        assert_eq!(rings[0][1], p(1.0, 1.0));
        // Hole runs clockwise.
        assert_eq!(rings[1][1], p(0.6, 0.6));
    }

    #[test]
    fn hidden_edges_are_not_drawn() {
        let mut f = feature(
            "RESARE",
            Primitive::Area,
            &[],
            Geometry::Area(vec![square(0.0, 1.0)]),
        );
        let p = |lon, lat| LonLat { lon, lat };
        // Only the west side shows; S-57 runs it with the area on its
        // right, so northward.
        f.boundary = Some(vec![vec![p(0.0, 0.0), p(0.0, 1.0)]]);
        let l = lines(&f);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].len(), 2);
        // Turned for symbols: the area (east) on the left, so southward.
        assert_eq!(inside_left(&f)[0][0], p(0.0, 1.0));
    }
}
