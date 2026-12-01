//! Recdis command-line tools.
//!
//! `recdis-tools s57-info [--updates] [--records] <file>` prints a summary of
//! an S-57 cell file. `--updates` applies the update files found next to a
//! base cell first; `--records` lists every feature as `CLASS RCID RVER`;
//! `--geometry` lists every feature's geometry summary
//! (`CLASS RCID KIND parts points area`), for comparison with GDAL.

use std::collections::BTreeMap;
use std::process::ExitCode;

use recdis_s57::catalogue::Catalogue;
use recdis_s57::geometry::{self, Geometry, LonLat};
use recdis_s57::s57::{self, UpdateInstruction, VectorKind};
use recdis_s57::update;

fn usage() -> ExitCode {
    eprintln!("usage: recdis-tools s57-info [--updates] [--records|--geometry] <file.000>");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((cmd, rest)) = args.split_first() else {
        return usage();
    };
    if cmd != "s57-info" {
        return usage();
    }
    let mut updates = false;
    let mut records = false;
    let mut geometry = false;
    let mut path = None;
    for a in rest {
        match a.as_str() {
            "--updates" => updates = true,
            "--records" => records = true,
            "--geometry" => geometry = true,
            p if path.is_none() && !p.starts_with("--") => path = Some(p),
            _ => return usage(),
        }
    }
    match path {
        Some(p) => s57_info(p, updates, records, geometry),
        None => usage(),
    }
}

fn read(path: &std::path::Path) -> Result<s57::CellFile, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    s57::read_cell(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Reads a base cell and applies the update files next to it, in order.
fn read_with_updates(path: &std::path::Path) -> Result<s57::CellFile, String> {
    let mut cell = read(path)?;
    for i in 1..1000 {
        let p = path.with_extension(format!("{i:03}"));
        if !p.exists() {
            break;
        }
        let u = read(&p)?;
        update::apply(&mut cell, &u).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    Ok(cell)
}

fn s57_info(path: &str, updates: bool, records: bool, geometry: bool) -> ExitCode {
    let path = std::path::Path::new(path);
    let result = if updates {
        read_with_updates(path)
    } else {
        read(path)
    };
    let cell = match result {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    if records {
        let cat = Catalogue::builtin();
        for f in &cell.features {
            let name = cat
                .class(f.objl)
                .map(|c| c.acronym.clone())
                .unwrap_or_else(|| format!("OBJL{}", f.objl));
            println!("{name} {} {}", f.rcid, f.rver);
        }
        return ExitCode::SUCCESS;
    }
    if geometry {
        return print_geometry(&cell);
    }
    let d = &cell.dataset;
    println!("Dataset        {}", d.name);
    println!(
        "Edition        {} update {} ({})",
        d.edition, d.update, d.update_date
    );
    println!("Issued         {}", d.issue_date);
    println!("Usage band     {}", d.intended_usage);
    println!("Agency         {}", d.agency);
    if d.update > 0 {
        println!("Parameters     from the base cell (update files carry no DSPM)");
    } else {
        println!("Scale          1:{}", d.compilation_scale);
        println!(
            "Datums         horizontal {}{}, vertical {}, sounding {}",
            d.horizontal_datum,
            if d.horizontal_datum == 2 {
                " (WGS 84)"
            } else {
                " (NOT WGS 84)"
            },
            d.vertical_datum,
            d.sounding_datum
        );
        println!("COMF / SOMF    {} / {}", d.comf, d.somf);
    }

    let cat = Catalogue::builtin();
    let mut classes: BTreeMap<String, usize> = BTreeMap::new();
    for f in &cell.features {
        let name = cat
            .class(f.objl)
            .map(|c| c.acronym.clone())
            .unwrap_or_else(|| format!("OBJL {}", f.objl));
        *classes.entry(name).or_default() += 1;
    }
    println!("\nFeatures       {}", cell.features.len());
    if d.update > 0 {
        let n = |u: UpdateInstruction| cell.features.iter().filter(|f| f.ruin == u).count();
        println!(
            "  insert {}, delete {}, modify {}",
            n(UpdateInstruction::Insert),
            n(UpdateInstruction::Delete),
            n(UpdateInstruction::Modify)
        );
    }
    for (name, n) in &classes {
        println!("  {name:<10} {n:>6}");
    }
    let count = |k: VectorKind| cell.vectors.keys().filter(|v| v.kind() == k).count();
    println!("\nVectors        {}", cell.vectors.len());
    println!("  isolated nodes  {:>6}", count(VectorKind::IsolatedNode));
    println!("  connected nodes {:>6}", count(VectorKind::ConnectedNode));
    println!("  edges           {:>6}", count(VectorKind::Edge));
    println!("  faces           {:>6}", count(VectorKind::Face));
    ExitCode::SUCCESS
}

/// Shoelace area in square degrees (absolute value).
fn ring_area(r: &[LonLat]) -> f64 {
    r.windows(2)
        .map(|w| w[0].lon * w[1].lat - w[1].lon * w[0].lat)
        .sum::<f64>()
        .abs()
        / 2.0
}

fn print_geometry(cell: &s57::CellFile) -> ExitCode {
    let cat = Catalogue::builtin();
    let mut failed = false;
    for f in &cell.features {
        let name = cat
            .class(f.objl)
            .map(|c| c.acronym.clone())
            .unwrap_or_else(|| format!("OBJL{}", f.objl));
        match geometry::feature_geometry(cell, f) {
            Ok(Geometry::None) => println!("{name} {} none 0 0 0", f.rcid),
            Ok(Geometry::Point(_)) => println!("{name} {} point 1 1 0", f.rcid),
            Ok(Geometry::Soundings(s)) => println!("{name} {} soundings 1 {} 0", f.rcid, s.len()),
            Ok(Geometry::Lines(l)) => println!(
                "{name} {} lines {} {} 0",
                f.rcid,
                l.len(),
                l.iter().map(Vec::len).sum::<usize>()
            ),
            Ok(Geometry::Area(p)) => {
                let area: f64 = p
                    .iter()
                    .map(|p| {
                        ring_area(&p.exterior) - p.holes.iter().map(|h| ring_area(h)).sum::<f64>()
                    })
                    .sum();
                let rings: usize = p.iter().map(|p| 1 + p.holes.len()).sum();
                let points: usize = p
                    .iter()
                    .map(|p| p.exterior.len() + p.holes.iter().map(Vec::len).sum::<usize>())
                    .sum();
                println!("{name} {} area {rings} {points} {area:.12e}", f.rcid);
            }
            Err(e) => {
                eprintln!("{name} {}: {e}", f.rcid);
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
