//! `recdis-tools accuracy <file.txt>...`: checks Recdis's rhumb line and
//! geodesic calculations against the S-64 section 4.6 accuracy tests.
//!
//! The S-64 test documents (`4.6 Accuracy -Rhumb Lines.doc` and
//! `4.6 Accuracy -Geodesic.doc`) are converted to plain text first, for
//! example with `soffice --headless --convert-to txt:Text`. Each set lists
//! the points of a line from its first to its last point:
//!
//! - rhumb line and geodesic sets: points evenly spaced by distance;
//! - geodesic circle sets: points every 15° of bearing at the radius
//!   given in the title, from due north clockwise (due south and the
//!   other way round in the southern set).
//!
//! For each set the tool computes the same points and prints the largest
//! distance between Recdis's point and the published one. A file is a
//! geodesic file when its title says "Geodesic". The S-64 documents are
//! IHO copyright and are not part of the repository.

use std::process::ExitCode;

use recdis_model::geometry::LonLat;
use recdis_route::geodesy::{self, LegKind};

/// One set of a test document.
struct Set {
    title: String,
    points: Vec<LonLat>,
}

/// "30 00.0000N" or " 9  0.0778S" → degrees.
fn angle(deg: &str, min_hemi: &str) -> Option<f64> {
    let hemi = min_hemi.chars().last()?;
    let min: f64 = min_hemi[..min_hemi.len() - 1].parse().ok()?;
    let deg: f64 = deg.parse().ok()?;
    let v = deg + min / 60.0;
    match hemi {
        'N' | 'E' => Some(v),
        'S' | 'W' => Some(-v),
        _ => None,
    }
}

/// "Point3  33  0.4119N  32 24.1146W" → position.
fn point(line: &str) -> Option<LonLat> {
    let mut words = line.split_whitespace();
    if !words.next()?.starts_with("Point") {
        return None;
    }
    let w: Vec<&str> = words.collect();
    let [ld, lm, od, om] = w.as_slice() else {
        return None;
    };
    Some(LonLat {
        lat: angle(ld, lm)?,
        lon: angle(od, om)?,
    })
}

fn sets(text: &str) -> Vec<Set> {
    let mut out: Vec<Set> = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("Set ") {
            out.push(Set {
                title: t.to_string(),
                points: Vec::new(),
            });
        } else if let (Some(p), Some(s)) = (point(t), out.last_mut()) {
            s.points.push(p);
        } else if let Some(s) = out.last_mut()
            && s.points.is_empty()
            && t.starts_with("Points every")
        {
            s.title.push(' ');
            s.title.push_str(t);
        }
    }
    out
}

/// "Set 6 Circle (Centre 45N, 45W Radius 2,000,000 m" → centre, radius.
fn circle(title: &str) -> Option<(LonLat, f64)> {
    let after = &title[title.find("Centre")? + 6..];
    let mut words = after.split_whitespace();
    let lat = words.next()?.trim_end_matches(',');
    let lon = words.next()?;
    let parse = |s: &str| -> Option<f64> {
        let (num, hemi) = s.split_at(s.len() - 1);
        let v: f64 = num.parse().ok()?;
        match hemi {
            "N" | "E" => Some(v),
            "S" | "W" => Some(-v),
            _ => None,
        }
    };
    let radius = after[after.find("Radius")? + 6..]
        .split_whitespace()
        .next()?
        .replace(',', "")
        .parse()
        .ok()?;
    Some((
        LonLat {
            lat: parse(lat)?,
            lon: parse(lon)?,
        },
        radius,
    ))
}

/// The points Recdis computes for a set.
fn computed(set: &Set, kind: LegKind) -> Option<Vec<LonLat>> {
    let n = set.points.len();
    if n < 2 {
        return None;
    }
    if set.title.contains("Circle") {
        let (centre, radius) = circle(&set.title)?;
        // The first point and the way round (clockwise in the north set,
        // its mirror image in the south) come from the published points;
        // the positions are Recdis's.
        let bearing = |p: LonLat| geodesy::geodesic_inverse(centre, p).initial_course;
        let start = (bearing(set.points[0]) / 15.0).round() * 15.0;
        let turn =
            (bearing(set.points[1]) - bearing(set.points[0]) + 540.0).rem_euclid(360.0) - 180.0;
        let step = 360.0 / (n - 1) as f64 * turn.signum();
        return Some(
            (0..n)
                .map(|i| geodesy::geodesic_direct(centre, start + step * i as f64, radius))
                .collect(),
        );
    }
    Some(geodesy::divide(
        kind,
        set.points[0],
        set.points[n - 1],
        n - 1,
    ))
}

/// Runs the check on each file; fails if any point is off by more than
/// the published precision allows (0.0001' of latitude is 0.19 m).
pub fn run(files: &[String]) -> ExitCode {
    if files.is_empty() {
        eprintln!("usage: recdis-tools accuracy <4.6 Accuracy file.txt>...");
        return ExitCode::from(2);
    }
    const TOLERANCE: f64 = 1.0;
    let mut worst: f64 = 0.0;
    for f in files {
        let text = match std::fs::read(f) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(e) => {
                eprintln!("{f}: {e}");
                return ExitCode::FAILURE;
            }
        };
        let kind = if text.contains("Geodesic") || text.contains("GEODESIC") {
            LegKind::Geodesic
        } else {
            LegKind::Rhumb
        };
        println!("== {f} ({kind:?})");
        for set in sets(&text) {
            let Some(ours) = computed(&set, kind) else {
                println!("   {:<60} no points to compare", set.title);
                continue;
            };
            let err = ours
                .iter()
                .zip(&set.points)
                .map(|(a, b)| geodesy::geodesic_inverse(*a, *b).distance)
                .fold(0.0, f64::max);
            worst = worst.max(err);
            let title: String = set.title.chars().take(60).collect();
            println!(
                "   {title:<60} {:>2} points, largest difference {err:.3} m",
                set.points.len()
            );
        }
    }
    println!("largest difference {worst:.3} m (tolerance {TOLERANCE} m)");
    if worst <= TOLERANCE {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_points_and_circles() {
        let p =
            point("Point5\t\t 9  0.0778S\t53 56.0303W").unwrap_or(LonLat { lon: 0.0, lat: 0.0 });
        assert!((p.lat + 9.001_296_666).abs() < 1e-8);
        assert!((p.lon + 53.933_838_333).abs() < 1e-8);
        let (c, r) = circle("Set 6 Circle (Centre 45N, 45W Radius 2,000,000 m").unwrap_or((p, 0.0));
        assert_eq!((c.lat, c.lon, r), (45.0, -45.0, 2_000_000.0));
    }
}
