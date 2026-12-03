//! Route check against the chart (IEC 61174 route check, first part).
//!
//! Each leg's cross-track corridor (the leg widened by its port and
//! starboard limits) is checked against the chart features:
//!
//! - **Dangers:** land; depth areas and dredged areas shallower than the
//!   safety contour (the leg crosses the safety contour); unsurveyed
//!   areas; obstructions, wrecks and rocks whose least depth is under the
//!   safety depth or unknown; soundings under the safety depth.
//! - **Cautions:** areas with special conditions: restricted, caution,
//!   military practice and anchorage areas, inshore traffic zones,
//!   traffic separation lanes and fish farms.
//!
//! Where cells of several usage bands overlap, a finding from a coarser
//! cell is dropped when a finer cell covers its position (`M_COVR`), so
//! the best scale data decides. Positions are compared in degrees on a
//! plane, which is exact enough at the size of a corridor; great circle
//! legs are divided into short pieces first.

use recdis_model::geometry::{BBox, Geometry, LonLat, Polygon};
use recdis_model::{Dataset, Feature, UsageBand};

use crate::geodesy::{self, LegKind, METRES_PER_NM};
use crate::route::{Route, nearest_on_leg};

/// The depths a route is checked against, in metres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CheckSettings {
    /// Safety contour: depth areas shallower than this are dangers.
    pub safety_contour: f64,
    /// Safety depth: soundings and hazards shallower than this are dangers.
    pub safety_depth: f64,
}

/// How serious a finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// The leg runs into danger: it must be changed.
    Danger,
    /// The leg crosses an area with special conditions: check it.
    Caution,
}

/// One thing the check found.
#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    /// The leg (0 for the leg from the first to the second waypoint).
    pub leg: usize,
    /// Danger or caution.
    pub severity: Severity,
    /// What it is, in words.
    pub what: String,
    /// Where (a point of the feature inside the corridor).
    pub pos: LonLat,
    /// Distance along the leg from its start, metres.
    pub along: f64,
    /// Where a stretch of findings ends along the leg, metres (equal to
    /// `along` for a single one).
    pub to: f64,
    /// Least depth, metres, where the chart gives one.
    pub depth: Option<f64>,
    /// Cell and feature class.
    pub cell: String,
    /// Feature class code, for example `DEPARE`.
    pub class: String,
}

type Ring = Vec<LonLat>;

/// A leg's corridor: one closed ring.
struct Corridor {
    ring: Ring,
    bbox: BBox,
}

fn corridor(kind: LegKind, a: LonLat, b: LonLat, port: f64, starboard: f64) -> Corridor {
    let len = geodesy::inverse(kind, a, b).distance;
    // Pieces of about 1 NM on a great circle, so the plane test holds.
    let n = match kind {
        LegKind::Rhumb => 1,
        LegKind::Geodesic => ((len / METRES_PER_NM).ceil() as usize).clamp(1, 400),
    };
    let pts = geodesy::divide(kind, a, b, n);
    let course = |i: usize| {
        if i + 1 < pts.len() {
            geodesy::inverse(kind, pts[i], pts[i + 1]).initial_course
        } else {
            geodesy::inverse(kind, a, b).final_course
        }
    };
    let side = |d: f64, turn: f64| -> Vec<LonLat> {
        (0..pts.len())
            .map(|i| geodesy::geodesic_direct(pts[i], course(i) + turn, d.max(1.0)))
            .collect()
    };
    let mut ring = side(port, -90.0);
    ring.extend(side(starboard, 90.0).into_iter().rev());
    ring.push(ring[0]);
    let bbox = BBox::of_points(ring.iter()).unwrap_or(BBox {
        south: a.lat,
        west: a.lon,
        north: a.lat,
        east: a.lon,
    });
    Corridor { ring, bbox }
}

/// Point in a closed ring (even-odd rule).
fn in_ring(p: LonLat, ring: &[LonLat]) -> bool {
    let mut inside = false;
    for w in ring.windows(2) {
        let (a, b) = (w[0], w[1]);
        if (a.lat > p.lat) != (b.lat > p.lat) {
            let x = a.lon + (p.lat - a.lat) / (b.lat - a.lat) * (b.lon - a.lon);
            if p.lon < x {
                inside = !inside;
            }
        }
    }
    inside
}

fn in_polygon(p: LonLat, poly: &Polygon) -> bool {
    in_ring(p, &poly.exterior) && !poly.holes.iter().any(|h| in_ring(p, h))
}

/// Where two segments cross, if they do.
fn crossing(a: LonLat, b: LonLat, c: LonLat, d: LonLat) -> Option<LonLat> {
    let r = (b.lon - a.lon, b.lat - a.lat);
    let s = (d.lon - c.lon, d.lat - c.lat);
    let den = r.0 * s.1 - r.1 * s.0;
    if den.abs() < 1e-18 {
        return None;
    }
    let q = (c.lon - a.lon, c.lat - a.lat);
    let t = (q.0 * s.1 - q.1 * s.0) / den;
    let u = (q.0 * r.1 - q.1 * r.0) / den;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some(LonLat {
        lon: a.lon + t * r.0,
        lat: a.lat + t * r.1,
    })
}

fn line_hits(line: &[LonLat], c: &Corridor) -> Option<LonLat> {
    if let Some(p) = line.iter().find(|p| in_ring(**p, &c.ring)) {
        return Some(*p);
    }
    for s in line.windows(2) {
        for e in c.ring.windows(2) {
            if let Some(p) = crossing(s[0], s[1], e[0], e[1]) {
                return Some(p);
            }
        }
    }
    None
}

fn polygon_hits(poly: &Polygon, c: &Corridor) -> Option<LonLat> {
    // The corridor inside the area (not in a hole).
    if let Some(p) = c.ring.iter().find(|p| in_polygon(**p, poly)) {
        return Some(*p);
    }
    // The area's edge (exterior or a hole's) in or across the corridor.
    std::iter::once(&poly.exterior)
        .chain(&poly.holes)
        .find_map(|r| line_hits(r, c))
}

/// A point of the feature inside the corridor, if any.
fn hits(f: &Feature, c: &Corridor) -> Option<LonLat> {
    match &f.geometry {
        Geometry::None | Geometry::Soundings(_) => None,
        Geometry::Point(p) => in_ring(*p, &c.ring).then_some(*p),
        Geometry::Lines(ls) => ls.iter().find_map(|l| line_hits(l, c)),
        Geometry::Area(ps) => ps.iter().find_map(|p| polygon_hits(p, c)),
    }
}

fn feature_bbox(f: &Feature) -> Option<BBox> {
    match &f.geometry {
        Geometry::None => None,
        Geometry::Point(p) => BBox::of_points(std::iter::once(p)),
        Geometry::Soundings(s) => BBox::of_points(s.iter().map(|s| &s.pos)),
        Geometry::Lines(ls) => BBox::of_points(ls.iter().flatten()),
        Geometry::Area(ps) => BBox::of_points(ps.iter().flat_map(|p| p.exterior.iter())),
    }
}

fn num(f: &Feature, code: &str) -> Option<f64> {
    f.attribute(code)
        .and_then(recdis_model::AttributeValue::as_f64)
}

fn depth(v: f64) -> String {
    format!("{v:.1} m")
}

/// Whether a feature is a danger or a caution for these settings, and
/// what it is.
fn judge(f: &Feature, s: &CheckSettings) -> Option<(Severity, String)> {
    use Severity::{Caution, Danger};
    let hazard = |name: &str| {
        let least = num(f, "VALSOU");
        match least {
            Some(v) if v >= s.safety_depth => None,
            Some(v) => Some((Danger, format!("{name}, least depth {}", depth(v)))),
            None => Some((Danger, format!("{name}, depth unknown"))),
        }
    };
    match f.class.as_str() {
        "LNDARE" => Some((Danger, "Land".into())),
        "UNSARE" => Some((Danger, "Unsurveyed area".into())),
        "DEPARE" | "DRGARE" => {
            let shallow = num(f, "DRVAL1")?;
            (shallow < s.safety_contour).then(|| {
                let what = if f.class == "DRGARE" {
                    "Dredged area"
                } else {
                    "Depth area"
                };
                let deep =
                    num(f, "DRVAL2").map_or_else(String::new, |d| format!(" to {}", depth(d)));
                (
                    Danger,
                    format!(
                        "Crosses the safety contour: {what} {}{deep}",
                        depth(shallow)
                    ),
                )
            })
        }
        "OBSTRN" => hazard("Obstruction"),
        "WRECKS" => hazard("Wreck"),
        "UWTROC" => hazard("Rock"),
        "RESARE" => Some((Caution, "Restricted area".into())),
        "CTNARE" => Some((Caution, "Caution area".into())),
        "MIPARE" => Some((Caution, "Military practice area".into())),
        "ACHARE" => Some((Caution, "Anchorage area".into())),
        "ISTZNE" => Some((Caution, "Inshore traffic zone".into())),
        "TSSLPT" => Some((Caution, "Traffic separation scheme lane".into())),
        "MARCUL" => Some((Caution, "Fish farm (marine farm)".into())),
        _ => None,
    }
}

/// The finer cells' coverage areas, by band.
fn coverage(cells: &[&Dataset]) -> Vec<(UsageBand, Polygon)> {
    let mut out = Vec::new();
    for d in cells {
        let band = d.usage.unwrap_or(UsageBand::Berthing);
        for f in d.features_of("M_COVR") {
            if num(f, "CATCOV") != Some(1.0) {
                continue;
            }
            if let Geometry::Area(ps) = &f.geometry {
                out.extend(ps.iter().map(|p| (band, p.clone())));
            }
        }
    }
    out
}

/// Checks every leg of a route against the cells. Findings are sorted by
/// leg, then along the leg; each feature is reported once per leg.
pub fn check_route(route: &Route, cells: &[&Dataset], s: &CheckSettings) -> Vec<Finding> {
    let cover = coverage(cells);
    let finer_covers = |band: UsageBand, p: LonLat| {
        cover
            .iter()
            .any(|(b, poly)| *b > band && in_polygon(p, poly))
    };
    let mut out = Vec::new();
    for (leg, w) in route.waypoints.windows(2).enumerate() {
        let (a, b) = (&w[0], &w[1]);
        let c = corridor(b.leg, a.pos, b.pos, b.xtd_port, b.xtd_starboard);
        let mut add = |cell: &Dataset,
                       class: &str,
                       sev: Severity,
                       what: String,
                       pos: LonLat,
                       depth: Option<f64>| {
            let band = cell.usage.unwrap_or(UsageBand::Berthing);
            if finer_covers(band, pos) {
                return;
            }
            let (along, _) = nearest_on_leg(b.leg, a.pos, b.pos, pos);
            out.push(Finding {
                leg,
                severity: sev,
                what,
                pos,
                along,
                to: along,
                depth,
                cell: cell.name.clone(),
                class: class.to_string(),
            });
        };
        for d in cells {
            if d.bbox.is_some_and(|bb| !bb.intersects(&c.bbox)) {
                continue;
            }
            for f in &d.features {
                if feature_bbox(f).is_none_or(|bb| !bb.intersects(&c.bbox)) {
                    continue;
                }
                if f.class == "SOUNDG" {
                    if let Geometry::Soundings(ss) = &f.geometry {
                        // The shallowest sounding in the corridor, once.
                        let shallowest = ss
                            .iter()
                            .filter(|x| x.depth < s.safety_depth && in_ring(x.pos, &c.ring))
                            .min_by(|x, y| x.depth.total_cmp(&y.depth));
                        if let Some(x) = shallowest {
                            add(
                                d,
                                "SOUNDG",
                                Severity::Danger,
                                format!("Sounding {} (under the safety depth)", depth(x.depth)),
                                x.pos,
                                Some(x.depth),
                            );
                        }
                    }
                    continue;
                }
                let Some((sev, what)) = judge(f, s) else {
                    continue;
                };
                if let Some(p) = hits(f, &c) {
                    let depth = match f.class.as_str() {
                        "DEPARE" | "DRGARE" => num(f, "DRVAL1"),
                        _ => num(f, "VALSOU"),
                    };
                    add(d, &f.class, sev, what, p, depth);
                }
            }
        }
    }
    out.sort_by(|x, y| {
        x.leg
            .cmp(&y.leg)
            .then(x.along.total_cmp(&y.along))
            .then(x.severity.cmp(&y.severity))
    });
    // The same thing seen in two cells, or as several pieces: keep one.
    out.dedup_by(|x, y| x.leg == y.leg && x.what == y.what && (x.along - y.along).abs() < 50.0);
    stretches(out)
}

/// Gap along a leg, metres, under which shallow water or land findings
/// join into one stretch (a quarter of a mile).
const STRETCH_GAP: f64 = 463.0;

/// What kind of stretch a finding joins, if any.
fn stretch_kind(f: &Finding) -> Option<&'static str> {
    match f.class.as_str() {
        "DEPARE" | "DRGARE" | "SOUNDG" => Some("Shallow water"),
        "LNDARE" => Some("Land"),
        _ => None,
    }
}

/// Joins shallow water (depth areas under the safety contour and
/// soundings under the safety depth) and land found close together along
/// a leg into stretches, so that a channel near the safety contour reads
/// as one finding with its least depth, not as dozens. Point hazards and
/// cautions stay one finding each.
fn stretches(findings: Vec<Finding>) -> Vec<Finding> {
    let mut out: Vec<Finding> = Vec::with_capacity(findings.len());
    // Index in `out` of the open stretch of each kind, for the current leg.
    let mut open: Vec<(&'static str, usize)> = Vec::new();
    let mut leg = usize::MAX;
    for f in findings {
        if f.leg != leg {
            leg = f.leg;
            open.clear();
        }
        let Some(kind) = stretch_kind(&f) else {
            out.push(f);
            continue;
        };
        let joined = open
            .iter()
            .find(|(k, _)| *k == kind)
            .map(|(_, i)| *i)
            .filter(|i| f.along - out[*i].to <= STRETCH_GAP);
        match joined {
            Some(i) => {
                let s = &mut out[i];
                s.to = s.to.max(f.along);
                let shallower = match (f.depth, s.depth) {
                    (Some(a), Some(b)) => a < b,
                    (Some(_), None) => kind == "Shallow water",
                    _ => false,
                };
                if shallower {
                    s.depth = f.depth;
                    s.pos = f.pos;
                    s.cell.clone_from(&f.cell);
                }
            }
            None => {
                open.retain(|(k, _)| *k != kind);
                open.push((kind, out.len()));
                out.push(f);
            }
        }
    }
    for s in &mut out {
        let Some(kind) = stretch_kind(s) else {
            continue;
        };
        let least = s
            .depth
            .map_or_else(String::new, |d| format!(", least depth {}", depth(d)));
        let what = if s.to - s.along < 1.0 {
            s.what.clone()
        } else if kind == "Land" {
            format!("Land for {:.2} NM", (s.to - s.along) / METRES_PER_NM)
        } else {
            format!(
                "Shallow water for {:.2} NM{least}",
                (s.to - s.along) / METRES_PER_NM
            )
        };
        s.what = what;
        if kind == "Shallow water" {
            s.class = "SHALLOW".into();
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::route::Waypoint;
    use recdis_model::{Attribute, AttributeValue, Primitive};

    fn p(lat: f64, lon: f64) -> LonLat {
        LonLat { lon, lat }
    }

    fn square(s: f64, w: f64, n: f64, e: f64) -> Polygon {
        Polygon {
            exterior: vec![p(s, w), p(s, e), p(n, e), p(n, w), p(s, w)],
            holes: Vec::new(),
        }
    }

    fn feature(class: &str, geometry: Geometry, attrs: &[(&str, f64)]) -> Feature {
        Feature {
            id: None,
            class: class.into(),
            primitive: Primitive::Area,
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

    fn cell(name: &str, usage: UsageBand, features: Vec<Feature>) -> Dataset {
        Dataset {
            name: name.into(),
            edition: 1,
            update: 0,
            issue_date: String::new(),
            usage: Some(usage),
            compilation_scale: 22_000,
            bbox: None,
            features,
        }
    }

    /// A route east along 43°N from 7.00°E to 7.10°E, 0.1 NM limits.
    fn route() -> Route {
        Route {
            name: "t".into(),
            waypoints: vec![
                Waypoint::new("A", p(43.0, 7.0)),
                Waypoint::new("B", p(43.0, 7.1)),
            ],
        }
    }

    const SETTINGS: CheckSettings = CheckSettings {
        safety_contour: 10.0,
        safety_depth: 10.0,
    };

    #[test]
    fn finds_shallow_water_land_and_hazards() {
        let c = cell(
            "T1",
            UsageBand::Harbour,
            vec![
                // Deep water everywhere: no finding.
                feature(
                    "DEPARE",
                    Geometry::Area(vec![square(42.9, 6.9, 43.1, 7.2)]),
                    &[("DRVAL1", 20.0), ("DRVAL2", 50.0)],
                ),
                // A shallow patch across the leg at 7.05°E.
                feature(
                    "DEPARE",
                    Geometry::Area(vec![square(42.99, 7.049, 43.01, 7.051)]),
                    &[("DRVAL1", 5.0), ("DRVAL2", 10.0)],
                ),
                // A wreck 0.05 NM north of the leg (inside the 0.1 NM limit), depth unknown.
                feature("WRECKS", Geometry::Point(p(43.000_8, 7.08)), &[]),
                // A deep obstruction: no finding.
                feature(
                    "OBSTRN",
                    Geometry::Point(p(43.0, 7.02)),
                    &[("VALSOU", 25.0)],
                ),
                // Land 1 NM south: outside the corridor.
                feature(
                    "LNDARE",
                    Geometry::Area(vec![square(42.97, 7.0, 42.98, 7.1)]),
                    &[],
                ),
                feature(
                    "RESARE",
                    Geometry::Area(vec![square(42.995, 7.09, 43.005, 7.2)]),
                    &[],
                ),
            ],
        );
        let f = check_route(&route(), &[&c], &SETTINGS);
        let whats: Vec<&str> = f.iter().map(|x| x.what.as_str()).collect();
        assert_eq!(f.len(), 3, "{whats:?}");
        assert!(whats[0].starts_with("Crosses the safety contour: Depth area 5.0 m to 10.0 m"));
        assert_eq!(whats[1], "Wreck, depth unknown");
        assert_eq!(f[2].severity, Severity::Caution);
        assert!(f[0].along < f[1].along);
    }

    #[test]
    fn soundings_under_the_safety_depth() {
        let c = cell(
            "T1",
            UsageBand::Harbour,
            vec![feature(
                "SOUNDG",
                Geometry::Soundings(vec![
                    recdis_model::Sounding {
                        pos: p(43.0, 7.03),
                        depth: 8.4,
                    },
                    recdis_model::Sounding {
                        pos: p(43.0, 7.031),
                        depth: 6.2,
                    },
                    recdis_model::Sounding {
                        pos: p(43.0, 7.06),
                        depth: 14.0,
                    },
                ]),
                &[],
            )],
        );
        let f = check_route(&route(), &[&c], &SETTINGS);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].what, "Sounding 6.2 m (under the safety depth)");
    }

    /// A shallow area in a coarse cell is ignored where a finer cell
    /// covers the position.
    #[test]
    fn finer_cells_decide() {
        let coarse = cell(
            "C1",
            UsageBand::Coastal,
            vec![feature(
                "DEPARE",
                Geometry::Area(vec![square(42.99, 7.04, 43.01, 7.06)]),
                &[("DRVAL1", 2.0)],
            )],
        );
        let fine = cell(
            "H1",
            UsageBand::Harbour,
            vec![feature(
                "M_COVR",
                Geometry::Area(vec![square(42.9, 6.9, 43.1, 7.2)]),
                &[("CATCOV", 1.0)],
            )],
        );
        assert_eq!(check_route(&route(), &[&coarse], &SETTINGS).len(), 1);
        assert!(check_route(&route(), &[&coarse, &fine], &SETTINGS).is_empty());
    }

    /// Soundings and shallow areas close together read as one stretch.
    #[test]
    fn shallow_water_joins_into_stretches() {
        let c = cell(
            "T1",
            UsageBand::Harbour,
            vec![
                feature(
                    "DEPARE",
                    Geometry::Area(vec![square(42.99, 7.020, 43.01, 7.022)]),
                    &[("DRVAL1", 5.0)],
                ),
                feature(
                    "DEPARE",
                    Geometry::Area(vec![square(42.99, 7.024, 43.01, 7.026)]),
                    &[("DRVAL1", 3.0)],
                ),
                feature(
                    "SOUNDG",
                    Geometry::Soundings(vec![recdis_model::Sounding {
                        pos: p(43.0, 7.027),
                        depth: 4.0,
                    }]),
                    &[],
                ),
                // Far along the leg: a stretch of its own.
                feature(
                    "DEPARE",
                    Geometry::Area(vec![square(42.99, 7.08, 43.01, 7.082)]),
                    &[("DRVAL1", 7.0)],
                ),
            ],
        );
        let f = check_route(&route(), &[&c], &SETTINGS);
        assert_eq!(f.len(), 2, "{f:?}");
        assert!(
            f[0].what.starts_with("Shallow water for 0.2"),
            "{}",
            f[0].what
        );
        assert!(f[0].what.ends_with("least depth 3.0 m"));
        assert_eq!(f[0].depth, Some(3.0));
        assert!(
            f[1].what
                .starts_with("Crosses the safety contour: Depth area 7.0 m")
        );
    }

    /// The corridor inside a hole of a shallow area is clear.
    #[test]
    fn holes_are_respected() {
        let mut ring = square(42.9, 6.9, 43.1, 7.2);
        ring.holes.push(square(42.99, 6.95, 43.01, 7.15).exterior);
        let c = cell(
            "T1",
            UsageBand::Harbour,
            vec![feature(
                "DEPARE",
                Geometry::Area(vec![ring]),
                &[("DRVAL1", 2.0)],
            )],
        );
        assert!(check_route(&route(), &[&c], &SETTINGS).is_empty());
    }
}
