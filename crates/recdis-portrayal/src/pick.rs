//! Pick report: the features at a chart position, described in words.
//!
//! S-52 and IEC 61174 ask an ECDIS to show, on request, every feature at a
//! position the mariner points at, with its attributes. [`pick`] finds the
//! features: points and lines within a tolerance, and areas that contain
//! the position. [`describe`] turns a feature into a title and rows of
//! decoded attributes, using the S-57 catalogue.

use recdis_model::{AttributeValue, Dataset, Feature, Geometry, LonLat};
use recdis_s57::catalogue::{AttributeType, Catalogue};

/// Metres per degree of latitude, near enough for a pick tolerance.
const M_PER_DEG: f64 = 111_320.0;

/// One feature found by [`pick`].
#[derive(Debug, Clone, Copy)]
pub struct Picked<'a> {
    /// Cell the feature belongs to.
    pub cell: &'a Dataset,
    /// The feature.
    pub feature: &'a Feature,
    /// For a sounding feature, the depth of the nearest sounding.
    pub depth: Option<f64>,
    /// Distance from the position in metres (0 inside an area).
    pub distance_m: f64,
}

/// Areas that cover large parts of the chart and say little about the
/// spot itself: listed after the other areas.
const BACKGROUND: [&str; 6] = ["DEPARE", "SEAARE", "MAGVAR", "ADMARE", "LNDARE", "LNDRGN"];

/// The kind of hit, for sorting: points first, then lines, areas, the
/// background areas, and the cell's meta features last.
fn rank(f: &Feature) -> u8 {
    if f.class.starts_with("M_") || f.class.starts_with("C_") {
        return 4;
    }
    match f.geometry {
        Geometry::Point(_) | Geometry::Soundings(_) => 0,
        Geometry::Lines(_) => 1,
        _ if BACKGROUND.contains(&f.class.as_str()) => 3,
        Geometry::Area(_) | Geometry::None => 2,
    }
}

/// Features of `cells` at `at`: points and lines closer than `tolerance_m`
/// metres, and areas containing `at`. Sorted points first, then lines,
/// areas, background areas (depth, sea and magnetic variation areas) and
/// meta features, nearest first within each.
pub fn pick<'a>(cells: &[&'a Dataset], at: LonLat, tolerance_m: f64) -> Vec<Picked<'a>> {
    let k = at.lat.to_radians().cos().max(0.01);
    // Local plane in metres around `at`.
    let local = |p: &LonLat| {
        (
            (p.lon - at.lon) * k * M_PER_DEG,
            (p.lat - at.lat) * M_PER_DEG,
        )
    };
    let mut out = Vec::new();
    for &cell in cells {
        for feature in &cell.features {
            let (distance_m, depth) = match &feature.geometry {
                Geometry::None => continue,
                Geometry::Point(p) => (norm(local(p)), None),
                Geometry::Soundings(s) => {
                    let Some(n) = s
                        .iter()
                        .map(|s| (norm(local(&s.pos)), s.depth))
                        .min_by(|a, b| a.0.total_cmp(&b.0))
                    else {
                        continue;
                    };
                    (n.0, Some(n.1))
                }
                Geometry::Lines(lines) => (
                    lines
                        .iter()
                        .flat_map(|l| l.windows(2))
                        .map(|w| segment_distance(local(&w[0]), local(&w[1])))
                        .fold(f64::INFINITY, f64::min),
                    None,
                ),
                Geometry::Area(polys) => {
                    let inside = polys.iter().any(|p| {
                        let ring =
                            |r: &[LonLat]| contains(&r.iter().map(local).collect::<Vec<_>>());
                        ring(&p.exterior) && !p.holes.iter().any(|h| ring(h))
                    });
                    if !inside {
                        continue;
                    }
                    (0.0, None)
                }
            };
            if distance_m <= tolerance_m {
                out.push(Picked {
                    cell,
                    feature,
                    depth,
                    distance_m,
                });
            }
        }
    }
    // Where finer cells cover the position (M_COVR with CATCOV 1), the
    // chart shows them, so the report leaves the coarser cells out.
    let covering = |h: &Picked| {
        h.feature.class == "M_COVR"
            && h.feature
                .attribute("CATCOV")
                .is_some_and(|v| v.codes() == [1])
    };
    if let Some(best) = out
        .iter()
        .filter(|h| covering(h))
        .map(|h| h.cell.compilation_scale)
        .min()
    {
        out.retain(|h| h.cell.compilation_scale == best);
    }
    out.sort_by(|a, b| {
        rank(a.feature)
            .cmp(&rank(b.feature))
            .then(a.distance_m.total_cmp(&b.distance_m))
    });
    out
}

fn norm((x, y): (f64, f64)) -> f64 {
    x.hypot(y)
}

/// Distance from the origin to the segment a–b.
fn segment_distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 {
        (-(a.0 * dx + a.1 * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    norm((a.0 + t * dx, a.1 + t * dy))
}

/// Whether the origin is inside the ring (even-odd rule).
fn contains(ring: &[(f64, f64)]) -> bool {
    let mut inside = false;
    let n = ring.len();
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + n - 1) % n]);
        if (a.1 > 0.0) != (b.1 > 0.0) && 0.0 < a.0 + (0.0 - a.1) * (b.0 - a.0) / (b.1 - a.1) {
            inside = !inside;
        }
    }
    inside
}

/// A feature in words: what a pick report shows for it.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// The object class in words, with the name when it has one, for
    /// example "Restricted area: Key West Naval Air Station".
    pub title: String,
    /// The class acronym, for example `RESARE`.
    pub class: String,
    /// Attributes as (name, value) in words, in the cell's order.
    pub rows: Vec<(String, String)>,
}

/// Describes a feature with the S-57 catalogue: class and attribute names
/// in words, enumerated values decoded, units added, dates formatted.
pub fn describe(feature: &Feature) -> Report {
    let cat = Catalogue::builtin();
    let class_name = cat.class_by_acronym(&feature.class).map_or_else(
        || unknown("object class", "OBJL", &feature.class),
        |c| c.name.clone(),
    );
    let title = match feature.attribute("OBJNAM").and_then(AttributeValue::as_str) {
        Some(n) if !n.is_empty() => format!("{class_name}: {n}"),
        _ => class_name,
    };
    let rows = feature
        .attributes
        .iter()
        .map(|a| {
            let def = cat.attribute_by_acronym(&a.code);
            let name =
                def.map_or_else(|| unknown("attribute", "ATTL", &a.code), |d| d.name.clone());
            (name, value_text(cat, &a.code, &a.value))
        })
        .collect();
    Report {
        title,
        class: feature.class.clone(),
        rows,
    }
}

/// The name shown for a class or attribute code the catalogue does not
/// hold: cells reading as plain numbers are codes no catalogue defines
/// (S-64 test 3.2).
fn unknown(what: &str, field: &str, code: &str) -> String {
    if code.bytes().all(|b| b.is_ascii_digit()) {
        format!("Unknown {what} ({field} {code})")
    } else {
        format!("{code} ({what} not in the catalogue)")
    }
}

/// One attribute value in words.
fn value_text(cat: &Catalogue, code: &str, value: &AttributeValue) -> String {
    let def = cat.attribute_by_acronym(code);
    let meaning = |v: u16| {
        def.and_then(|d| cat.value_meaning(d.code, v))
            .map_or_else(|| format!("{v} (not in the catalogue)"), str::to_string)
    };
    match value {
        AttributeValue::Unknown => "unknown".into(),
        AttributeValue::Enumeration(v) => meaning(*v),
        AttributeValue::List(v) => v
            .iter()
            .map(|c| c.map_or_else(|| "-".into(), meaning))
            .collect::<Vec<_>>()
            .join(", "),
        AttributeValue::Real(_) | AttributeValue::Integer(_) => {
            let n = value.as_f64().unwrap_or_default();
            match code {
                "SCAMIN" | "SCAMAX" => format!("1:{}", thousands(n)),
                _ => format!("{}{}", number(n), unit(code)),
            }
        }
        AttributeValue::Text(s) => match def.map(|d| d.kind) {
            Some(AttributeType::CodedString) if is_date(code) => date(s),
            _ => s.clone(),
        },
    }
}

fn number(n: f64) -> String {
    if n.fract() == 0.0 {
        format!("{n:.0}")
    } else {
        let s = format!("{n:.2}");
        s.trim_end_matches('0').to_string()
    }
}

fn thousands(n: f64) -> String {
    let s = format!("{n:.0}");
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// Units of the numeric S-57 attributes a mariner reads most.
fn unit(code: &str) -> &'static str {
    match code {
        "VALSOU" | "DRVAL1" | "DRVAL2" | "VALDCO" | "HEIGHT" | "ELEVAT" | "VERLEN" | "VERCLR"
        | "VERCCL" | "VERCOP" | "VERCSA" | "HORCLR" | "HORLEN" | "HORWID" | "HORACC" | "SOUACC"
        | "RADIUS" => " m",
        "VALNMR" => " NM",
        "SIGPER" => " s",
        "ORIENT" | "SECTR1" | "SECTR2" | "VALMAG" => "°",
        "CURVEL" => " kn",
        _ => "",
    }
}

fn is_date(code: &str) -> bool {
    matches!(
        code,
        "SORDAT" | "DATSTA" | "DATEND" | "PERSTA" | "PEREND" | "RECDAT"
    )
}

/// `YYYYMMDD` as `YYYY-MM-DD` and `YYYYMM` as `YYYY-MM`; other text
/// unchanged.
fn date(s: &str) -> String {
    if !s.bytes().all(|b| b.is_ascii_digit()) {
        return s.to_string();
    }
    match s.len() {
        8 => format!("{}-{}-{}", &s[..4], &s[4..6], &s[6..]),
        6 => format!("{}-{}", &s[..4], &s[4..]),
        _ => s.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use recdis_model::{Attribute, Polygon, Primitive};

    fn feature(
        class: &str,
        geometry: Geometry,
        attributes: Vec<(&str, AttributeValue)>,
    ) -> Feature {
        Feature {
            id: None,
            class: class.into(),
            primitive: Primitive::Area,
            skin_of_earth: false,
            attributes: attributes
                .into_iter()
                .map(|(c, v)| Attribute {
                    code: c.into(),
                    value: v,
                })
                .collect(),
            geometry,
            relations: Vec::new(),
            boundary: None,
        }
    }

    fn ll(lon: f64, lat: f64) -> LonLat {
        LonLat { lon, lat }
    }

    fn cell(features: Vec<Feature>) -> Dataset {
        Dataset {
            name: "TEST".into(),
            edition: 1,
            update: 0,
            issue_date: "20261202".into(),
            usage: None,
            compilation_scale: 20_000,
            bbox: None,
            features,
        }
    }

    #[test]
    fn picks_points_lines_and_areas_in_order() {
        let square = Polygon {
            exterior: vec![ll(0.0, 0.0), ll(0.01, 0.0), ll(0.01, 0.01), ll(0.0, 0.01)],
            holes: Vec::new(),
        };
        let c = cell(vec![
            feature("DEPARE", Geometry::Area(vec![square.clone()]), vec![]),
            feature("RESARE", Geometry::Area(vec![square.clone()]), vec![]),
            feature("M_COVR", Geometry::Area(vec![square]), vec![]),
            // 50 m east of the pick, within 100 m.
            feature(
                "BOYLAT",
                Geometry::Point(ll(0.005 + 50.0 / M_PER_DEG, 0.005)),
                vec![],
            ),
            // A line 30 m north.
            feature(
                "DEPCNT",
                Geometry::Lines(vec![vec![
                    ll(0.0, 0.005 + 30.0 / M_PER_DEG),
                    ll(0.01, 0.005 + 30.0 / M_PER_DEG),
                ]]),
                vec![],
            ),
            // A point 500 m away is left out.
            feature(
                "LIGHTS",
                Geometry::Point(ll(0.005, 0.005 + 500.0 / M_PER_DEG)),
                vec![],
            ),
        ]);
        let hits = pick(&[&c], ll(0.005, 0.005), 100.0);
        let classes: Vec<_> = hits.iter().map(|h| h.feature.class.as_str()).collect();
        assert_eq!(classes, ["BOYLAT", "DEPCNT", "RESARE", "DEPARE", "M_COVR"]);
        assert!((hits[0].distance_m - 50.0).abs() < 0.5);
        // Outside the square, no area is picked.
        assert!(pick(&[&c], ll(0.02, 0.02), 100.0).is_empty());
    }

    #[test]
    fn describes_in_words() {
        let f = feature(
            "RESARE",
            Geometry::None,
            vec![
                ("OBJNAM", AttributeValue::Text("Fort Zachary".into())),
                ("RESTRN", AttributeValue::List(vec![Some(7), Some(1)])),
                ("SCAMIN", AttributeValue::Integer(89_999)),
                ("SORDAT", AttributeValue::Text("20190301".into())),
                ("VERCLR", AttributeValue::Real(19.5)),
            ],
        );
        let r = describe(&f);
        assert_eq!(r.title, "Restricted area: Fort Zachary");
        let row = |n: &str| {
            r.rows
                .iter()
                .find(|(k, _)| k == n)
                .map(|(_, v)| v.as_str())
                .unwrap_or_else(|| panic!("no row {n} in {:?}", r.rows))
        };
        assert_eq!(row("Restriction"), "entry prohibited, anchoring prohibited");
        assert_eq!(row("Scale minimum"), "1:89 999");
        assert_eq!(row("Source date"), "2019-03-01");
        assert_eq!(row("Vertical clearance"), "19.5 m");
    }

    #[test]
    fn names_codes_the_catalogue_lacks() {
        // S-64 test 3.2: OBJL 999, ATTL 777 and BOYSHP 555.
        let f = feature(
            "999",
            Geometry::None,
            vec![
                ("777", AttributeValue::Integer(3)),
                ("BOYSHP", AttributeValue::Enumeration(555)),
            ],
        );
        let r = describe(&f);
        assert_eq!(r.title, "Unknown object class (OBJL 999)");
        assert_eq!(r.rows[0].0, "Unknown attribute (ATTL 777)");
        assert_eq!(r.rows[1].1, "555 (not in the catalogue)");
    }
}
