//! `recdis-tools gdal-compare <folder>`: reads every base cell under a
//! folder with its updates, and compares every feature with what GDAL's
//! `ogrinfo` reads from the same files (the Phase 1 gate).
//!
//! For each feature (class and record identifier) it compares the record
//! version, the attributes and a geometry summary (kind, parts, points and
//! area). GDAL must be installed (`ogrinfo` on the PATH).
//!
//! Two differences are expected, because GDAL drops information that
//! Recdis keeps, and are normalised before comparing:
//! - an empty (unknown) value: GDAL leaves numeric fields unset;
//! - empty positions in a list (`NATQUA=,4`): GDAL drops them.
//!
//! Cells cancelled by their producer are refused by Recdis and still read
//! by GDAL; they are counted and skipped.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use recdis_model::{AttributeValue, Geometry, LonLat};
use recdis_s57::convert;
use recdis_s57::s57::{self, CellFile};
use recdis_s57::update::{self, UpdateError};

/// What is compared for one feature.
#[derive(Debug, Clone, PartialEq)]
struct Summary {
    rver: Option<u16>,
    attrs: BTreeMap<String, String>,
    kind: &'static str,
    parts: usize,
    points: usize,
    area: f64,
}

type Key = (String, u32);

fn base_cells(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            base_cells(&p, out);
        } else if p.extension().is_some_and(|x| x == "000") {
            out.push(p);
        }
    }
}

enum Loaded {
    Cell(Box<CellFile>),
    Cancelled,
}

fn load(base: &Path) -> Result<Loaded, String> {
    let read = |p: &Path| -> Result<CellFile, String> {
        let b = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
        s57::read_cell(&b).map_err(|e| format!("{}: {e}", p.display()))
    };
    let mut cell = read(base)?;
    for i in 1..1000 {
        let p = base.with_extension(format!("{i:03}"));
        if !p.exists() {
            break;
        }
        match update::apply(&mut cell, &read(&p)?) {
            Ok(()) => {}
            Err(UpdateError::CellCancelled) => return Ok(Loaded::Cancelled),
            Err(e) => return Err(format!("{}: {e}", p.display())),
        }
    }
    Ok(Loaded::Cell(Box::new(cell)))
}

/// Numbers are compared as numbers; text as text.
fn canon(v: &str) -> String {
    let t = v.trim();
    match t.parse::<f64>() {
        Ok(f) if !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || "+-.eE".contains(c)) => {
            format!("{f:?}")
        }
        _ => v.to_string(),
    }
}

fn ring_area(r: &[LonLat]) -> f64 {
    r.windows(2)
        .map(|w| w[0].lon * w[1].lat - w[1].lon * w[0].lat)
        .sum::<f64>()
        .abs()
        / 2.0
}

fn ours(cell: &CellFile) -> BTreeMap<Key, Summary> {
    let (ds, _) = convert::to_dataset(cell);
    let mut out = BTreeMap::new();
    for (rec, f) in cell.features.iter().zip(&ds.features) {
        let mut attrs = BTreeMap::new();
        for a in &f.attributes {
            let v = match &a.value {
                AttributeValue::Unknown => continue,
                // GDAL drops empty list positions.
                AttributeValue::List(l) => {
                    let s: Vec<String> = l.iter().flatten().map(u16::to_string).collect();
                    if s.is_empty() {
                        continue;
                    }
                    s.join(",")
                }
                AttributeValue::Text(t) if t.is_empty() => continue,
                v => canon(&v.to_string()),
            };
            attrs.insert(a.code.clone(), v);
        }
        let (kind, parts, points, area) = match &f.geometry {
            Geometry::None => ("none", 0, 0, 0.0),
            Geometry::Point(_) => ("point", 1, 1, 0.0),
            Geometry::Soundings(s) => ("soundings", 1, s.len(), 0.0),
            Geometry::Lines(l) => ("lines", l.len(), l.iter().map(Vec::len).sum(), 0.0),
            Geometry::Area(p) => (
                "area",
                p.iter().map(|p| 1 + p.holes.len()).sum(),
                p.iter()
                    .map(|p| p.exterior.len() + p.holes.iter().map(Vec::len).sum::<usize>())
                    .sum(),
                p.iter()
                    .map(|p| {
                        ring_area(&p.exterior) - p.holes.iter().map(|h| ring_area(h)).sum::<f64>()
                    })
                    .sum(),
            ),
        };
        out.insert(
            (f.class.clone(), rec.rcid),
            Summary {
                rver: Some(rec.rver),
                attrs,
                kind,
                parts,
                points,
                area,
            },
        );
    }
    out
}

/// A parsed WKT value: a coordinate or a list.
#[derive(Debug)]
enum Wkt {
    Coord(Vec<f64>),
    List(Vec<Wkt>),
}

fn parse_wkt_list(s: &[u8], i: &mut usize) -> Option<Wkt> {
    // At '('.
    *i += 1;
    let mut items = Vec::new();
    loop {
        while s.get(*i) == Some(&b' ') {
            *i += 1;
        }
        match s.get(*i)? {
            b'(' => items.push(parse_wkt_list(s, i)?),
            b')' => {
                *i += 1;
                return Some(Wkt::List(items));
            }
            b',' => *i += 1,
            _ => {
                let start = *i;
                while !matches!(s.get(*i), Some(b',' | b')') | None) {
                    *i += 1;
                }
                let txt = std::str::from_utf8(&s[start..*i]).ok()?;
                let c = txt
                    .split_whitespace()
                    .map(str::parse)
                    .collect::<Result<Vec<f64>, _>>()
                    .ok()?;
                items.push(Wkt::Coord(c));
            }
        }
    }
}

fn coords(w: &Wkt) -> Vec<LonLat> {
    match w {
        Wkt::Coord(c) if c.len() >= 2 => vec![LonLat {
            lon: c[0],
            lat: c[1],
        }],
        Wkt::Coord(_) => Vec::new(),
        Wkt::List(l) => l.iter().flat_map(coords).collect(),
    }
}

fn list(w: &Wkt) -> &[Wkt] {
    match w {
        Wkt::List(l) => l,
        Wkt::Coord(_) => &[],
    }
}

/// Kind, parts, points and area of a WKT geometry as `ogrinfo` prints it.
fn wkt_summary(line: &str) -> Option<(&'static str, usize, usize, f64)> {
    let t = line.trim();
    let (name, rest) = t.split_once(' ').unwrap_or((t, ""));
    let rest = rest.trim_start_matches(['Z', 'M']).trim();
    if rest == "EMPTY" || rest.is_empty() {
        return Some(("none", 0, 0, 0.0));
    }
    let bytes = rest.as_bytes();
    let mut i = 0;
    let w = parse_wkt_list(bytes, &mut i)?;
    let rings = |polys: &[&Wkt]| {
        let mut parts = 0;
        let mut points = 0;
        let mut area = 0.0;
        for p in polys {
            for (k, r) in list(p).iter().enumerate() {
                let c = coords(r);
                parts += 1;
                points += c.len();
                area += if k == 0 {
                    ring_area(&c)
                } else {
                    -ring_area(&c)
                };
            }
        }
        (parts, points, area)
    };
    Some(match name {
        "POINT" => ("point", 1, 1, 0.0),
        "MULTIPOINT" => ("soundings", 1, coords(&w).len(), 0.0),
        "LINESTRING" => ("lines", 1, coords(&w).len(), 0.0),
        "MULTILINESTRING" => ("lines", list(&w).len(), coords(&w).len(), 0.0),
        "POLYGON" => {
            let (a, b, c) = rings(&[&w]);
            ("area", a, b, c)
        }
        "MULTIPOLYGON" => {
            let polys: Vec<&Wkt> = list(&w).iter().collect();
            let (a, b, c) = rings(&polys);
            ("area", a, b, c)
        }
        _ => return None,
    })
}

const FIXED: [&str; 10] = [
    "RCID",
    "PRIM",
    "GRUP",
    "OBJL",
    "RVER",
    "AGEN",
    "FIDN",
    "FIDS",
    "LNAM",
    "LNAM_REFS",
];

fn gdal(base: &Path) -> Result<BTreeMap<Key, Summary>, String> {
    let out = Command::new("ogrinfo")
        .args(["-ro", "-al", "-oo", "UPDATES=APPLY", "-oo", "LNAM_REFS=OFF"])
        .arg(base)
        .output()
        .map_err(|e| format!("cannot run ogrinfo (is GDAL installed?): {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "ogrinfo failed on {}: {}",
            base.display(),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut map = BTreeMap::new();
    let mut cur: Option<(String, Option<u32>, Summary)> = None;
    let mut flush = |cur: &mut Option<(String, Option<u32>, Summary)>| {
        if let Some((class, Some(rcid), s)) = cur.take()
            && class != "DSID"
        {
            map.insert((class, rcid), s);
        }
    };
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("OGRFeature(") {
            flush(&mut cur);
            let class = rest.split(')').next().unwrap_or_default().to_string();
            cur = Some((
                class,
                None,
                Summary {
                    rver: None,
                    attrs: BTreeMap::new(),
                    kind: "none",
                    parts: 0,
                    points: 0,
                    area: 0.0,
                },
            ));
            continue;
        }
        let Some((_, rcid, s)) = cur.as_mut() else {
            continue;
        };
        let Some(body) = line.strip_prefix("  ") else {
            continue;
        };
        if let Some((head, value)) = body.split_once(" = ") {
            let mut h = head.split(" (");
            let name = h.next().unwrap_or_default();
            let ty = h.next().unwrap_or_default().trim_end_matches(')');
            if name.contains(' ') {
                continue;
            }
            match name {
                "RCID" => *rcid = value.trim().parse().ok(),
                "RVER" => s.rver = value.trim().parse().ok(),
                n if FIXED.contains(&n) => {}
                n => {
                    let mut v = value.to_string();
                    if ty.ends_with("List") {
                        // "(2:1,3)" -> "1,3"
                        v = v
                            .trim_start_matches('(')
                            .trim_end_matches(')')
                            .split_once(':')
                            .map_or(String::new(), |(_, l)| l.to_string());
                    } else {
                        v = canon(&v);
                    }
                    if !v.is_empty() && v != "(null)" {
                        s.attrs.insert(n.to_string(), v);
                    }
                }
            }
        } else if body.starts_with(char::is_uppercase)
            && let Some((k, p, n, a)) = wkt_summary(body)
        {
            s.kind = k;
            s.parts = p;
            s.points = n;
            s.area = a;
        }
    }
    flush(&mut cur);
    Ok(map)
}

fn same(a: &Summary, b: &Summary) -> bool {
    a.rver == b.rver
        && a.attrs == b.attrs
        && a.kind == b.kind
        && a.parts == b.parts
        && a.points == b.points
        && (a.area - b.area).abs() <= 1e-9 * b.area.abs().max(1e-12)
}

/// Runs the comparison; prints per-cell differences and a summary.
pub fn run(args: &[String]) -> ExitCode {
    let mut verbose = false;
    let mut root = None;
    for a in args {
        match a.as_str() {
            "--verbose" => verbose = true,
            p if root.is_none() => root = Some(PathBuf::from(p)),
            _ => {
                eprintln!("usage: recdis-tools gdal-compare <folder> [--verbose]");
                return ExitCode::from(2);
            }
        }
    }
    let Some(root) = root else {
        eprintln!("usage: recdis-tools gdal-compare <folder> [--verbose]");
        return ExitCode::from(2);
    };
    let mut cells = Vec::new();
    base_cells(&root, &mut cells);
    cells.sort();
    let (mut features, mut cancelled, mut bad_cells, mut bad_features) = (0usize, 0, 0, 0);
    for c in &cells {
        let cell = match load(c) {
            Ok(Loaded::Cell(cell)) => cell,
            Ok(Loaded::Cancelled) => {
                cancelled += 1;
                continue;
            }
            Err(e) => {
                println!("FAIL {}: Recdis cannot read it: {e}", c.display());
                bad_cells += 1;
                continue;
            }
        };
        let g = match gdal(c) {
            Ok(g) => g,
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        };
        let o = ours(&cell);
        features += o.len();
        let mut diffs = Vec::new();
        for k in o.keys().chain(g.keys().filter(|k| !o.contains_key(*k))) {
            match (o.get(k), g.get(k)) {
                (Some(a), Some(b)) if same(a, b) => {}
                (a, b) => diffs.push(format!("{} {}: recdis {a:?}\n    gdal   {b:?}", k.0, k.1)),
            }
        }
        if !diffs.is_empty() {
            bad_cells += 1;
            bad_features += diffs.len();
            println!("FAIL {}: {} features differ", c.display(), diffs.len());
            for d in diffs.iter().take(if verbose { usize::MAX } else { 3 }) {
                println!("  {d}");
            }
        }
    }
    println!(
        "{} cells, {features} features compared with GDAL: {bad_cells} cells and {bad_features} features differ; {cancelled} cancelled cells skipped",
        cells.len()
    );
    if bad_cells == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wkt_summaries() {
        assert_eq!(wkt_summary("POINT (1 2)"), Some(("point", 1, 1, 0.0)));
        assert_eq!(
            wkt_summary("MULTIPOINT Z ((1 2 3),(4 5 6))"),
            Some(("soundings", 1, 2, 0.0))
        );
        assert_eq!(
            wkt_summary("MULTILINESTRING ((0 0,1 1),(2 2,3 3,4 4))"),
            Some(("lines", 2, 5, 0.0))
        );
        let (k, parts, points, area) =
            wkt_summary("POLYGON ((0 0,2 0,2 2,0 2,0 0),(0.5 0.5,1 0.5,1 1,0.5 1,0.5 0.5))")
                .expect("parses");
        assert_eq!((k, parts, points), ("area", 2, 10));
        assert!((area - 3.75).abs() < 1e-12);
        assert_eq!(wkt_summary("POLYGON EMPTY"), Some(("none", 0, 0, 0.0)));
    }

    #[test]
    fn numbers_compare_as_numbers() {
        assert_eq!(canon("0"), canon("0.0"));
        assert_eq!(canon("-5"), canon("-5.000"));
        assert_eq!(canon("US,US,graph"), "US,US,graph");
    }
}
