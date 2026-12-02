//! Conditional symbology procedures (S-52 Presentation Library Part I,
//! section 13): symbolisation that depends on the mariner's settings or on
//! several attributes at once.
//!
//! First versions written from the published rules. They will be checked
//! line by line against Part I section 13 before the S-64 tests.

use recdis_model::feature::{Dataset, Feature, FeatureId};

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

/// A light at a position: its identifier and description.
pub type LightHere = (Option<FeatureId>, String);

/// Values a procedure needs from the whole cell, worked out once.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CellContext {
    /// The contour that stands for the mariner's safety contour: the
    /// shallowest depth contour in the cell at or deeper than the setting.
    /// `None` when the cell has none that deep.
    pub safety_contour: Option<f64>,
    /// Positions of floating aids (buoys, light floats and light vessels),
    /// so a topmark knows whether it sits on a buoy or a beacon.
    pub floating: std::collections::HashSet<(i64, i64)>,
    /// Positions of beacons, so a daymark sits on top of its beacon.
    pub beacons: std::collections::HashSet<(i64, i64)>,
    /// Lights by position, in cell order, so lights that share a position
    /// can stack their descriptions and widen their sector arcs.
    pub lights_at: std::collections::HashMap<(i64, i64), Vec<LightHere>>,
    /// The mariner's choice of full-length light sector lines.
    pub full_sectors: bool,
}

/// A position rounded to about a centimetre, to match features that share
/// a node.
fn key(p: recdis_model::geometry::LonLat) -> (i64, i64) {
    #[allow(clippy::cast_possible_truncation)]
    let r = |v: f64| (v * 1e7).round() as i64;
    (r(p.lon), r(p.lat))
}

/// Classes of floating aids to navigation.
const FLOATING: [&str; 9] = [
    "BOYCAR", "BOYINB", "BOYISD", "BOYLAT", "BOYSAW", "BOYSPP", "BOYGEN", "LITFLT", "LITVES",
];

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
        let positions = |keep: &dyn Fn(&str) -> bool| {
            cell.features
                .iter()
                .filter(|f| keep(&f.class))
                .filter_map(|f| match &f.geometry {
                    recdis_model::geometry::Geometry::Point(p) => Some(key(*p)),
                    _ => None,
                })
                .collect()
        };
        let mut lights_at: std::collections::HashMap<_, Vec<_>> = std::collections::HashMap::new();
        for f in cell.features_of("LIGHTS") {
            if let recdis_model::geometry::Geometry::Point(p) = &f.geometry {
                lights_at
                    .entry(key(*p))
                    .or_default()
                    .push((f.id, light_description(f)));
            }
        }
        Self {
            safety_contour: best,
            lights_at,
            floating: positions(&|c| FLOATING.contains(&c)),
            beacons: positions(&|c| c.starts_with("BCN")),
            full_sectors: s.full_light_sectors,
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

fn sy(name: impl Into<String>, rotation: Option<f64>) -> Instruction {
    Instruction::Symbol {
        name: name.into(),
        rotation: rotation.map(super::instruction::Rotation::Degrees),
    }
}

fn codes(f: &Feature, code: &str) -> Vec<u16> {
    f.attribute(code).map(|v| v.codes()).unwrap_or_default()
}

fn joined(c: &[u16]) -> String {
    c.iter().map(u16::to_string).collect::<Vec<_>>().join("-")
}

/// Recdis buoys (`R_BUOY01`): the shape from BOYSHP filled with the
/// COLOUR bands in the COLPAT pattern.
pub fn buoy(f: &Feature) -> Output {
    // Mooring buoys are drawn as barrels with a ring, as on paper charts,
    // unless the chart gives their shape.
    let mooring = f.class == "MORFAC";
    let default_shape = if mooring { 6 } else { 4 };
    let shape = codes(f, "BOYSHP").first().copied().unwrap_or(default_shape);
    let pattern = codes(f, "COLPAT").first().copied().unwrap_or(1);
    let suffix = if mooring { "_M" } else { "" };
    Output {
        instructions: vec![sy(
            format!(
                "R_BOY_{shape}_{}_{pattern}{suffix}",
                joined(&codes(f, "COLOUR"))
            ),
            None,
        )],
        category: None,
    }
}

/// Recdis beacons (`R_BCN01`), like buoys with BCNSHP.
pub fn beacon(f: &Feature) -> Output {
    let shape = codes(f, "BCNSHP").first().copied().unwrap_or(3);
    let pattern = codes(f, "COLPAT").first().copied().unwrap_or(1);
    Output {
        instructions: vec![sy(
            format!("R_BCN_{shape}_{}_{pattern}", joined(&codes(f, "COLOUR"))),
            None,
        )],
        category: None,
    }
}

/// Topmarks (TOPMAR01, in spirit): the shape from TOPSHP in its first
/// colour, on top of the buoy or beacon at the same position.
pub fn topmark(f: &Feature, ctx: &CellContext) -> Output {
    let shape = codes(f, "TOPSHP").first().copied().unwrap_or(0);
    let colour = codes(f, "COLOUR").first().copied().unwrap_or(2);
    let floating = match &f.geometry {
        recdis_model::geometry::Geometry::Point(p) => ctx.floating.contains(&key(*p)),
        _ => false,
    };
    Output {
        instructions: vec![sy(
            format!("R_TOP_{shape}_{colour}_{}", u8::from(floating)),
            None,
        )],
        category: None,
    }
}

/// Daymarks, paper-chart style: the board's shape from TOPSHP filled with
/// its COLOUR bands in the COLPAT pattern, on top of its beacon (or buoy)
/// when one shares its position.
pub fn daymark(f: &Feature, ctx: &CellContext) -> Output {
    let shape = codes(f, "TOPSHP").first().copied().unwrap_or(19);
    let pattern = codes(f, "COLPAT").first().copied().unwrap_or(1);
    let on = match &f.geometry {
        recdis_model::geometry::Geometry::Point(p) if ctx.floating.contains(&key(*p)) => 2,
        recdis_model::geometry::Geometry::Point(p) if ctx.beacons.contains(&key(*p)) => 1,
        _ => 0,
    };
    Output {
        instructions: vec![sy(
            format!(
                "R_DAY_{shape}_{}_{pattern}_{on}",
                joined(&codes(f, "COLOUR"))
            ),
            None,
        )],
        category: None,
    }
}

/// Restricted areas (RESARE02 in spirit): a symbol at the centre for the
/// strongest restriction in RESTRN: entry prohibited or restricted, then
/// anchoring, then fishing or trawling; any other restriction gets the
/// information symbol.
pub fn restricted(f: &Feature) -> Output {
    let r = codes(f, "RESTRN");
    let any = |c: &[u16]| r.iter().any(|v| c.contains(v));
    let name = if any(&[7, 8, 14]) {
        "ENTRES51"
    } else if any(&[1, 2]) {
        "ACHRES51"
    } else if any(&[3, 4, 5, 6]) {
        "FSHRES51"
    } else {
        "INFARE51"
    };
    Output {
        instructions: vec![sy(name, None)],
        category: None,
    }
}

/// A light description in the usual chart form, for example `Fl(2)R 10s`
/// (after LITDSN01): character, group, colours, period.
pub fn light_description(f: &Feature) -> String {
    let chr = match codes(f, "LITCHR").first() {
        Some(1) => "F",
        Some(2) => "Fl",
        Some(3) => "LFl",
        Some(4) => "Q",
        Some(5) => "VQ",
        Some(6) => "UQ",
        Some(7) => "Iso",
        Some(8) => "Oc",
        Some(9) => "IQ",
        Some(10) => "IVQ",
        Some(11) => "IUQ",
        Some(12) => "Mo",
        Some(13) => "FFl",
        Some(14) => "FlLFl",
        Some(15) => "OcFl",
        Some(16) => "FLFl",
        Some(17) => "Al.Oc",
        Some(18) => "Al.LFl",
        Some(19) => "Al.Fl",
        Some(20) => "Al.Gr",
        Some(25) => "Q+LFl",
        Some(26) => "VQ+LFl",
        Some(27) => "UQ+LFl",
        Some(28) => "Al",
        Some(29) => "Al.FFl",
        _ => "",
    };
    let group = f
        .attribute("SIGGRP")
        .map(ToString::to_string)
        // A single flash or occultation is written without its group.
        .filter(|g| !g.is_empty() && g != "()" && g != "(1)")
        .unwrap_or_default();
    let colours: String = codes(f, "COLOUR")
        .iter()
        .filter_map(|c| match c {
            1 => Some("W"),
            3 => Some("R"),
            4 => Some("G"),
            5 => Some("Bu"),
            6 => Some("Y"),
            9 => Some("Am"),
            10 => Some("Vi"),
            11 => Some("Or"),
            _ => None,
        })
        .collect();
    // "Fl(2)R 10s" with a group, "Fl G 4s" without.
    let sep = if group.is_empty() && !colours.is_empty() {
        " "
    } else {
        ""
    };
    let mut out = format!("{chr}{group}{sep}{colours}");
    if let Some(p) = num(f, "SIGPER") {
        out.push_str(&format!(" {p}s"));
    }
    out
}

/// The nature of the seabed in chart abbreviations, for example `fS.M`:
/// each surface (NATSUR) with its qualifier (NATQUA, paired by position).
pub fn seabed_description(f: &Feature) -> String {
    let list = |code| match f.attribute(code) {
        Some(recdis_model::feature::AttributeValue::List(v)) => v.clone(),
        Some(recdis_model::feature::AttributeValue::Enumeration(v)) => vec![Some(*v)],
        _ => Vec::new(),
    };
    let (natsur, natqua) = (list("NATSUR"), list("NATQUA"));
    natsur
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let surface = match (*s)? {
                1 => "M",
                2 => "Cy",
                3 => "Si",
                4 => "S",
                5 => "St",
                6 => "G",
                7 => "P",
                8 => "Cb",
                9 => "R",
                11 => "Lv",
                14 => "Co",
                17 => "Sh",
                18 => "Bo",
                _ => return None,
            };
            let quality = match natqua.get(i).copied().flatten() {
                Some(1) => "f",
                Some(2) => "m",
                Some(3) => "c",
                Some(4) => "bk",
                Some(5) => "sy",
                Some(6) => "so",
                Some(7) => "sf",
                Some(8) => "v",
                Some(9) => "ca",
                Some(10) => "h",
                _ => "",
            };
            Some(format!("{quality}{surface}"))
        })
        .collect::<Vec<_>>()
        .join(".")
}

/// The seabed's nature as text (after S-52's seabed text rules, in spirit).
pub fn seabed_text(f: &Feature) -> Output {
    let text = seabed_description(f);
    let instructions = if text.is_empty() {
        Vec::new()
    } else {
        vec![Instruction::Text {
            text: super::instruction::TextSource::Literal(text),
            style: super::instruction::TextStyle {
                hjust: 1,
                vjust: 2,
                space: 2,
                chars: "14108".into(),
                x_offset: 0,
                y_offset: 0,
                colour: "CHGRD".into(),
                group: 25,
            },
        }]
    };
    Output {
        instructions,
        category: None,
    }
}

/// The sector of a sector light, when it has one: SECTR1 and SECTR2,
/// bearings from seaward towards the light, clockwise.
fn sector(f: &Feature) -> Option<(f64, f64)> {
    let (a, b) = (num(f, "SECTR1")?, num(f, "SECTR2")?);
    let span = (b - a).rem_euclid(360.0);
    // A "sector" of nothing or of the whole circle is an all-round light.
    (span > 0.05 && span < 359.95).then_some((a, b))
}

/// LIGHTS06, in part: an all-round light gets a flare in its colour at 135
/// degrees; a sector light gets its two sector legs and an arc in its
/// colour. Both get the light description.
pub fn lights(f: &Feature, ctx: &CellContext) -> Output {
    // The how-manyth light at this position: later ones stack their text
    // below the first and draw their arcs further out. A description an
    // earlier light there already shows is not written again.
    let description = light_description(f);
    let (index, line, repeated) = match &f.geometry {
        recdis_model::geometry::Geometry::Point(p) => {
            ctx.lights_at.get(&key(*p)).map_or((0, 0, false), |here| {
                let i = here.iter().position(|(id, _)| *id == f.id).unwrap_or(0);
                let before = &here[..i];
                let repeated = before.iter().any(|(_, d)| *d == description);
                let mut seen: Vec<&str> = Vec::new();
                for (_, d) in before {
                    if !seen.contains(&d.as_str()) {
                        seen.push(d);
                    }
                }
                (i, seen.len(), repeated)
            })
        }
        _ => (0, 0, false),
    };
    let c = codes(f, "COLOUR");
    let (flare, arc) = if c.contains(&3) {
        ("LIGHTS11", "LITRD")
    } else if c.contains(&4) {
        ("LIGHTS12", "LITGN")
    } else {
        ("LIGHTS13", "LITYW")
    };
    // Full-length sector lines run out to the light's nominal range on
    // the ground; without a range the legs stay 25 mm on the screen.
    let range = num(f, "VALNMR").filter(|r| *r > 0.0);
    let full = ctx.full_sectors && range.is_some();
    let mut instructions = vec![match sector(f) {
        #[allow(clippy::cast_possible_truncation)]
        Some((a, b)) => sy(
            format!(
                "R_SEC_{}_{}_{arc}_{}{}",
                (a * 10.0).round() as i64,
                (b * 10.0).round() as i64,
                // 20 mm, then 25 mm and 30 mm for lights sharing the spot.
                20 + 5 * index.min(2),
                if full { "_N" } else { "" }
            ),
            None,
        ),
        None => sy(flare, Some(135.0)),
    }];
    if let (Some((a, b)), true, Some(range)) = (sector(f), full, range) {
        for limit in [a, b] {
            instructions.push(Instruction::Leg {
                bearing_deg: (limit + 180.0).rem_euclid(360.0),
                length_nm: range,
            });
        }
    }
    if !description.trim().is_empty() && !repeated {
        instructions.push(Instruction::Text {
            text: super::instruction::TextSource::Literal(description),
            style: super::instruction::TextStyle {
                hjust: 3,
                vjust: 2,
                space: 2,
                chars: "15110".into(),
                x_offset: 2,
                #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
                y_offset: line.min(8) as i32,
                colour: "CHBLK".into(),
                group: 23,
            },
        });
    }
    Output {
        instructions,
        category: None,
    }
}

/// Whether a danger lies in water shallower than the safety contour, so it
/// is shown as an isolated danger in the display base (after UDWHAZ05).
/// A danger of unknown depth counts as dangerous unless the mariner shows
/// only dangers inside the safety contour and it is charted as not
/// dangerous.
fn isolated_danger(f: &Feature, s: &MarinerSettings) -> Option<Output> {
    let depth = num(f, "VALSOU")?;
    (depth < s.safety_contour).then(|| Output {
        instructions: vec![sy("ISODGR01", None)],
        category: Some(DisplayCategory::Base),
    })
}

/// WATLEV values for features that dry or are awash.
fn dries(f: &Feature) -> bool {
    codes(f, "WATLEV").iter().any(|w| [1, 2, 4, 5].contains(w))
}

/// OBSTRN07 for rocks and obstructions, simplified.
pub fn obstrn(f: &Feature, s: &MarinerSettings) -> Output {
    if let Some(o) = isolated_danger(f, s) {
        return o;
    }
    let name = match f.class.as_str() {
        "UWTROC" if dries(f) => "UWTROC04",
        "UWTROC" => "UWTROC03",
        _ => "OBSTRN01",
    };
    Output {
        instructions: vec![sy(name, None)],
        category: None,
    }
}

/// WRECKS05, simplified.
pub fn wrecks(f: &Feature, s: &MarinerSettings) -> Output {
    if let Some(o) = isolated_danger(f, s) {
        return o;
    }
    let name = if dries(f) {
        "WRECKS01"
    } else if codes(f, "CATWRK").contains(&1) {
        "WRECKS04"
    } else {
        "WRECKS05"
    };
    Output {
        instructions: vec![sy(name, None)],
        category: None,
    }
}

/// New objects (SYMINS02 in spirit): a feature of a class that S-57 does
/// not define (NEWOBJ) carries its own symbology in SYMINS, in the S-52
/// instruction language. Those instructions are drawn as given, apart from
/// procedure calls, which a cell may not ask for. Without usable SYMINS the
/// new-object symbol shows, with a dashed magenta line for lines and area
/// boundaries.
pub fn symins(f: &Feature) -> Output {
    use recdis_model::feature::Primitive;
    let given = f
        .attribute("SYMINS")
        .and_then(recdis_model::feature::AttributeValue::as_str)
        .and_then(|s| Instruction::parse_all(s).ok())
        .map(|v| {
            v.into_iter()
                .filter(|i| !matches!(i, Instruction::Conditional { .. }))
                .collect::<Vec<_>>()
        })
        .filter(|v| !v.is_empty());
    let instructions = given.unwrap_or_else(|| {
        let line = || Instruction::parse("LS(DASH,2,CHMGD)").expect("line");
        match f.primitive {
            Primitive::Line => vec![line()],
            Primitive::Area => vec![line(), sy("NEWOBJ01", None)],
            _ => vec![sy("NEWOBJ01", None)],
        }
    });
    Output {
        instructions,
        category: None,
    }
}

/// Runs a procedure by name. Unknown procedures give no instructions; the
/// caller then draws the feature as unknown.
pub fn run(name: &str, f: &Feature, s: &MarinerSettings, ctx: &CellContext) -> Option<Output> {
    if f.primitive != recdis_model::feature::Primitive::Point
        && [
            "R_BUOY01",
            "R_BCN01",
            "LIGHTS06",
            "OBSTRN07",
            "WRECKS05",
            "R_TOPMAR01",
            "R_DAYMAR01",
        ]
        .contains(&name)
    {
        // Area and line dangers are drawn by their look-up entry's other
        // instructions until the full procedures are in.
        return None;
    }
    Some(match name {
        "R_BUOY01" => buoy(f),
        "R_BCN01" => beacon(f),
        "LIGHTS06" => lights(f, ctx),
        "OBSTRN07" => obstrn(f, s),
        "WRECKS05" => wrecks(f, s),
        "R_SEABED" => seabed_text(f),
        "R_TOPMAR01" => topmark(f, ctx),
        "R_DAYMAR01" => daymark(f, ctx),
        "R_RESARE01" => restricted(f),
        "SYMINS02" => symins(f),
        _ => match name.get(..6)? {
            "DEPARE" => depare(f, s),
            "DEPCNT" => depcnt(f, ctx),
            _ => return None,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_objects_draw_their_own_symbology() {
        use recdis_model::feature::{Attribute, AttributeValue, Primitive};
        let mut f = Feature {
            id: None,
            class: "NEWOBJ".into(),
            primitive: Primitive::Point,
            skin_of_earth: false,
            attributes: vec![Attribute {
                code: "SYMINS".into(),
                value: AttributeValue::Text(
                    "SY(BRTHNO01);CS(LIGHTS06);TE('%s','OBJNAM',2,1,2,'15110',4,-1,CHMGD,29)"
                        .into(),
                ),
            }],
            geometry: recdis_model::geometry::Geometry::None,
            relations: Vec::new(),
            boundary: None,
        };
        let out = symins(&f).instructions;
        // The procedure call is left out.
        assert_eq!(out.len(), 2);
        assert!(matches!(&out[0], Instruction::Symbol { name, .. } if name == "BRTHNO01"));
        f.attributes.clear();
        let out = symins(&f).instructions;
        assert!(matches!(&out[0], Instruction::Symbol { name, .. } if name == "NEWOBJ01"));
    }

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
    fn dangers_inside_the_safety_contour_are_isolated() {
        use recdis_model::feature::{Attribute, AttributeValue, Primitive};
        let s = MarinerSettings {
            safety_contour: 10.0,
            ..MarinerSettings::default()
        };
        let wreck = |depth: Option<f64>| Feature {
            id: None,
            class: "WRECKS".into(),
            primitive: Primitive::Point,
            skin_of_earth: false,
            attributes: depth
                .map(|d| Attribute {
                    code: "VALSOU".into(),
                    value: AttributeValue::Real(d),
                })
                .into_iter()
                .collect(),
            geometry: recdis_model::geometry::Geometry::None,
            relations: Vec::new(),
            boundary: None,
        };
        let name = |o: &Output| match &o.instructions[0] {
            Instruction::Symbol { name, .. } => name.clone(),
            other => panic!("{other:?}"),
        };
        let shallow = wrecks(&wreck(Some(4.0)), &s);
        assert_eq!(
            (name(&shallow).as_str(), shallow.category),
            ("ISODGR01", Some(DisplayCategory::Base))
        );
        assert_eq!(name(&wrecks(&wreck(Some(25.0)), &s)), "WRECKS05");
        assert_eq!(name(&wrecks(&wreck(None), &s)), "WRECKS05");
    }

    #[test]
    fn light_descriptions() {
        use recdis_model::feature::{Attribute, AttributeValue, Primitive};
        let attr = |code: &str, value| Attribute {
            code: code.into(),
            value,
        };
        let f = Feature {
            id: None,
            class: "LIGHTS".into(),
            primitive: Primitive::Point,
            skin_of_earth: false,
            attributes: vec![
                attr("LITCHR", AttributeValue::Enumeration(2)),
                attr("SIGGRP", AttributeValue::Text("(2)".into())),
                attr("COLOUR", AttributeValue::List(vec![Some(3)])),
                attr("SIGPER", AttributeValue::Real(10.0)),
            ],
            geometry: recdis_model::geometry::Geometry::None,
            relations: Vec::new(),
            boundary: None,
        };
        assert_eq!(light_description(&f), "Fl(2)R 10s");
        let mut single = f.clone();
        single.attributes[1] = attr("SIGGRP", AttributeValue::Text("(1)".into()));
        single.attributes[2] = attr("COLOUR", AttributeValue::List(vec![Some(4)]));
        single.attributes[3] = attr("SIGPER", AttributeValue::Real(4.0));
        assert_eq!(light_description(&single), "Fl G 4s");
    }

    #[test]
    fn sector_lights_and_topmarks() {
        use recdis_model::feature::{Attribute, AttributeValue, Primitive};
        use recdis_model::geometry::{Geometry, LonLat};
        let at = LonLat {
            lon: -81.8,
            lat: 24.5,
        };
        let feature = |class: &str, attrs: Vec<(&str, AttributeValue)>| Feature {
            id: None,
            class: class.into(),
            primitive: Primitive::Point,
            skin_of_earth: false,
            attributes: attrs
                .into_iter()
                .map(|(c, v)| Attribute {
                    code: c.into(),
                    value: v,
                })
                .collect(),
            geometry: Geometry::Point(at),
            relations: Vec::new(),
            boundary: None,
        };
        let name = |o: &Output| match &o.instructions[0] {
            Instruction::Symbol { name, .. } => name.clone(),
            other => format!("{other:?}"),
        };
        let light = feature(
            "LIGHTS",
            vec![
                ("COLOUR", AttributeValue::List(vec![Some(4)])),
                ("SECTR1", AttributeValue::Real(212.0)),
                ("SECTR2", AttributeValue::Real(159.0)),
            ],
        );
        assert_eq!(
            name(&lights(&light, &CellContext::default())),
            "R_SEC_2120_1590_LITGN_20"
        );
        // A whole-circle "sector" is an all-round light with a flare.
        let mut round = light.clone();
        round.attributes[2].value = AttributeValue::Real(212.0);
        assert_eq!(name(&lights(&round, &CellContext::default())), "LIGHTS12");
        // A second light at the same position: text one line down, arc
        // further out.
        let second = recdis_model::feature::FeatureId {
            agency: 1,
            number: 2,
            subdivision: 0,
        };
        let mut ctx = CellContext::default();
        ctx.lights_at.insert(
            key(at),
            vec![(None, "Q R 1s".into()), (Some(second), "Fl G".into())],
        );
        let mut other = light.clone();
        other.id = Some(second);
        let out = lights(&other, &ctx);
        assert_eq!(name(&out), "R_SEC_2120_1590_LITGN_25");
        // Full-length sectors: the symbol loses its legs, and two legs run
        // out to the nominal range along the reversed limits.
        let mut ranged = light.clone();
        ranged.attributes.push(Attribute {
            code: "VALNMR".into(),
            value: AttributeValue::Real(9.0),
        });
        let full = CellContext {
            full_sectors: true,
            ..CellContext::default()
        };
        let out_full = lights(&ranged, &full);
        assert_eq!(name(&out_full), "R_SEC_2120_1590_LITGN_20_N");
        let legs: Vec<_> = out_full
            .instructions
            .iter()
            .filter_map(|i| match i {
                Instruction::Leg {
                    bearing_deg,
                    length_nm,
                } => Some((bearing_deg.round(), *length_nm)),
                _ => None,
            })
            .collect();
        assert_eq!(legs, [(32.0, 9.0), (339.0, 9.0)]);
        // Without a range the legs stay on the symbol.
        assert_eq!(name(&lights(&light, &full)), "R_SEC_2120_1590_LITGN_20");
        match &out.instructions[1] {
            Instruction::Text { style, .. } => assert_eq!(style.y_offset, 1),
            o => panic!("{o:?}"),
        }
        // The same description twice at one position is written once.
        ctx.lights_at.insert(
            key(at),
            vec![
                (None, light_description(&light)),
                (Some(second), light_description(&light)),
            ],
        );
        assert_eq!(lights(&other, &ctx).instructions.len(), 1);
        // A topmark on a buoy's position is a floating one.
        let top = feature(
            "TOPMAR",
            vec![
                ("TOPSHP", AttributeValue::Enumeration(4)),
                ("COLOUR", AttributeValue::List(vec![Some(2)])),
            ],
        );
        let mut ctx = CellContext::default();
        assert_eq!(name(&topmark(&top, &ctx)), "R_TOP_4_2_0");
        ctx.floating.insert(key(at));
        assert_eq!(name(&topmark(&top, &ctx)), "R_TOP_4_2_1");
    }

    #[test]
    fn restriction_symbols() {
        use recdis_model::feature::{Attribute, AttributeValue, Primitive};
        let area = |restrn: Vec<Option<u16>>| Feature {
            id: None,
            class: "RESARE".into(),
            primitive: Primitive::Area,
            skin_of_earth: false,
            attributes: vec![Attribute {
                code: "RESTRN".into(),
                value: AttributeValue::List(restrn),
            }],
            geometry: recdis_model::geometry::Geometry::None,
            relations: Vec::new(),
            boundary: None,
        };
        let name = |f: &Feature| match &restricted(f).instructions[0] {
            Instruction::Symbol { name, .. } => name.clone(),
            o => format!("{o:?}"),
        };
        // Entry prohibited outranks anchoring prohibited.
        assert_eq!(name(&area(vec![Some(1), Some(7)])), "ENTRES51");
        assert_eq!(name(&area(vec![Some(1)])), "ACHRES51");
        assert_eq!(name(&area(vec![Some(3)])), "FSHRES51");
        assert_eq!(name(&area(vec![Some(27)])), "INFARE51");
    }

    #[test]
    fn seabed_descriptions() {
        use recdis_model::feature::{Attribute, AttributeValue, Primitive};
        let f = Feature {
            id: None,
            class: "SBDARE".into(),
            primitive: Primitive::Point,
            skin_of_earth: false,
            attributes: vec![
                Attribute {
                    code: "NATSUR".into(),
                    value: AttributeValue::List(vec![Some(4), Some(1)]),
                },
                Attribute {
                    code: "NATQUA".into(),
                    value: AttributeValue::List(vec![Some(1)]),
                },
            ],
            geometry: recdis_model::geometry::Geometry::None,
            relations: Vec::new(),
            boundary: None,
        };
        assert_eq!(seabed_description(&f), "fS.M");
    }

    #[test]
    fn safety_contour_choice() {
        let ctx = CellContext {
            safety_contour: Some(10.0),
            ..CellContext::default()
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
            boundary: None,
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
