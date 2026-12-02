//! S-52 portrayal of cells into a display list.

use recdis_model::feature::{Dataset, Feature};
use recdis_model::geometry::{Geometry, LonLat};

use super::csp::{self, CellContext};
use std::collections::HashMap;
use std::sync::Arc;

use super::instruction::{Instruction, Rotation};
use super::library::Library;
use super::lookup::Table;
use super::settings::MarinerSettings;
use super::symbols::Symbol;
use crate::display::{ColourToken, DisplayList, DrawItem, Palette, Rgba, Shape};

/// One unit of `LS` width in millimetres (S-52: 0.32 mm).
const LINE_UNIT_MM: f32 = 0.32;

/// Drawing order inside one priority: areas, then lines, then points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    Area,
    Line,
    Point,
}

fn resolve(lib: &Library, token: &str, transparency: u8) -> ColourToken {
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

/// Line work of a feature: line strings, or the rings of areas.
fn lines(g: &Geometry) -> Vec<&Vec<LonLat>> {
    match g {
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
    items: Vec<(u8, Rank, DrawItem)>,
    /// Symbols built for this display list, shared by every use.
    built: HashMap<String, Option<Arc<Symbol>>>,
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
            Instruction::SimpleLine { width, colour, .. } => {
                // Dashes and dots come with the line style renderer.
                let c = resolve(self.lib, colour, 0);
                for l in lines(&f.geometry) {
                    self.push(
                        priority,
                        Rank::Line,
                        c,
                        sc,
                        Shape::Line {
                            points: l.clone(),
                            width_mm: f32::from(*width) * LINE_UNIT_MM,
                        },
                    );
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
            // Patterns, complex lines and text come with the symbol renderer.
            _ => {}
        }
    }
}

/// Portrays cells, given coarsest first, into one display list. Within a
/// cell items are drawn by S-52 drawing priority; each cell is drawn over
/// the coarser ones before it.
pub fn portray(cells: &[&Dataset], lib: &Library, s: &MarinerSettings) -> DisplayList {
    let mut out = Vec::new();
    for cell in cells {
        let ctx = CellContext::new(cell, s);
        let mut p = Painter {
            lib,
            items: Vec::new(),
            built: HashMap::new(),
        };
        for f in &cell.features {
            let sc = if s.ignore_scamin { None } else { scamin(f) };
            if let Geometry::Soundings(snd) = &f.geometry {
                if s.shows(super::settings::DisplayCategory::Other) {
                    for x in snd {
                        let o = csp::soundg(x.depth, s);
                        let point = Feature {
                            geometry: Geometry::Point(x.pos),
                            ..f.clone()
                        };
                        for i in &o.instructions {
                            p.draw(&point, 6, i, sc);
                        }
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
        p.items.sort_by_key(|(pr, rank, _)| (*pr, *rank));
        out.extend(p.items.into_iter().map(|(_, _, i)| i));
    }
    DisplayList { items: out }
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
                Shape::Area(_) => 'a',
                Shape::Line { width_mm, .. } if *width_mm > 0.5 => 'L',
                Shape::Line { .. } => 'l',
                Shape::Dot { .. } | Shape::Glyph { .. } => 'p',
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
}
