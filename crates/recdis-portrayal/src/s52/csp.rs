//! Conditional symbology procedures (S-52 Presentation Library Part I,
//! section 13): symbolisation that depends on the mariner's settings or on
//! several attributes at once.
//!
//! First versions written from the published rules. They will be checked
//! line by line against Part I section 13 before the S-64 tests.

use recdis_model::feature::{Dataset, Feature};

use super::instruction::{Instruction, LinePattern};
use super::settings::{DisplayCategory, MarinerSettings};

/// What a procedure gives back.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Output {
    /// Instructions to draw.
    pub instructions: Vec<Instruction>,
    /// A display category that replaces the look-up entry's, for example
    /// the safety contour, which is always in the display base.
    pub category: Option<DisplayCategory>,
}

/// Values a procedure needs from the whole cell, worked out once.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CellContext {
    /// The contour that stands for the mariner's safety contour: the
    /// shallowest depth contour in the cell at or deeper than the setting.
    /// `None` when the cell has none that deep.
    pub safety_contour: Option<f64>,
}

impl CellContext {
    /// Works out the context of a cell.
    pub fn new(cell: &Dataset, s: &MarinerSettings) -> Self {
        let mut best: Option<f64> = None;
        let mut consider = |v: f64| {
            if v >= s.safety_contour && best.is_none_or(|b| v < b) {
                best = Some(v);
            }
        };
        for f in cell.features_of("DEPCNT") {
            consider(num(f, "VALDCO").unwrap_or(0.0));
        }
        for f in cell.features_of("DEPARE").chain(cell.features_of("DRGARE")) {
            if let Some(v) = num(f, "DRVAL1") {
                consider(v);
            }
            if let Some(v) = num(f, "DRVAL2") {
                consider(v);
            }
        }
        Self {
            safety_contour: best,
        }
    }
}

fn num(f: &Feature, code: &str) -> Option<f64> {
    f.attribute(code).and_then(|v| v.as_f64())
}

fn ac(colour: &str) -> Instruction {
    Instruction::AreaColour {
        colour: colour.into(),
        transparency: 0,
    }
}

fn ls(pattern: LinePattern, width: u8, colour: &str) -> Instruction {
    Instruction::SimpleLine {
        pattern,
        width,
        colour: colour.into(),
    }
}

/// SEABED01: the depth shade of an area between `drval1` and `drval2`.
pub fn seabed(drval1: f64, drval2: f64, s: &MarinerSettings) -> Vec<Instruction> {
    let deeper = |limit: f64| drval1 >= limit && drval2 > limit;
    let mut colour = "DEPIT";
    let mut shallow = true;
    if deeper(0.0) {
        colour = "DEPVS";
    }
    if s.two_shades {
        if deeper(s.safety_contour) {
            colour = "DEPDW";
            shallow = false;
        }
    } else {
        if deeper(s.shallow_contour) {
            colour = "DEPMS";
        }
        if deeper(s.safety_contour) {
            colour = "DEPMD";
            shallow = false;
        }
        if deeper(s.deep_contour) {
            colour = "DEPDW";
            shallow = false;
        }
    }
    let mut out = vec![ac(colour)];
    if s.shallow_pattern && shallow {
        out.push(Instruction::AreaPattern {
            name: "DIAMOND1".into(),
            rotation: None,
        });
    }
    out
}

/// DEPARE03 for depth and dredged areas. A missing DRVAL1 counts as
/// drying (-1 m), the safe side.
///
/// Not yet: drawing the safety contour along area edges, which needs the
/// edge topology of the cell.
pub fn depare(f: &Feature, s: &MarinerSettings) -> Output {
    let d1 = num(f, "DRVAL1").unwrap_or(-1.0);
    let d2 = num(f, "DRVAL2").unwrap_or(d1 + 0.01);
    let mut instructions = seabed(d1, d2, s);
    if f.class == "DRGARE" {
        instructions.push(Instruction::AreaPattern {
            name: "DRGARE01".into(),
            rotation: None,
        });
        instructions.push(ls(LinePattern::Dash, 1, "CHGRF"));
    }
    Output {
        instructions,
        category: None,
    }
}

/// QUAPOS values that mean an approximate or doubtful position.
fn low_accuracy(f: &Feature) -> bool {
    f.attribute("QUAPOS")
        .and_then(|v| v.as_f64())
        .is_some_and(|q| (2.0..=9.0).contains(&q))
}

/// DEPCNT03: depth contours, with the safety contour bold and in the
/// display base.
pub fn depcnt(f: &Feature, ctx: &CellContext) -> Output {
    let depth = num(f, "VALDCO").unwrap_or(0.0);
    let pattern = if low_accuracy(f) {
        LinePattern::Dash
    } else {
        LinePattern::Solid
    };
    if ctx
        .safety_contour
        .is_some_and(|sc| (sc - depth).abs() < 1e-6)
    {
        Output {
            instructions: vec![ls(pattern, 2, "DEPSC")],
            category: Some(DisplayCategory::Base),
        }
    } else {
        Output {
            instructions: vec![ls(pattern, 1, "DEPCN")],
            category: None,
        }
    }
}

/// SOUNDG03, simplified until sounding figures are drawn: a symbol per
/// sounding, `SOUNDS` when shallower than or at the safety depth (drawn
/// prominent), `SOUNDG` otherwise.
pub fn soundg(depth: f64, s: &MarinerSettings) -> Output {
    let name = if depth <= s.safety_depth {
        "SOUNDS"
    } else {
        "SOUNDG"
    };
    Output {
        instructions: vec![Instruction::Symbol {
            name: name.into(),
            rotation: None,
        }],
        category: None,
    }
}

/// Runs a procedure by name. Unknown procedures give no instructions; the
/// caller then draws the feature as unknown.
pub fn run(name: &str, f: &Feature, s: &MarinerSettings, ctx: &CellContext) -> Option<Output> {
    Some(match name.get(..6)? {
        "DEPARE" => depare(f, s),
        "DEPCNT" => depcnt(f, ctx),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colour(v: &[Instruction]) -> &str {
        match &v[0] {
            Instruction::AreaColour { colour, .. } => colour,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn four_shades() {
        let s = MarinerSettings {
            shallow_contour: 2.0,
            safety_contour: 10.0,
            deep_contour: 20.0,
            ..MarinerSettings::default()
        };
        assert_eq!(colour(&seabed(-2.0, 0.0, &s)), "DEPIT");
        assert_eq!(colour(&seabed(0.0, 2.0, &s)), "DEPVS");
        assert_eq!(colour(&seabed(2.0, 5.0, &s)), "DEPMS");
        assert_eq!(colour(&seabed(10.0, 20.0, &s)), "DEPMD");
        assert_eq!(colour(&seabed(20.0, 50.0, &s)), "DEPDW");
        // An area from 5 to 10 m is still inside the safety contour.
        assert_eq!(colour(&seabed(5.0, 10.0, &s)), "DEPMS");
    }

    #[test]
    fn two_shades_and_pattern() {
        let s = MarinerSettings {
            safety_contour: 10.0,
            two_shades: true,
            shallow_pattern: true,
            ..MarinerSettings::default()
        };
        let shallow = seabed(2.0, 5.0, &s);
        assert_eq!(colour(&shallow), "DEPVS");
        assert!(matches!(&shallow[1], Instruction::AreaPattern { name, .. } if name == "DIAMOND1"));
        let deep = seabed(10.0, 20.0, &s);
        assert_eq!((colour(&deep), deep.len()), ("DEPDW", 1));
    }

    #[test]
    fn safety_contour_choice() {
        let ctx = CellContext {
            safety_contour: Some(10.0),
        };
        let mut f = Feature {
            id: None,
            class: "DEPCNT".into(),
            primitive: recdis_model::feature::Primitive::Line,
            skin_of_earth: false,
            attributes: vec![recdis_model::feature::Attribute {
                code: "VALDCO".into(),
                value: recdis_model::feature::AttributeValue::Real(10.0),
            }],
            geometry: recdis_model::geometry::Geometry::None,
            relations: Vec::new(),
        };
        let out = depcnt(&f, &ctx);
        assert_eq!(out.category, Some(DisplayCategory::Base));
        assert!(
            matches!(&out.instructions[0], Instruction::SimpleLine { width: 2, colour, .. } if colour == "DEPSC")
        );
        f.attributes[0].value = recdis_model::feature::AttributeValue::Real(5.0);
        assert!(depcnt(&f, &ctx).category.is_none());
    }
}
