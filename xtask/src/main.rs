//! Repository checks for Recdis.
//!
//! `cargo xtask layers` enforces the architecture: a workspace crate may depend
//! only on workspace crates in the same or a lower layer, as declared in
//! `[package.metadata.recdis] layer = N`.

use std::process::{Command, ExitCode};

use serde_json::Value;

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("layers") => layers(),
        _ => {
            eprintln!("usage: cargo xtask layers");
            ExitCode::from(2)
        }
    }
}

fn layers() -> ExitCode {
    let out = match Command::new(env!("CARGO"))
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .output()
    {
        Ok(o) if o.status.success() => o.stdout,
        Ok(o) => {
            eprintln!(
                "cargo metadata failed: {}",
                String::from_utf8_lossy(&o.stderr)
            );
            return ExitCode::FAILURE;
        }
        Err(e) => {
            eprintln!("cannot run cargo metadata: {e}");
            return ExitCode::FAILURE;
        }
    };
    let meta: Value = match serde_json::from_slice(&out) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("bad cargo metadata output: {e}");
            return ExitCode::FAILURE;
        }
    };
    let empty = Vec::new();
    let packages = meta["packages"].as_array().unwrap_or(&empty);
    let layer_of = |name: &str| {
        packages
            .iter()
            .find(|p| p["name"] == name)
            .and_then(|p| p["metadata"]["recdis"]["layer"].as_u64())
    };
    let mut errors = 0;
    for p in packages {
        let name = p["name"].as_str().unwrap_or("?");
        if !name.starts_with("recdis-") {
            continue;
        }
        let Some(own) = layer_of(name) else {
            eprintln!("{name}: missing [package.metadata.recdis] layer");
            errors += 1;
            continue;
        };
        for d in p["dependencies"].as_array().unwrap_or(&empty) {
            let dep = d["name"].as_str().unwrap_or("?");
            if !dep.starts_with("recdis-") {
                continue;
            }
            match layer_of(dep) {
                Some(l) if l <= own => {}
                Some(l) => {
                    eprintln!("{name} (layer {own}) must not depend on {dep} (layer {l})");
                    errors += 1;
                }
                None => {
                    eprintln!("{name}: dependency {dep} has no layer");
                    errors += 1;
                }
            }
        }
    }
    if errors == 0 {
        println!("layers: ok");
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
