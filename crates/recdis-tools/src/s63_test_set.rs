//! `recdis-tools s63-test-set <ENC folder> <out folder> --hw-id ID
//! [--area S W N E] [--expiry YYYYMMDD]`: makes an S-63 encrypted test
//! exchange set from unencrypted cells, with Recdis's own cell keys and a
//! `PERMIT.TXT` for the hardware identifier.
//!
//! Every cell of the folder (or only those overlapping `--area`) is
//! encrypted with a key of its own, base file and updates alike, into
//! `<out>/ENC_ROOT/<cell>/`. The set has no signature files, so it loads
//! only when cells are not authenticated (no IHO key installed). It is
//! test data for trying S-63 on familiar charts, such as NOAA cells, not
//! a chart service.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use recdis_model::geometry::BBox;

struct Options {
    src: PathBuf,
    out: PathBuf,
    hw_id: String,
    area: Option<BBox>,
    expiry: String,
}

fn options(args: &[String]) -> Result<Options, String> {
    let mut pos = Vec::new();
    let mut hw_id = None;
    let mut area = None;
    let mut expiry = "20301231".to_string();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--hw-id" => hw_id = it.next().cloned(),
            "--expiry" => expiry = it.next().cloned().ok_or("--expiry needs YYYYMMDD")?,
            "--area" => {
                let mut v = [0.0; 4];
                for x in &mut v {
                    *x = it
                        .next()
                        .and_then(|s| s.parse().ok())
                        .ok_or("--area needs S W N E in degrees")?;
                }
                area = Some(BBox {
                    south: v[0],
                    west: v[1],
                    north: v[2],
                    east: v[3],
                });
            }
            _ => pos.push(PathBuf::from(a)),
        }
    }
    let [src, out] =
        <[PathBuf; 2]>::try_from(pos).map_err(|_| "give an ENC folder and an output folder")?;
    Ok(Options {
        src,
        out,
        // The tool's global options take --hw-id first; accept it here too.
        hw_id: hw_id.unwrap_or_default(),
        area,
        expiry,
    })
}

/// A cell key derived from the cell name, so that a set made twice is
/// the same. Test data only.
fn key_for(cell: &str) -> [u8; 5] {
    let h = crc32fast::hash(format!("Recdis S-63 test key {cell}").as_bytes()).to_be_bytes();
    let g = crc32fast::hash(cell.as_bytes()).to_be_bytes();
    [h[0], h[1], h[2], h[3], g[0]]
}

fn encrypt_file(key: &[u8; 5], src: &Path, dir: &Path) -> Result<(), String> {
    let name = src
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let plain = std::fs::read(src).map_err(|e| format!("{}: {e}", src.display()))?;
    let enc = recdis_s63::producer::encrypt_cell(key, &name, &plain);
    std::fs::write(dir.join(&name), enc).map_err(|e| format!("{name}: {e}"))
}

pub fn run(args: &[String], global_hw_id: Option<&str>) -> ExitCode {
    let mut o = match options(args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            eprintln!(
                "usage: recdis-tools --hw-id ID s63-test-set <ENC folder> <out folder> [--area S W N E] [--expiry YYYYMMDD]"
            );
            return ExitCode::from(2);
        }
    };
    if o.hw_id.is_empty() {
        o.hw_id = global_hw_id.unwrap_or_default().to_string();
    }
    let Some(hw) = recdis_s63::HwId::parse(&o.hw_id) else {
        eprintln!("--hw-id: a hardware identifier is 5 letters or digits");
        return ExitCode::from(2);
    };
    let (store, _) = match recdis_chart::ChartStore::open(&o.src) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let root = o.out.join("ENC_ROOT");
    let mut permits = Vec::new();
    for c in store.cells() {
        if o.area.as_ref().is_some_and(|a| !a.intersects(&c.bbox)) {
            continue;
        }
        let key = key_for(&c.name);
        let dir = root.join(&c.name);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            eprintln!("{}: {e}", dir.display());
            return ExitCode::FAILURE;
        }
        for f in std::iter::once(&c.base).chain(&c.updates) {
            if let Err(e) = encrypt_file(&key, &f.path, &dir) {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        }
        permits.push(recdis_s63::producer::permit_line(
            &hw, &c.name, &o.expiry, &key, 1, "ZZ",
        ));
        println!(
            "   {:<10} encrypted ({} update file(s))",
            c.name,
            c.updates.len()
        );
    }
    if permits.is_empty() {
        eprintln!("no cells in that folder or area");
        return ExitCode::FAILURE;
    }
    let today = recdis_s63::today();
    let date = format!("{}-{}-{}", &today[..4], &today[4..6], &today[6..8]);
    let text = recdis_s63::producer::permit_file(&date, &permits);
    if let Err(e) = std::fs::write(o.out.join("PERMIT.TXT"), text) {
        eprintln!("PERMIT.TXT: {e}");
        return ExitCode::FAILURE;
    }
    println!(
        "{} cells encrypted into {}, PERMIT.TXT for HW_ID {}",
        permits.len(),
        o.out.display(),
        o.hw_id
    );
    ExitCode::SUCCESS
}
