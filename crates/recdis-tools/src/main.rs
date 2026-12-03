//! Recdis command-line tools.
//!
//! `recdis-tools s57-info [--updates] [--records] <file>` prints a summary of
//! an S-57 cell file. `--updates` applies the update files found next to a
//! base cell first; `--records` lists every feature as `CLASS RCID RVER`;
//! `--geometry` lists every feature's geometry summary
//! (`CLASS RCID KIND parts points area`), for comparison with GDAL;
//! `--attributes` lists every feature's typed attributes
//! (`CLASS RCID LNAM CODE=value|...`, `?` for an unknown value).
//!
//! `recdis-tools chart-store <folder> [--load-all] [--select S W N E SCALE]`
//! opens a folder of ENCs as a chart store and lists its cells by usage
//! band. `--load-all` loads every cell (checking CRCs and updates);
//! `--select` prints the cells chosen for a view at a display scale.
//!
//! `recdis-tools render <folder> --centre LAT LON --scale N --out FILE.png
//! [--size WxH] [--palette day|dusk|night] [--safety M]
//! [--category base|standard|other] [--boundaries plain|symbolized] [--full-sectors] [--plain] [--dpi D]` draws the chart
//! into a PNG without a window: S-52 portrayal with Recdis's open library,
//! or the Phase 1 plain portrayal with `--plain`.
//!
//! `recdis-tools gdal-compare <folder> [--verbose]` compares every cell
//! with GDAL's `ogrinfo` (see the `gdal_compare` module).
//!
//! `recdis-tools coverage <folder> [--prefix P]` counts the features
//! that the open library's look-up tables do not cover (they fall back to
//! the `######` entry and show a question mark), by class and primitive.
//! `--prefix` keeps only cells whose names start with P; `--list CLASS`
//! also prints every point feature of a class with its position and
//! attributes.
//!
//! `recdis-tools import <library> <exchange-set>...` imports exchange sets
//! into a chart library folder, in the order given, and prints what became
//! of every file (installed, updated, new edition, re-issue, cancelled or
//! refused and why). Run it with the S-64 test data sets in their test
//! order to check the S-64 loading tests.
//!
//! Commands that read cells take `--sa-key IHO.PUB` (or `IHO.CRT`, the
//! self-signed certificate, whose signature is checked) to authenticate
//! S-63 cells on import with the scheme administrator's public key, and
//! `--hw-id ID` to decrypt S-63 cells for
//! that hardware identifier (the S-64 test data uses `12345`), and
//! `--permits FILE` (repeatable) to install cell permit files. `import`
//! also installs the `PERMIT.TXT` found at the top of each exchange set,
//! and checks the `IHO.CRT` and `IHO.PUB` there against the installed key.
//!
//! `recdis-tools --hw-id ID s63-test-set <ENC folder> <out>` encrypts
//! unencrypted cells into an S-63 test exchange set with a permit file for
//! that hardware identifier (see the `s63_test_set` module).
//!
//! `recdis-tools accuracy <file.txt>...` checks the rhumb line and geodesic
//! calculations against the S-64 section 4.6 accuracy tests (see the
//! `accuracy` module).
//!
//! `recdis-tools route-check <folder> <route.rtz> [--safety M]
//! [--safety-depth M]` checks a route against the charts and lists the
//! dangers and cautions along each leg (see the `route_check` module).
//!
//! `recdis-tools symbols --out FILE.png [--palette day|dusk|night]
//! [--dpi D]` draws every symbol of the open library, with examples of the
//! generated buoys and beacons, each labelled with its name.

mod accuracy;
mod gdal_compare;
mod route_check;
mod s63_test_set;

use std::collections::BTreeMap;
use std::process::ExitCode;

use recdis_s57::catalogue::Catalogue;
use recdis_s57::geometry::{self, Geometry, LonLat};
use recdis_s57::s57::{self, UpdateInstruction, VectorKind};
use recdis_s57::update;

/// `recdis-tools import`: imports exchange sets into a chart library.
fn import(args: &[String]) -> ExitCode {
    let Some((root, sets)) = args.split_first() else {
        return usage();
    };
    if sets.is_empty() {
        return usage();
    }
    let mut lib =
        match recdis_chart::ChartLibrary::open_with(std::path::Path::new(root), decryptor()) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        };
    let mut refused = 0;
    for set in sets {
        println!("== {set}");
        if protection().hw_id.is_some() {
            refused += check_sa_files(std::path::Path::new(set));
        }
        let permit = std::path::Path::new(set).join("PERMIT.TXT");
        if protection().hw_id.is_some() && permit.is_file() {
            match std::fs::read_to_string(&permit)
                .map_err(|e| e.to_string())
                .and_then(|t| lib.install_permits(&t).map_err(|e| e.to_string()))
            {
                Ok(r) => {
                    println!(
                        "   PERMIT.TXT     {} permit(s) installed",
                        r.installed.len()
                    );
                    for (what, why) in &r.refused {
                        refused += 1;
                        println!("   permit refused {what}: {why}");
                    }
                    for w in &r.warnings {
                        println!("   permit warning {w}");
                    }
                }
                Err(e) => {
                    refused += 1;
                    println!("   PERMIT.TXT     refused: {e}");
                }
            }
        }
        // A folder holding only a permit file installs the permits.
        let dir = std::path::Path::new(set);
        if permit.is_file() && !dir.join("ENC_ROOT").is_dir() && !dir.join("CATALOG.031").is_file()
        {
            continue;
        }
        match lib.import(std::path::Path::new(set)) {
            Ok(report) => {
                if report.items.is_empty() {
                    println!("   no cell files found");
                }
                for i in &report.items {
                    let file = i
                        .file
                        .file_name()
                        .map_or_else(String::new, |f| f.to_string_lossy().into_owned());
                    println!("   {file:<14} {}", i.outcome);
                }
                refused += report.refused().count();
            }
            Err(e) => {
                println!("   import failed: {e}");
                refused += 1;
            }
        }
    }
    match lib.cells() {
        Ok(cells) => {
            println!("== library");
            for c in cells {
                if let Some(i) = lib.installed(&c) {
                    println!("   {c:<14} edition {} update {}", i.edition, i.update);
                }
            }
        }
        Err(e) => eprintln!("{e}"),
    }
    if refused > 0 {
        println!("{refused} file(s) refused");
    }
    ExitCode::SUCCESS
}

fn usage() -> ExitCode {
    eprintln!(
        "usage: recdis-tools s57-info [--updates] [--records|--geometry|--attributes] <file.000>"
    );
    eprintln!("       recdis-tools chart-store <folder> [--load-all] [--select S W N E SCALE]");
    eprintln!("       recdis-tools gdal-compare <folder> [--verbose]");
    eprintln!(
        "       recdis-tools render <folder> --centre LAT LON --scale N --out FILE.png [--size WxH] [--palette day|dusk|night] [--safety M] [--category base|standard|other] [--plain] [--dpi D]"
    );
    eprintln!("       recdis-tools coverage <folder> [--prefix US5] [--list CLASS]");
    eprintln!("       recdis-tools symbols --out FILE.png [--palette day|dusk|night] [--dpi D]");
    eprintln!("       recdis-tools pick <folder> --at LAT LON [--scale N] [--meta]");
    eprintln!("       recdis-tools import <library> <exchange-set>...");
    eprintln!("       recdis-tools --hw-id ID s63-test-set <ENC folder> <out> [--area S W N E]");
    eprintln!("       recdis-tools accuracy <S-64 4.6 accuracy file.txt>...");
    ExitCode::from(2)
}

/// The protection options given on the command line.
#[derive(Debug, Default)]
struct Protection {
    hw_id: Option<String>,
    permits: Vec<String>,
    sa_key: Option<String>,
}

static PROTECTION: std::sync::OnceLock<Protection> = std::sync::OnceLock::new();

fn protection() -> &'static Protection {
    PROTECTION.get_or_init(Protection::default)
}

/// Takes `--hw-id` and `--permits` out of the arguments.
fn take_protection(args: Vec<String>) -> Result<Vec<String>, String> {
    let mut p = Protection::default();
    let mut rest = Vec::new();
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--hw-id" => p.hw_id = Some(it.next().ok_or("--hw-id needs a value")?),
            "--permits" => p.permits.push(it.next().ok_or("--permits needs a file")?),
            "--sa-key" => p.sa_key = Some(it.next().ok_or("--sa-key needs a file")?),
            _ => rest.push(a),
        }
    }
    if (!p.permits.is_empty() || p.sa_key.is_some()) && p.hw_id.is_none() {
        return Err("--permits and --sa-key need --hw-id".into());
    }
    let _ = PROTECTION.set(p);
    Ok(rest)
}

/// The protection provider the options ask for: S-63 with a hardware
/// identifier, or unencrypted cells only.
fn decryptor() -> Box<dyn recdis_protection::CellDecryptor> {
    use recdis_protection::CellDecryptor;
    let p = protection();
    let Some(hw) = p.hw_id.as_deref() else {
        return Box::new(recdis_protection::UnencryptedOnly);
    };
    let Some(hw) = recdis_s63::HwId::parse(hw) else {
        eprintln!("--hw-id: a hardware identifier is 5 letters or digits");
        std::process::exit(2);
    };
    let mut d = recdis_s63::S63Decryptor::new(hw);
    if let Some(f) = &p.sa_key {
        match load_sa_key(f) {
            Ok((key, cert)) => {
                if let Some(c) = cert {
                    eprintln!("{f}: {}", describe_certificate(&c));
                }
                d.install_sa_key_checked(key);
            }
            Err(e) => {
                eprintln!("{f}: {e}");
                std::process::exit(2);
            }
        }
    }
    for f in &p.permits {
        match std::fs::read_to_string(f)
            .map_err(|e| e.to_string())
            .and_then(|t| d.install_permits(&t).map_err(|e| e.to_string()))
        {
            Ok(n) => eprintln!("{f}: {n} permit(s) installed"),
            Err(e) => eprintln!("{f}: {e}"),
        }
    }
    Box::new(d)
}

/// Reads the scheme administrator key from `IHO.PUB` (text) or
/// `IHO.CRT` (a DER certificate, whose self-signature is checked).
fn load_sa_key(
    file: &str,
) -> Result<(recdis_s63::PublicKey, Option<recdis_s63::SaCertificate>), String> {
    let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
    if bytes.first() == Some(&0x30) {
        let c = recdis_s63::SaCertificate::parse(&bytes).map_err(|e| e.to_string())?;
        Ok((c.key.clone(), Some(c)))
    } else {
        let text = String::from_utf8_lossy(&bytes);
        let k = recdis_s63::PublicKey::parse(&text).map_err(|e| e.to_string())?;
        Ok((k, None))
    }
}

/// "IHO S-63 Scheme Administrator, valid 2013-02-06 to 2033-03-03".
fn describe_certificate(c: &recdis_s63::SaCertificate) -> String {
    let day = |d: &str| format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..8]);
    let mut s = format!(
        "{}, valid {} to {}",
        c.common_name,
        day(&c.not_before),
        day(&c.not_after)
    );
    if c.expired_on(&recdis_s63::today()) {
        s.push_str(" (expired: the key still authenticates cells, look for a newer certificate)");
    }
    s
}

/// Checks the scheme administrator files an exchange set carries
/// (`IHO.CRT`, `IHO.PUB`) against the installed key, and says whether
/// they are damaged or hold a new key.
fn check_sa_files(dir: &std::path::Path) -> usize {
    let installed = protection()
        .sa_key
        .as_deref()
        .and_then(|f| load_sa_key(f).ok())
        .map(|(k, _)| k);
    let mut refused = 0;
    for name in ["IHO.CRT", "IHO.PUB"] {
        let path = dir.join(name);
        if !path.is_file() {
            continue;
        }
        match load_sa_key(&path.to_string_lossy()) {
            Err(e) => {
                refused += 1;
                println!("   {name:<14} refused: {e}");
            }
            Ok((key, cert)) => {
                let what = match &installed {
                    Some(k) if *k == key => "the installed scheme administrator key",
                    Some(_) => {
                        "a key DIFFERENT from the installed scheme administrator key: not used; install a new IHO key with --sa-key only after checking it with the IHO"
                    }
                    None => {
                        "a scheme administrator key (none installed: cells are not authenticated)"
                    }
                };
                println!("   {name:<14} {what}");
                if let Some(c) = cert {
                    println!("   {:<14} {}", "", describe_certificate(&c));
                }
            }
        }
    }
    refused
}

/// Opens a folder of cells with the protection options.
fn open_store(
    root: &std::path::Path,
) -> Result<
    (
        recdis_chart::ChartStore,
        Vec<recdis_chart::store::OpenIssue>,
    ),
    recdis_chart::StoreError,
> {
    recdis_chart::ChartStore::open_with(root, decryptor())
}

fn main() -> ExitCode {
    let args = match take_protection(std::env::args().skip(1).collect()) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let Some((cmd, rest)) = args.split_first() else {
        return usage();
    };
    if cmd == "chart-store" {
        return chart_store(rest);
    }
    if cmd == "render" {
        return render(rest);
    }
    if cmd == "import" {
        return import(rest);
    }
    if cmd == "s63-test-set" {
        return s63_test_set::run(rest, protection().hw_id.as_deref());
    }
    if cmd == "accuracy" {
        return accuracy::run(rest);
    }
    if cmd == "route-check" {
        return route_check::run(rest);
    }
    if cmd == "pick" {
        return match try_pick(rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
    }
    if cmd == "coverage" {
        return match try_coverage(rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
    }
    if cmd == "gdal-compare" {
        return gdal_compare::run(rest);
    }
    if cmd == "symbols" {
        return match try_symbols(rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
    }
    if cmd != "s57-info" {
        return usage();
    }
    let mut updates = false;
    let mut records = false;
    let mut geometry = false;
    let mut attributes = false;
    let mut path = None;
    for a in rest {
        match a.as_str() {
            "--updates" => updates = true,
            "--records" => records = true,
            "--geometry" => geometry = true,
            "--attributes" => attributes = true,
            p if path.is_none() && !p.starts_with("--") => path = Some(p),
            _ => return usage(),
        }
    }
    match path {
        Some(p) => s57_info(p, updates, records, geometry, attributes),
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

fn s57_info(
    path: &str,
    updates: bool,
    records: bool,
    geometry: bool,
    attributes: bool,
) -> ExitCode {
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
    if attributes {
        return print_attributes(&cell);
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
    if d.is_update() {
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
    if d.is_update() {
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

fn print_attributes(cell: &s57::CellFile) -> ExitCode {
    let (ds, _) = recdis_s57::convert::to_dataset(cell);
    for (rec, f) in cell.features.iter().zip(&ds.features) {
        let lnam = f.id.map(|i| i.to_string()).unwrap_or_default();
        let attrs: Vec<String> = f
            .attributes
            .iter()
            .map(|a| match a.value {
                recdis_model::AttributeValue::Unknown => format!("{}=?", a.code),
                ref v => format!("{}={v}", a.code),
            })
            .collect();
        println!("{} {} {lnam} {}", f.class, rec.rcid, attrs.join("|"));
    }
    ExitCode::SUCCESS
}

fn chart_store(args: &[String]) -> ExitCode {
    use recdis_model::{BBox, UsageBand};

    let Some((root, rest)) = args.split_first() else {
        return usage();
    };
    let mut load_all = false;
    let mut select = None;
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--load-all" => load_all = true,
            "--select" => {
                let v: Vec<f64> = it.by_ref().take(5).filter_map(|s| s.parse().ok()).collect();
                let [s, w, n, e, scale] = v[..] else {
                    return usage();
                };
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let scale = scale as u32;
                select = Some((BBox::new(s, w, n, e), scale));
            }
            _ => return usage(),
        }
    }
    let started = std::time::Instant::now();
    let (store, issues) = match open_store(std::path::Path::new(root)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "Opened {} cells in {:.1} s",
        store.cells().len(),
        started.elapsed().as_secs_f64()
    );
    for b in UsageBand::ALL {
        let n = store.cells().iter().filter(|c| c.usage == Some(b)).count();
        println!("  band {} {:<9} {n:>5}", b.number(), format!("{b:?}"));
    }
    let updates: usize = store.cells().iter().map(|c| c.updates.len()).sum();
    println!("  update files     {updates:>5}");
    for i in &issues {
        println!("Left out {}: {}", i.cell, i.error);
    }
    let mut failed = false;
    if load_all {
        let started = std::time::Instant::now();
        let mut features = 0;
        let mut loaded = 0;
        for c in store.cells() {
            match store.load(&c.name) {
                Ok(d) => {
                    features += d.features.len();
                    loaded += 1;
                }
                Err(e) => {
                    failed = true;
                    println!("Failed {}: {e}", c.name);
                }
            }
        }
        let total = store.cells().len();
        println!(
            "Loaded {}: {features} features in {:.1} s",
            if loaded == total {
                "every cell".to_string()
            } else {
                format!("{loaded} of {total} cells")
            },
            started.elapsed().as_secs_f64()
        );
    }
    if let Some((view, scale)) = select {
        let s = store.select(view, scale);
        println!(
            "Selected for 1:{scale} (band {}): {} cells{}",
            UsageBand::for_scale(scale).number(),
            s.cells.len(),
            if s.finer_available {
                ", larger scale data available"
            } else {
                ""
            }
        );
        for c in &s.cells {
            println!("  {} band {}", c.name, c.usage.map_or(0, UsageBand::number));
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn render(args: &[String]) -> ExitCode {
    match try_render(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn write_png(out: &str, img: &recdis_render::Image) -> Result<(), String> {
    let file = std::fs::File::create(out).map_err(|e| format!("{out}: {e}"))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), img.width, img.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .and_then(|mut wr| wr.write_image_data(&img.rgba))
        .map_err(|e| e.to_string())
}

/// Prints the pick report at a position: what the app shows on a click.
/// The cells are the ones shown at `--scale`, the tolerance 3 mm on screen.
fn try_pick(args: &[String]) -> Result<(), String> {
    use recdis_portrayal::pick::{describe, pick};

    let mut root = None;
    let (mut at, mut scale, mut meta) = (None, 20_000u32, false);
    let mut it = args.iter();
    let num = |s: Option<&String>| -> Result<f64, String> {
        s.ok_or("missing number")?
            .parse::<f64>()
            .map_err(|e| e.to_string())
    };
    while let Some(a) = it.next() {
        match a.as_str() {
            "--at" => at = Some((num(it.next())?, num(it.next())?)),
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            "--scale" => scale = num(it.next())? as u32,
            "--meta" => meta = true,
            other if root.is_none() => root = Some(other.to_string()),
            other => return Err(format!("unknown option {other}")),
        }
    }
    let root = root.ok_or("pick needs a folder")?;
    let (lat, lon) = at.ok_or("pick needs --at LAT LON")?;
    let (store, _) = open_store(std::path::Path::new(&root)).map_err(|e| e.to_string())?;
    let d = 0.001;
    let sel = store.select(
        recdis_model::geometry::BBox::new(lat - d, lon - d, lat + d, lon + d),
        scale,
    );
    let cells = sel
        .cells
        .iter()
        .map(|c| store.load(&c.name).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    let refs: Vec<_> = cells.iter().map(AsRef::as_ref).collect();
    let tolerance = 3.0 * f64::from(scale) / 1000.0;
    for h in pick(&refs, recdis_model::LonLat { lon, lat }, tolerance) {
        if !meta && h.feature.class.starts_with("M_") {
            continue;
        }
        let r = describe(h.feature);
        println!("{} ({}, cell {})", r.title, r.class, h.cell.name);
        if let Some(depth) = h.depth {
            println!("    {:<28} {depth} m", "Depth");
        }
        for (k, v) in &r.rows {
            println!("    {k:<28} {v}");
        }
    }
    Ok(())
}

/// Counts features with no look-up entry of their own.
fn try_coverage(args: &[String]) -> Result<(), String> {
    use recdis_portrayal::s52::library::Library;
    use recdis_portrayal::s52::lookup::Table;
    use recdis_portrayal::s52::settings::MarinerSettings;

    let mut root = None;
    let mut prefix = String::new();
    let mut list: Option<String> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--prefix" => prefix = it.next().cloned().ok_or("--prefix needs a value")?,
            "--list" => list = Some(it.next().cloned().ok_or("--list needs a class")?),
            other if root.is_none() => root = Some(other.to_string()),
            other => return Err(format!("unknown option {other}")),
        }
    }
    let root = root.ok_or("coverage needs a folder")?;
    let (store, _) = open_store(std::path::Path::new(&root)).map_err(|e| e.to_string())?;
    let lib = Library::builtin();
    let settings = MarinerSettings::default();
    let mut missing: BTreeMap<(String, String), usize> = BTreeMap::new();
    let (mut total, mut uncovered, mut cells) = (0usize, 0usize, 0usize);
    for c in store.cells().iter().filter(|c| c.name.starts_with(&prefix)) {
        let cell = store.load(&c.name).map_err(|e| e.to_string())?;
        cells += 1;
        for f in &cell.features {
            if list.as_deref() == Some(f.class.as_str())
                && let recdis_model::geometry::Geometry::Point(p) = &f.geometry
            {
                let attrs: Vec<String> = f
                    .attributes
                    .iter()
                    .map(|a| format!("{}={}", a.code, a.value))
                    .collect();
                println!("{} {:.6} {:.6} {}", c.name, p.lat, p.lon, attrs.join(" "));
            }
            let Some(table) = Table::for_feature(f.primitive, &settings) else {
                continue;
            };
            total += 1;
            let own = lib
                .lookup
                .find(f, table)
                .is_some_and(|e| e.class == f.class);
            if !own {
                uncovered += 1;
                *missing
                    .entry((f.class.clone(), format!("{:?}", f.primitive)))
                    .or_default() += 1;
            }
        }
    }
    let mut rows: Vec<_> = missing.into_iter().collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    println!("{cells} cells, {total} features, {uncovered} without a look-up entry");
    for ((class, primitive), n) in rows {
        println!("{n:>8}  {class:<8} {primitive}");
    }
    Ok(())
}

/// Draws every symbol of the open library, labelled, into a PNG.
fn try_symbols(args: &[String]) -> Result<(), String> {
    use recdis_model::LonLat;
    use recdis_portrayal::Palette;
    use recdis_portrayal::s52::library::Library;
    use recdis_portrayal::s52::sheet;
    use recdis_render::{Headless, Scene, View};

    let mut out = None;
    let mut palette = Palette::Day;
    let mut dpi = 96.0;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--out" => out = it.next().cloned(),
            "--dpi" => {
                dpi = it
                    .next()
                    .and_then(|v| v.parse::<f64>().ok())
                    .ok_or("--dpi needs a number")?;
            }
            "--palette" => {
                palette = match it.next().map(String::as_str) {
                    Some("day") => Palette::Day,
                    Some("dusk") => Palette::Dusk,
                    Some("night") => Palette::Night,
                    _ => return Err("palette is day, dusk or night".into()),
                }
            }
            other => return Err(format!("unknown option {other}")),
        }
    }
    let out = out.ok_or("--out is required")?;
    let lib = Library::builtin();
    let mut names: Vec<_> = lib.symbols.keys().cloned().collect();
    names.sort();
    let mut entries: Vec<(String, String)> = names.into_iter().map(|n| (n.clone(), n)).collect();
    entries.extend(sheet::generated_examples());
    let columns = 6;
    // 1:10,000: a 30 mm cell is 300 m.
    let (scale, cell_mm) = (10_000.0, 30.0);
    let cell_m = cell_mm * scale / 1000.0;
    let rows = entries.len().div_ceil(columns);
    let px_per_mm = dpi / 25.4;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    let (w, h) = (
        (columns as f64 * cell_mm * px_per_mm) as u32,
        (rows as f64 * cell_mm * px_per_mm) as u32,
    );
    let deg = cell_m / 111_320.0;
    #[allow(clippy::cast_precision_loss)]
    let view = View {
        centre: LonLat {
            lon: columns as f64 * deg / 2.0,
            lat: -(rows as f64) * deg / 2.0,
        },
        scale,
        width_px: w,
        height_px: h,
        px_per_mm,
    };
    let list = sheet::sheet(&lib, &entries, columns, cell_m);
    let mut gpu = Headless::new().map_err(|e| e.to_string())?;
    let img = gpu
        .render(&Scene::build(&list, palette), &view)
        .map_err(|e| e.to_string())?;
    write_png(&out, &img)?;
    println!("{} symbols drawn into {out}", entries.len());
    Ok(())
}

fn try_render(args: &[String]) -> Result<(), String> {
    use recdis_model::LonLat;
    use recdis_portrayal::s52::library::Library;
    use recdis_portrayal::s52::settings::{DisplayCategory, MarinerSettings};
    use recdis_portrayal::{Palette, PlainSettings};
    use recdis_render::{Headless, Scene, View};

    let Some((root, rest)) = args.split_first() else {
        return Err("missing folder".into());
    };
    let num = |s: Option<&String>| -> Result<f64, String> {
        s.ok_or("missing value")?
            .parse::<f64>()
            .map_err(|e| e.to_string())
    };
    let (mut centre, mut scale, mut out) = (None, None, None);
    let (mut w, mut h) = (1600u32, 1000u32);
    let mut palette = Palette::Day;
    let mut settings = MarinerSettings::default();
    let mut plain = false;
    let mut dpi = 96.0;
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--centre" => {
                let lat = num(it.next())?;
                let lon = num(it.next())?;
                centre = Some(LonLat { lon, lat });
            }
            "--scale" => scale = Some(num(it.next())?),
            "--out" => out = it.next().cloned(),
            "--size" => {
                let v = it.next().ok_or("missing size")?;
                let (a, b) = v.split_once('x').ok_or("size is WxH")?;
                w = a.parse().map_err(|_| "bad width")?;
                h = b.parse().map_err(|_| "bad height")?;
            }
            "--palette" => {
                palette = match it.next().map(String::as_str) {
                    Some("day") => Palette::Day,
                    Some("dusk") => Palette::Dusk,
                    Some("night") => Palette::Night,
                    _ => return Err("palette is day, dusk or night".into()),
                }
            }
            "--safety" => {
                settings.safety_contour = num(it.next())?;
                settings.safety_depth = settings.safety_contour;
                settings.deep_contour = settings.deep_contour.max(settings.safety_contour);
            }
            "--category" => {
                settings.category = match it.next().map(String::as_str) {
                    Some("base") => DisplayCategory::Base,
                    Some("standard") => DisplayCategory::Standard,
                    Some("other") => DisplayCategory::Other,
                    _ => return Err("category is base, standard or other".into()),
                }
            }
            "--boundaries" => {
                use recdis_portrayal::s52::settings::BoundaryStyle;
                settings.boundaries = match it.next().map(String::as_str) {
                    Some("plain") => BoundaryStyle::Plain,
                    Some("symbolized" | "symbolised") => BoundaryStyle::Symbolized,
                    _ => return Err("boundaries is plain or symbolized".into()),
                }
            }
            "--full-sectors" => settings.full_light_sectors = true,
            "--plain" => plain = true,
            "--dpi" => dpi = num(it.next())?,
            other => return Err(format!("unknown option {other}")),
        }
    }
    let (Some(centre), Some(scale), Some(out)) = (centre, scale, out) else {
        return Err("--centre, --scale and --out are required".into());
    };
    let view = View {
        centre,
        scale,
        width_px: w,
        height_px: h,
        px_per_mm: dpi / 25.4,
    };
    let (store, _) = open_store(std::path::Path::new(root)).map_err(|e| e.to_string())?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let sel = store.select(view.bbox(), scale as u32);
    let cells = sel
        .cells
        .iter()
        .map(|c| store.load(&c.name).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    let refs: Vec<_> = cells.iter().map(AsRef::as_ref).collect();
    let started = std::time::Instant::now();
    let list = if plain {
        let p = PlainSettings {
            safety_contour: settings.safety_contour,
            deep_contour: settings.deep_contour,
            ..PlainSettings::default()
        };
        recdis_portrayal::portray(&refs, &p)
    } else {
        recdis_portrayal::s52::portray::portray(&refs, &Library::builtin(), &settings)
    };
    let scene = Scene::build(&list, palette);
    let built = started.elapsed();
    let mut gpu = Headless::new().map_err(|e| e.to_string())?;
    let img = gpu.render(&scene, &view).map_err(|e| e.to_string())?;
    let file = std::fs::File::create(&out).map_err(|e| format!("{out}: {e}"))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), img.width, img.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .and_then(|mut wr| wr.write_image_data(&img.rgba))
        .map_err(|e| e.to_string())?;
    println!(
        "{} cells, {} draw items, {} triangles, built in {:.2} s, rendered on {}{}",
        refs.len(),
        list.items.len(),
        scene.indices.len() / 3,
        built.as_secs_f64(),
        gpu.adapter,
        if sel.finer_available {
            "; larger scale data available"
        } else {
            ""
        }
    );
    Ok(())
}
