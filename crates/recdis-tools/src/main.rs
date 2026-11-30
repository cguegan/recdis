//! Recdis command-line tools.
//!
//! `recdis-tools s57-info <file>` prints a summary of an S-57 cell file.

use std::collections::BTreeMap;
use std::process::ExitCode;

use recdis_s57::catalogue::Catalogue;
use recdis_s57::s57::{self, UpdateInstruction, VectorKind};

fn usage() -> ExitCode {
    eprintln!("usage: recdis-tools s57-info <file.000>");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [cmd, path] if cmd == "s57-info" => s57_info(path),
        _ => usage(),
    }
}

fn s57_info(path: &str) -> ExitCode {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("{path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let cell = match s57::read_cell(&bytes) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{path}: {e}");
            return ExitCode::FAILURE;
        }
    };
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
