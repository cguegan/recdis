//! The chart library in the app: importing exchange sets and the S-63
//! settings (hardware identifier, scheme administrator key, permits).
//!
//! The library is a folder that Recdis manages (see [`library_dir`]). An
//! import applies the S-64 rules: new cells install, updates apply in
//! sequence, new editions and re-issues replace a cell, and anything out
//! of order, damaged, unsigned or without a permit is refused, with the
//! reason shown. The S-63 settings live in the library's `S63` folder:
//! `HW_ID.TXT` and the IHO key (`IHO.CRT` or `IHO.PUB`).

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

use eframe::egui;
use recdis_chart::{ChartLibrary, ChartStore};
use recdis_protection::{CellDecryptor, UnencryptedOnly};

/// The library folder: `RECDIS_LIBRARY` if set, else the platform's
/// application data folder (`~/Library/Application Support/Recdis/Charts`
/// on macOS, `%APPDATA%\Recdis\Charts` on Windows,
/// `~/.local/share/recdis/charts` on Linux).
pub fn library_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("RECDIS_LIBRARY") {
        return PathBuf::from(p);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos")
        && let Some(h) = home.clone()
    {
        return h.join("Library/Application Support/Recdis/Charts");
    }
    if cfg!(windows)
        && let Some(a) = std::env::var_os("APPDATA")
    {
        return PathBuf::from(a).join("Recdis").join("Charts");
    }
    if let Some(x) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(x).join("recdis/charts");
    }
    home.map_or_else(
        || PathBuf::from("recdis-charts"),
        |h| h.join(".local/share/recdis/charts"),
    )
}

/// The S-63 settings kept in a library.
#[derive(Debug, Default, Clone)]
struct S63Settings {
    hw_id: Option<String>,
    /// The installed IHO key file.
    sa_key: Option<PathBuf>,
}

fn s63_dir(lib: &Path) -> PathBuf {
    lib.join("S63")
}

fn load_settings(lib: &Path) -> S63Settings {
    let dir = s63_dir(lib);
    let hw_id = std::fs::read_to_string(dir.join("HW_ID.TXT"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let sa_key = ["IHO.CRT", "IHO.PUB"]
        .iter()
        .map(|n| dir.join(n))
        .find(|p| p.is_file());
    S63Settings { hw_id, sa_key }
}

/// Reads the IHO key from `IHO.CRT` (checked certificate) or `IHO.PUB`.
/// Returns the key and a line describing it.
fn read_sa_key(path: &Path) -> Result<(recdis_s63::PublicKey, String), String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.first() == Some(&0x30) {
        let c = recdis_s63::SaCertificate::parse(&bytes).map_err(|e| e.to_string())?;
        let day = |d: &str| format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..8]);
        let mut what = format!(
            "{}, certificate valid {} to {}",
            c.common_name,
            day(&c.not_before),
            day(&c.not_after)
        );
        if c.expired_on(&recdis_s63::today()) {
            what.push_str(" (expired)");
        }
        Ok((c.key, what))
    } else {
        let key = recdis_s63::PublicKey::parse(&String::from_utf8_lossy(&bytes))
            .map_err(|e| e.to_string())?;
        Ok((key, "IHO public key (text)".into()))
    }
}

/// A protection provider for the library: S-63 when a hardware
/// identifier is set (with the IHO key and the saved permits), otherwise
/// unencrypted cells only.
fn decryptor(lib: &Path, settings: &S63Settings) -> Box<dyn CellDecryptor> {
    let Some(hw) = settings.hw_id.as_deref().and_then(recdis_s63::HwId::parse) else {
        return Box::new(UnencryptedOnly);
    };
    let mut d = recdis_s63::S63Decryptor::new(hw);
    if let Some((key, _)) = settings.sa_key.as_deref().and_then(|p| read_sa_key(p).ok()) {
        d.install_sa_key_checked(key);
    }
    let mut saved: Vec<PathBuf> = std::fs::read_dir(lib.join("PERMITS"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    saved.sort();
    for p in saved {
        if let Ok(t) = std::fs::read_to_string(&p) {
            let _ = d.install_permits(&t);
        }
    }
    Box::new(d)
}

/// One line of an import report.
#[derive(Debug, Clone)]
struct Line {
    text: String,
    refused: bool,
}

/// What a finished import sends back.
struct Done {
    lines: Vec<Line>,
}

/// The library state and its windows.
pub struct Charts {
    dir: PathBuf,
    settings: S63Settings,
    /// Windows open.
    import_open: bool,
    s63_open: bool,
    /// Path fields.
    import_path: String,
    hw_id_text: String,
    report: Vec<Line>,
    running: Option<Receiver<Done>>,
    s63_message: Vec<Line>,
    /// Set when the library changed and the chart should reopen it.
    changed: bool,
}

impl Charts {
    /// The library at [`library_dir`].
    pub fn new() -> Self {
        let dir = library_dir();
        let settings = load_settings(&dir);
        Self {
            hw_id_text: settings.hw_id.clone().unwrap_or_default(),
            dir,
            settings,
            import_open: false,
            s63_open: false,
            import_path: String::new(),
            report: Vec::new(),
            running: None,
            s63_message: Vec::new(),
            changed: false,
        }
    }

    /// Whether the library holds any cells.
    pub fn has_cells(&self) -> bool {
        ChartLibrary::open(&self.dir)
            .and_then(|l| l.cells())
            .is_ok_and(|c| !c.is_empty())
    }

    /// Opens the library's cells as a chart store, decrypting S-63 cells
    /// with the settings. Returns the store and how many cells were left
    /// out.
    pub fn open_store(&self) -> Result<(ChartStore, usize), String> {
        let lib = ChartLibrary::open(&self.dir).map_err(|e| e.to_string())?;
        let (store, issues) = lib
            .store_with(decryptor(&self.dir, &self.settings))
            .map_err(|e| e.to_string())?;
        Ok((store, issues.len()))
    }

    /// True once after the library changed (an import finished, a key or
    /// permits were installed): the chart should reopen it.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// The "Charts" menu.
    pub fn menu_ui(&mut self, ui: &mut egui::Ui) -> MenuAction {
        let mut action = MenuAction::None;
        ui.menu_button("Charts", |ui| {
            if ui.button("Import exchange set…").clicked() {
                self.import_open = true;
                ui.close();
            }
            if ui.button("S-63 settings…").clicked() {
                self.s63_open = true;
                ui.close();
            }
            ui.separator();
            if ui.button("Show the chart library").clicked() {
                action = MenuAction::ShowLibrary;
                ui.close();
            }
            if ui.button("Open a folder of ENCs…").clicked() {
                if let Some(f) = rfd::FileDialog::new().pick_folder() {
                    action = MenuAction::OpenFolder(f);
                }
                ui.close();
            }
        });
        action
    }

    /// Takes folders dropped on the window as exchange sets to import.
    pub fn take_dropped(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        if let Some(p) = dropped.into_iter().next() {
            let dir = if p.is_file() {
                p.parent().map(Path::to_path_buf).unwrap_or(p)
            } else {
                p
            };
            self.import_path = dir.display().to_string();
            self.import_open = true;
        }
    }

    /// The import and S-63 windows.
    pub fn windows_ui(&mut self, ctx: &egui::Context) {
        self.poll();
        self.import_window(ctx);
        self.s63_window(ctx);
    }

    fn poll(&mut self) {
        if let Some(rx) = &self.running
            && let Ok(done) = rx.try_recv()
        {
            self.report = done.lines;
            self.running = None;
            self.changed = true;
        }
    }

    fn import_window(&mut self, ctx: &egui::Context) {
        let mut open = self.import_open;
        egui::Window::new("Import exchange set")
            .open(&mut open)
            .default_width(560.0)
            .show(ctx, |ui| {
                ui.label(
                    "Choose an exchange set: a folder with ENC_ROOT or CATALOG.031, \
                     or a folder holding a PERMIT.TXT. You can also drop a folder on the window.",
                );
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.import_path)
                            .desired_width(380.0)
                            .hint_text("exchange set folder"),
                    );
                    if ui.button("Choose…").clicked()
                        && let Some(f) = rfd::FileDialog::new().pick_folder()
                    {
                        self.import_path = f.display().to_string();
                    }
                });
                ui.horizontal(|ui| {
                    let busy = self.running.is_some();
                    if ui
                        .add_enabled(
                            !busy && !self.import_path.trim().is_empty(),
                            egui::Button::new("Import"),
                        )
                        .clicked()
                    {
                        self.start_import(PathBuf::from(self.import_path.trim()));
                    }
                    if busy {
                        ui.spinner();
                        ui.label("Importing…");
                    }
                });
                ui.small(format!("Library: {}", self.dir.display()));
                if self.settings.hw_id.is_none() {
                    ui.small("No S-63 hardware identifier set: encrypted cells will be refused.");
                }
                ui.separator();
                report_ui(ui, &self.report, "import");
            });
        self.import_open = open;
    }

    fn start_import(&mut self, set: PathBuf) {
        let dir = self.dir.clone();
        let settings = self.settings.clone();
        let (tx, rx) = mpsc::channel();
        self.running = Some(rx);
        std::thread::spawn(move || {
            let lines = import(&dir, &settings, &set);
            let _ = tx.send(Done { lines });
        });
    }

    fn s63_window(&mut self, ctx: &egui::Context) {
        let mut open = self.s63_open;
        egui::Window::new("S-63 settings")
            .open(&mut open)
            .default_width(520.0)
            .show(ctx, |ui| {
                ui.label(
                    "Encrypted ENCs (S-63) need this installation's hardware identifier \
                     (HW_ID), the IHO scheme administrator key, and the cell permits from \
                     your chart supplier.",
                );
                egui::Grid::new("s63").num_columns(2).show(ui, |ui| {
                    ui.label("Hardware identifier");
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.hw_id_text)
                                .desired_width(80.0)
                                .hint_text("5 characters"),
                        );
                        if ui.button("Save").clicked() {
                            self.save_hw_id();
                        }
                    });
                    ui.end_row();
                    ui.label("IHO key");
                    ui.horizontal(|ui| {
                        let what = self.settings.sa_key.as_deref().map_or_else(
                            || "none: cells are not authenticated".to_string(),
                            |p| read_sa_key(p).map_or_else(|e| format!("damaged: {e}"), |(_, w)| w),
                        );
                        ui.label(what);
                        if ui.button("Install IHO.CRT / IHO.PUB…").clicked()
                            && let Some(f) = rfd::FileDialog::new()
                                .add_filter("IHO key", &["CRT", "crt", "PUB", "pub"])
                                .pick_file()
                        {
                            self.install_sa_key(&f);
                        }
                    });
                    ui.end_row();
                    ui.label("Permits");
                    if ui.button("Install PERMIT.TXT…").clicked()
                        && let Some(f) = rfd::FileDialog::new()
                            .add_filter("Permit file", &["TXT", "txt"])
                            .pick_file()
                    {
                        self.install_permits(&f);
                    }
                    ui.end_row();
                });
                ui.small("The S-64 test data uses the hardware identifier 12345.");
                ui.separator();
                report_ui(ui, &self.s63_message, "s63");
            });
        self.s63_open = open;
    }

    fn note(&mut self, text: impl Into<String>, refused: bool) {
        self.s63_message.push(Line {
            text: text.into(),
            refused,
        });
    }

    fn save_hw_id(&mut self) {
        let text = self.hw_id_text.trim().to_string();
        if recdis_s63::HwId::parse(&text).is_none() {
            self.note("A hardware identifier is 5 letters or digits.", true);
            return;
        }
        let dir = s63_dir(&self.dir);
        match std::fs::create_dir_all(&dir)
            .and_then(|()| std::fs::write(dir.join("HW_ID.TXT"), &text))
        {
            Ok(()) => {
                self.settings.hw_id = Some(text);
                self.note("Hardware identifier saved.", false);
                self.changed = true;
            }
            Err(e) => self.note(format!("Could not save: {e}"), true),
        }
    }

    fn install_sa_key(&mut self, file: &Path) {
        match read_sa_key(file) {
            Err(e) => self.note(format!("{}: refused: {e}", file.display()), true),
            Ok((_, what)) => {
                let is_crt = std::fs::read(file).is_ok_and(|b| b.first() == Some(&0x30));
                let dir = s63_dir(&self.dir);
                let target = dir.join(if is_crt { "IHO.CRT" } else { "IHO.PUB" });
                let result = std::fs::create_dir_all(&dir).and_then(|()| {
                    for old in ["IHO.CRT", "IHO.PUB"] {
                        let _ = std::fs::remove_file(dir.join(old));
                    }
                    std::fs::copy(file, &target).map(|_| ())
                });
                match result {
                    Ok(()) => {
                        self.settings.sa_key = Some(target);
                        self.note(format!("IHO key installed: {what}"), false);
                        self.changed = true;
                    }
                    Err(e) => self.note(format!("Could not install the key: {e}"), true),
                }
            }
        }
    }

    fn install_permits(&mut self, file: &Path) {
        if self.settings.hw_id.is_none() {
            self.note("Set the hardware identifier first.", true);
            return;
        }
        let text = match std::fs::read_to_string(file) {
            Ok(t) => t,
            Err(e) => {
                self.note(format!("{}: {e}", file.display()), true);
                return;
            }
        };
        let lines = install_permits(&self.dir, &self.settings, &text);
        self.s63_message.extend(lines);
        self.changed = true;
    }
}

/// What the Charts menu asks the app to do.
pub enum MenuAction {
    None,
    ShowLibrary,
    OpenFolder(PathBuf),
}

fn report_ui(ui: &mut egui::Ui, lines: &[Line], id: &str) {
    egui::ScrollArea::vertical()
        .id_salt(id)
        .max_height(320.0)
        .show(ui, |ui| {
            for l in lines {
                if l.refused {
                    ui.colored_label(egui::Color32::from_rgb(0xd0, 0x40, 0x40), &l.text);
                } else {
                    ui.label(&l.text);
                }
            }
        });
}

fn line(text: impl Into<String>, refused: bool) -> Line {
    Line {
        text: text.into(),
        refused,
    }
}

fn install_permits(lib_dir: &Path, settings: &S63Settings, text: &str) -> Vec<Line> {
    let mut out = Vec::new();
    let mut lib = match ChartLibrary::open_with(lib_dir, decryptor(lib_dir, settings)) {
        Ok(l) => l,
        Err(e) => return vec![line(e.to_string(), true)],
    };
    match lib.install_permits(text) {
        Ok(r) => {
            out.push(line(
                format!("{} permit(s) installed", r.installed.len()),
                false,
            ));
            for (what, why) in r.refused {
                out.push(line(format!("Permit refused, {what}: {why}"), true));
            }
            for w in r.warnings {
                out.push(line(format!("Warning: {w}"), false));
            }
        }
        Err(e) => out.push(line(format!("Permit file refused: {e}"), true)),
    }
    out
}

/// Imports one exchange set: its `PERMIT.TXT` first, then its cells.
fn import(lib_dir: &Path, settings: &S63Settings, set: &Path) -> Vec<Line> {
    let mut out = vec![line(format!("Exchange set {}", set.display()), false)];
    let permit = set.join("PERMIT.TXT");
    if permit.is_file() {
        if settings.hw_id.is_some() {
            match std::fs::read_to_string(&permit) {
                Ok(t) => out.extend(install_permits(lib_dir, settings, &t)),
                Err(e) => out.push(line(format!("PERMIT.TXT: {e}"), true)),
            }
        } else {
            out.push(line(
                "PERMIT.TXT found but no hardware identifier is set (S-63 settings)",
                true,
            ));
        }
        if !set.join("ENC_ROOT").is_dir() && !set.join("CATALOG.031").is_file() {
            return out;
        }
    }
    let lib = match ChartLibrary::open_with(lib_dir, decryptor(lib_dir, settings)) {
        Ok(l) => l,
        Err(e) => {
            out.push(line(e.to_string(), true));
            return out;
        }
    };
    match lib.import(set) {
        Ok(report) => {
            if report.items.is_empty() {
                out.push(line("No cell files found", true));
            }
            let refused = report.refused().count();
            for i in &report.items {
                let file = i
                    .file
                    .file_name()
                    .map_or_else(String::new, |f| f.to_string_lossy().into_owned());
                let bad = matches!(i.outcome, recdis_chart::library::Outcome::Refused(_));
                out.push(line(format!("{file}: {}", i.outcome), bad));
            }
            out.push(line(
                format!(
                    "{} file(s) imported, {refused} refused",
                    report.items.len() - refused
                ),
                refused > 0,
            ));
        }
        Err(e) => out.push(line(format!("Import failed: {e}"), true)),
    }
    out
}
