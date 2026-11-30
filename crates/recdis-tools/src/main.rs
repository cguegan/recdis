//! Recdis command-line tools.
//!
//! `recdis-tools s57-info [--updates] [--records] <file>` prints a summary of
//! an S-57 cell file. `--updates` applies the update files found next to a
//! base cell first; `--records` lists every feature as `CLASS RCID RVER`.

use std::collections::BTreeMap;
use std::process::ExitCode;

use recdis_s57::catalogue::Catalogue;
use recdis_s57::s57::{self, UpdateInstruction, VectorKind};
use recdis_s57::update;

fn usage() -> ExitCode {
    eprintln!("usage: recdis-tools s57-info [--updates] [--records] <file.000>");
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
    let mut path = None;
    for a in rest {
        match a.as_str() {
            "--updates" => updates = true,
            "--records" => records = true,
            p if path.is_none() && !p.starts_with("--") => path = Some(p),
            _ => return usage(),
        }
    }
    match path {
        Some(p) => s57_info(p, updates, records),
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

fn s57_info(path: &str, updates: bool, records: bool) -> ExitCode {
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
