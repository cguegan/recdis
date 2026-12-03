//! `recdis-tools route-check <folder> <route.rtz> [--safety M]
//! [--safety-depth M]`: checks a route against the cells of a folder (see
//! `recdis_route::check`) and prints what it finds, leg by leg.

use std::path::Path;
use std::process::ExitCode;

use recdis_route::METRES_PER_NM;
use recdis_route::check::{CheckSettings, Severity, check_route};

fn value(args: &[String], name: &str) -> Result<Option<f64>, String> {
    match args.iter().position(|a| a == name) {
        None => Ok(None),
        Some(i) => args
            .get(i + 1)
            .and_then(|v| v.parse().ok())
            .map(Some)
            .ok_or_else(|| format!("{name} needs a depth in metres")),
    }
}

fn run_inner(args: &[String]) -> Result<(), String> {
    let pos: Vec<&String> = args
        .iter()
        .enumerate()
        .filter(|(i, a)| !a.starts_with("--") && (*i == 0 || !args[i - 1].starts_with("--safety")))
        .map(|(_, a)| a)
        .collect();
    let [folder, file] = pos[..] else {
        return Err("give a folder of cells and an RTZ route".into());
    };
    let contour = value(args, "--safety")?.unwrap_or(10.0);
    let settings = CheckSettings {
        safety_contour: contour,
        safety_depth: value(args, "--safety-depth")?.unwrap_or(contour),
    };
    let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let route = recdis_route::rtz::read(&text).map_err(|e| e.to_string())?;
    let (store, _) = crate::open_store(Path::new(folder)).map_err(|e| e.to_string())?;
    let bbox = recdis_model::geometry::BBox::of_points(route.waypoints.iter().map(|w| &w.pos))
        .ok_or("the route has no waypoints")?;
    let margin = 0.05;
    let bbox = recdis_model::geometry::BBox {
        south: bbox.south - margin,
        west: bbox.west - margin,
        north: bbox.north + margin,
        east: bbox.east + margin,
    };
    let cells = store
        .cells_in(bbox)
        .iter()
        .map(|c| store.load(&c.name).map_err(|e| format!("{}: {e}", c.name)))
        .collect::<Result<Vec<_>, _>>()?;
    let refs: Vec<&recdis_model::Dataset> = cells.iter().map(AsRef::as_ref).collect();
    let findings = check_route(&route, &refs, &settings);
    println!(
        "{}: {} legs, {:.2} NM, {} cells, safety contour {} m, safety depth {} m",
        route.name,
        route.waypoints.len().saturating_sub(1),
        route.length() / METRES_PER_NM,
        cells.len(),
        settings.safety_contour,
        settings.safety_depth
    );
    for f in &findings {
        let sev = match f.severity {
            Severity::Danger => "DANGER ",
            Severity::Caution => "caution",
        };
        println!(
            "{sev} leg {} {:>5.2}-{:<5.2} NM  {:<8} {:<9} {:.5} {:.5}  {}",
            f.leg + 1,
            f.along / METRES_PER_NM,
            f.to / METRES_PER_NM,
            f.class,
            f.cell,
            f.pos.lat,
            f.pos.lon,
            f.what
        );
    }
    let dangers = findings
        .iter()
        .filter(|f| f.severity == Severity::Danger)
        .count();
    println!(
        "{dangers} danger(s), {} caution(s)",
        findings.len() - dangers
    );
    Ok(())
}

pub fn run(args: &[String]) -> ExitCode {
    match run_inner(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            eprintln!(
                "usage: recdis-tools route-check <folder> <route.rtz> [--safety M] [--safety-depth M]"
            );
            ExitCode::from(2)
        }
    }
}
