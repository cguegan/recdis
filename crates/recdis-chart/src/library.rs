//! The chart library: the cells installed on this ECDIS, kept on disk, and
//! the import of exchange sets into it.
//!
//! An exchange set may hold base cells, updates, new editions, re-issues
//! and cancellations. Import checks each file (CRC, protection, S-57) and
//! applies the S-63 and S-64 rules on what may follow what:
//!
//! - a base cell is installed when the cell is new, when it is a newer
//!   edition (the old edition and its updates go), or when it is a
//!   re-issue of the installed edition carrying more updates than are
//!   installed (updates it already holds go);
//! - an update must be for the installed edition and follow the last
//!   update installed without a gap; an update already installed is
//!   reported and left alone;
//! - an update with edition 0 cancels the cell, which is removed;
//! - every update is applied on a copy first, and is refused if it does not
//!   apply.
//!
//! Every file gets an [`Outcome`] in the [`ImportReport`], so the mariner
//! sees what was installed and why anything was refused.
//!
//! On disk the library is a folder with one sub-folder per cell, holding
//! the base cell file and its updates as delivered (still encrypted when
//! they came encrypted). [`ChartStore::open`] reads it like any tree of
//! cells.

use std::fmt;
use std::path::{Path, PathBuf};

use recdis_protection::{CellDecryptor, UnencryptedOnly};
use recdis_s57::s57::{self, CellFile};
use recdis_s57::update::{self, UpdateError};

use crate::catalog;
use crate::store::{ChartStore, OpenIssue, StoreError};

/// What happened to one file of an exchange set.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// A new cell was installed.
    Installed {
        /// Its edition.
        edition: u32,
    },
    /// A newer edition replaced the installed one and its updates.
    NewEdition {
        /// Edition that was installed.
        from: u32,
        /// Edition now installed.
        to: u32,
    },
    /// A re-issue of the installed edition replaced it, bringing it to an
    /// update number.
    Reissued {
        /// Edition.
        edition: u32,
        /// Updates the re-issue includes.
        update: u32,
    },
    /// An update was applied.
    Updated {
        /// Edition.
        edition: u32,
        /// Update number.
        update: u32,
    },
    /// The producer cancelled the cell and it was removed.
    Cancelled,
    /// The file was not used.
    Refused(Refusal),
}

/// Why a file was not used.
#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    /// The file is damaged, unreadable or not a cell the protection
    /// provider accepts.
    Bad(StoreError),
    /// The same edition, with at least as many updates, is installed.
    AlreadyInstalled {
        /// Installed edition.
        edition: u32,
        /// Installed update number.
        update: u32,
    },
    /// An older edition than the one installed.
    OlderEdition {
        /// Installed edition.
        installed: u32,
        /// Edition offered.
        offered: u32,
    },
    /// An update or cancellation for a cell that is not installed.
    NotInstalled,
    /// An update for another edition than the one installed.
    WrongEdition {
        /// Installed edition.
        installed: u32,
        /// Edition the update is for.
        update: u32,
    },
    /// An update already installed.
    AlreadyApplied {
        /// Update number.
        update: u32,
        /// Last update installed.
        installed: u32,
    },
    /// An update that leaves a gap: earlier updates are missing.
    OutOfSequence {
        /// Update number expected next.
        expected: u32,
        /// Update number offered.
        found: u32,
    },
    /// The update does not apply to the installed cell.
    DoesNotApply(UpdateError),
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Installed { edition } => write!(f, "installed, edition {edition}"),
            Self::NewEdition { from, to } => {
                write!(f, "new edition {to} installed, edition {from} removed")
            }
            Self::Reissued { edition, update } => {
                write!(
                    f,
                    "re-issue installed: edition {edition} with updates to {update}"
                )
            }
            Self::Updated { edition, update } => {
                write!(f, "update {update} applied to edition {edition}")
            }
            Self::Cancelled => write!(f, "cancelled by the producer, removed"),
            Self::Refused(r) => write!(f, "refused: {r}"),
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bad(e) => write!(f, "{e}"),
            Self::AlreadyInstalled { edition, update } => write!(
                f,
                "edition {edition} with updates to {update} is already installed"
            ),
            Self::OlderEdition { installed, offered } => write!(
                f,
                "edition {offered} is older than the installed edition {installed}"
            ),
            Self::NotInstalled => write!(f, "the cell is not installed"),
            Self::WrongEdition { installed, update } => write!(
                f,
                "the update is for edition {update}, edition {installed} is installed"
            ),
            Self::AlreadyApplied { update, installed } => write!(
                f,
                "update {update} is already applied (updates to {installed} are installed)"
            ),
            Self::OutOfSequence { expected, found } => write!(
                f,
                "update {found} is out of sequence: update {expected} is needed first"
            ),
            Self::DoesNotApply(e) => write!(f, "the update does not apply: {e}"),
        }
    }
}

/// One file of an exchange set and what became of it.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportItem {
    /// Cell name.
    pub cell: String,
    /// File in the exchange set.
    pub file: PathBuf,
    /// The outcome.
    pub outcome: Outcome,
}

/// The result of importing one exchange set.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ImportReport {
    /// Every cell file, bases first, then updates in order.
    pub items: Vec<ImportItem>,
}

impl ImportReport {
    /// Files that were refused.
    pub fn refused(&self) -> impl Iterator<Item = &ImportItem> {
        self.items
            .iter()
            .filter(|i| matches!(i.outcome, Outcome::Refused(_)))
    }
}

/// A cell as installed: its edition and the last update it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Installed {
    /// Edition.
    pub edition: u32,
    /// Update number of the base file (above 0 for a re-issue).
    pub base_update: u32,
    /// Last update installed.
    pub update: u32,
}

/// Why the library itself failed (not a single file of an exchange set).
#[derive(Debug, Clone, PartialEq)]
pub enum LibraryError {
    /// A file or folder of the library or the exchange set could not be
    /// read or written.
    Io {
        /// The path.
        path: PathBuf,
        /// The system's message.
        message: String,
    },
    /// The exchange set catalogue is malformed.
    Catalog(catalog::CatalogError),
    /// A permit file could not be installed.
    Permits(recdis_protection::ProtectionError),
}

impl fmt::Display for LibraryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, message } => write!(f, "{}: {message}", path.display()),
            Self::Catalog(e) => write!(f, "catalogue: {e}"),
            Self::Permits(e) => write!(f, "permits: {e}"),
        }
    }
}

impl std::error::Error for LibraryError {}

fn io(path: &Path) -> impl Fn(std::io::Error) -> LibraryError + '_ {
    move |e| LibraryError::Io {
        path: path.to_path_buf(),
        message: e.to_string(),
    }
}

/// A file of an exchange set to import.
struct Offered {
    cell: String,
    number: u32,
    path: PathBuf,
    crc: Option<u32>,
}

/// The chart library.
pub struct ChartLibrary {
    root: PathBuf,
    decryptor: Box<dyn CellDecryptor>,
}

impl fmt::Debug for ChartLibrary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChartLibrary")
            .field("root", &self.root)
            .field("decryptor", &self.decryptor.name())
            .finish()
    }
}

impl ChartLibrary {
    /// Opens (or creates) a library folder, accepting unencrypted cells.
    pub fn open(root: &Path) -> Result<Self, LibraryError> {
        Self::open_with(root, Box::new(UnencryptedOnly))
    }

    /// Opens (or creates) a library folder with a protection provider.
    /// Permit files installed earlier (kept in the library's `PERMITS`
    /// folder) are installed into the provider again.
    pub fn open_with(root: &Path, decryptor: Box<dyn CellDecryptor>) -> Result<Self, LibraryError> {
        std::fs::create_dir_all(root).map_err(io(root))?;
        let mut lib = Self {
            root: root.to_path_buf(),
            decryptor,
        };
        let mut saved: Vec<PathBuf> = std::fs::read_dir(lib.permits_dir())
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .collect();
        saved.sort();
        for p in saved {
            let text = std::fs::read_to_string(&p).map_err(io(&p))?;
            // A saved file that no longer installs (for example under
            // another provider) is skipped, not fatal.
            let _ = lib.decryptor.install_permits(&text);
        }
        Ok(lib)
    }

    fn permits_dir(&self) -> PathBuf {
        self.root.join("PERMITS")
    }

    /// Installs a cell permit file (`PERMIT.TXT`) into the protection
    /// provider and keeps a copy in the library, so the permits are there
    /// the next time the library opens. Returns what became of each
    /// permit.
    pub fn install_permits(
        &mut self,
        text: &str,
    ) -> Result<recdis_protection::PermitReport, LibraryError> {
        let n = self
            .decryptor
            .install_permits_report(text)
            .map_err(LibraryError::Permits)?;
        let dir = self.permits_dir();
        std::fs::create_dir_all(&dir).map_err(io(&dir))?;
        let count = std::fs::read_dir(&dir).map_err(io(&dir))?.count();
        let path = dir.join(format!("PERMIT{count:04}.TXT"));
        std::fs::write(&path, text).map_err(io(&path))?;
        Ok(n)
    }

    /// The library folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Opens the installed cells as a chart store of unencrypted cells.
    pub fn store(&self) -> Result<(ChartStore, Vec<OpenIssue>), StoreError> {
        ChartStore::open(&self.root)
    }

    /// Opens the installed cells as a chart store, decrypting with a
    /// provider (give it the same permits as the library).
    pub fn store_with(
        &self,
        decryptor: Box<dyn CellDecryptor>,
    ) -> Result<(ChartStore, Vec<OpenIssue>), StoreError> {
        ChartStore::open_with(&self.root, decryptor)
    }

    fn cell_dir(&self, cell: &str) -> PathBuf {
        self.root.join(cell)
    }

    /// Names of the installed cells, sorted.
    pub fn cells(&self) -> Result<Vec<String>, LibraryError> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(&self.root)
            .map_err(io(&self.root))?
            .flatten()
        {
            let name = e.file_name().to_string_lossy().into_owned();
            if e.path().join(format!("{name}.000")).exists() {
                out.push(name);
            }
        }
        out.sort();
        Ok(out)
    }

    /// The update files installed for a cell, by number.
    fn update_files(&self, cell: &str) -> Vec<(u32, PathBuf)> {
        let mut out: Vec<(u32, PathBuf)> = std::fs::read_dir(self.cell_dir(cell))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                let n: u32 = p.extension()?.to_str()?.parse().ok()?;
                (n > 0).then_some((n, p))
            })
            .collect();
        out.sort();
        out
    }

    /// Reads, checks and parses a file (CRC, protection, S-57).
    fn read(
        &self,
        cell: &str,
        path: &Path,
        crc: Option<u32>,
    ) -> Result<(Vec<u8>, CellFile), StoreError> {
        let bytes = std::fs::read(path).map_err(|e| StoreError::Io {
            path: path.to_path_buf(),
            message: e.to_string(),
        })?;
        let plain =
            crate::store::open_cell_bytes(self.decryptor.as_ref(), cell, path, &bytes, crc)?;
        let file = s57::read_cell(&plain).map_err(|error| StoreError::S57 {
            path: path.to_path_buf(),
            error,
        })?;
        Ok((bytes, file))
    }

    /// The installed state of a cell, `None` when it is not installed.
    pub fn installed(&self, cell: &str) -> Option<Installed> {
        let base = self.cell_dir(cell).join(format!("{cell}.000"));
        let (_, file) = self.read(cell, &base, None).ok()?;
        let base_update = file.dataset.update;
        let update = self
            .update_files(cell)
            .last()
            .map_or(base_update, |(n, _)| (*n).max(base_update));
        Some(Installed {
            edition: file.dataset.edition,
            base_update,
            update,
        })
    }

    /// The installed cell with every installed update applied.
    fn current(&self, cell: &str) -> Result<CellFile, StoreError> {
        let base = self.cell_dir(cell).join(format!("{cell}.000"));
        let (_, mut file) = self.read(cell, &base, None)?;
        for (n, p) in self.update_files(cell) {
            if n <= file.dataset.update {
                continue;
            }
            let (_, u) = self.read(cell, &p, None)?;
            update::apply(&mut file, &u).map_err(|error| StoreError::Update {
                path: p.clone(),
                error,
            })?;
        }
        Ok(file)
    }

    /// Writes a file into the library through a temporary name, so a
    /// failed write never leaves half a cell.
    fn write(&self, cell: &str, number: u32, bytes: &[u8]) -> Result<(), LibraryError> {
        let dir = self.cell_dir(cell);
        std::fs::create_dir_all(&dir).map_err(io(&dir))?;
        let path = dir.join(format!("{cell}.{number:03}"));
        let tmp = dir.join(format!(".{cell}.{number:03}.tmp"));
        std::fs::write(&tmp, bytes).map_err(io(&tmp))?;
        std::fs::rename(&tmp, &path).map_err(io(&path))
    }

    fn remove_cell(&self, cell: &str) -> Result<(), LibraryError> {
        let dir = self.cell_dir(cell);
        std::fs::remove_dir_all(&dir).map_err(io(&dir))
    }

    /// Imports an exchange set (a folder with `CATALOG.031`, directly or
    /// under `ENC_ROOT`, or any tree of cell files).
    pub fn import(&self, exchange_set: &Path) -> Result<ImportReport, LibraryError> {
        let mut offered = offered_files(exchange_set)?;
        // Bases first, then updates in order, cell by cell.
        offered.sort_by(|a, b| {
            (a.number > 0, &a.cell, a.number).cmp(&(b.number > 0, &b.cell, b.number))
        });
        let mut report = ImportReport::default();
        for o in offered {
            let outcome = self.import_one(&o)?;
            report.items.push(ImportItem {
                cell: o.cell,
                file: o.path,
                outcome,
            });
        }
        Ok(report)
    }

    /// Checks an offered file against its signature file, when the
    /// protection provider authenticates (S-63 with the scheme
    /// administrator's key installed).
    fn authenticate(&self, o: &Offered) -> Result<(), StoreError> {
        if !self.decryptor.authenticates() {
            return Ok(());
        }
        let bytes = std::fs::read(&o.path).map_err(|e| StoreError::Io {
            path: o.path.clone(),
            message: e.to_string(),
        })?;
        let signature = o
            .path
            .file_name()
            .and_then(|n| signature_file_name(&n.to_string_lossy()))
            .map(|n| resolve_case(&o.path.with_file_name(n)))
            .and_then(|p| std::fs::read(p).ok())
            .map(|b| String::from_utf8_lossy(&b).into_owned());
        let id = recdis_protection::CellId {
            name: o.cell.clone(),
            edition: 0,
            update: o.number,
        };
        self.decryptor
            .authenticate(&id, &bytes, signature.as_deref())
            .map_err(|error| StoreError::Protection {
                path: o.path.clone(),
                error,
            })
    }

    fn import_one(&self, o: &Offered) -> Result<Outcome, LibraryError> {
        let refused = |r| Ok(Outcome::Refused(r));
        if let Err(e) = self.authenticate(o) {
            return refused(Refusal::Bad(e));
        }
        let (bytes, file) = match self.read(&o.cell, &o.path, o.crc) {
            Ok(r) => r,
            Err(e) => return refused(Refusal::Bad(e)),
        };
        let ds = &file.dataset;
        let installed = self.installed(&o.cell);
        if o.number == 0 {
            return match installed {
                None => {
                    self.write(&o.cell, 0, &bytes)?;
                    Ok(Outcome::Installed {
                        edition: ds.edition,
                    })
                }
                Some(i) if ds.edition > i.edition => {
                    self.remove_cell(&o.cell)?;
                    self.write(&o.cell, 0, &bytes)?;
                    Ok(Outcome::NewEdition {
                        from: i.edition,
                        to: ds.edition,
                    })
                }
                Some(i) if ds.edition < i.edition => refused(Refusal::OlderEdition {
                    installed: i.edition,
                    offered: ds.edition,
                }),
                Some(i) if ds.update > i.update => {
                    // A re-issue: it holds the updates up to its number.
                    for (n, p) in self.update_files(&o.cell) {
                        if n <= ds.update {
                            std::fs::remove_file(&p).map_err(io(&p))?;
                        }
                    }
                    self.write(&o.cell, 0, &bytes)?;
                    Ok(Outcome::Reissued {
                        edition: ds.edition,
                        update: ds.update,
                    })
                }
                Some(i) => refused(Refusal::AlreadyInstalled {
                    edition: i.edition,
                    update: i.update,
                }),
            };
        }
        let Some(i) = installed else {
            return refused(Refusal::NotInstalled);
        };
        if ds.edition == 0 {
            self.remove_cell(&o.cell)?;
            return Ok(Outcome::Cancelled);
        }
        if ds.edition != i.edition {
            return refused(Refusal::WrongEdition {
                installed: i.edition,
                update: ds.edition,
            });
        }
        if ds.update <= i.update {
            return refused(Refusal::AlreadyApplied {
                update: ds.update,
                installed: i.update,
            });
        }
        if ds.update != i.update + 1 {
            return refused(Refusal::OutOfSequence {
                expected: i.update + 1,
                found: ds.update,
            });
        }
        // Apply it to a copy of the installed cell before keeping it.
        match self.current(&o.cell) {
            Ok(mut cell) => {
                if let Err(e) = update::apply(&mut cell, &file) {
                    return refused(Refusal::DoesNotApply(e));
                }
            }
            Err(e) => return refused(Refusal::Bad(e)),
        }
        self.write(&o.cell, ds.update, &bytes)?;
        Ok(Outcome::Updated {
            edition: ds.edition,
            update: ds.update,
        })
    }
}

/// The S-63 signature file name of a cell file: its third character, the
/// usage band digit, as the letter eight places after `A` (`GB61021A.000`
/// is signed by `GBN1021A.000`).
fn signature_file_name(cell_file: &str) -> Option<String> {
    let mut chars: Vec<char> = cell_file.chars().collect();
    let d = chars.get(2)?.to_digit(10)?;
    chars[2] = char::from(b'H' + u8::try_from(d).ok()?);
    Some(chars.into_iter().collect())
}

/// Finds a file whatever the case of its name: exchange sets made on one
/// system often name files in another case than their catalogue.
pub(crate) fn resolve_case(path: &Path) -> PathBuf {
    if path.exists() {
        return path.to_path_buf();
    }
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return path.to_path_buf();
    };
    let dir = resolve_case(dir);
    std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .find(|e| e.file_name().eq_ignore_ascii_case(name))
        .map_or_else(|| dir.join(name), |e| e.path())
}

/// The cell files of an exchange set, with their CRCs from the catalogue.
fn offered_files(root: &Path) -> Result<Vec<Offered>, LibraryError> {
    let number = |p: &Path| -> Option<u32> { p.extension()?.to_str()?.parse().ok() };
    let cell = |p: &Path| {
        p.file_stem()
            .map(|s| s.to_string_lossy().to_ascii_uppercase())
            .unwrap_or_default()
    };
    if let Some(cat) = crate::store::find_catalog(root) {
        let dir = cat.parent().unwrap_or(Path::new("."));
        let bytes = std::fs::read(&cat).map_err(io(&cat))?;
        let entries = catalog::read_catalog(&bytes).map_err(LibraryError::Catalog)?;
        return Ok(entries
            .iter()
            .filter(|e| e.is_cell())
            .filter_map(|e| {
                let path = resolve_case(&dir.join(&e.file));
                Some(Offered {
                    cell: cell(&path),
                    number: number(&path)?,
                    path,
                    crc: e.crc,
                })
            })
            .collect());
    }
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).map_err(io(&d))?.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Some(n) = number(&p) {
                out.push(Offered {
                    cell: cell(&p),
                    number: n,
                    path: p,
                    crc: None,
                });
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../recdis-s57/tests/data/1B5X02NE.000")
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("recdis-library-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch");
        d
    }

    #[test]
    fn installs_once_then_reports_it_installed() {
        let set = scratch("set");
        std::fs::copy(sample(), set.join("1B5X02NE.000")).expect("copy");
        let lib = ChartLibrary::open(&scratch("lib")).expect("library");
        let first = lib.import(&set).expect("import");
        assert!(matches!(first.items[0].outcome, Outcome::Installed { .. }));
        assert_eq!(lib.cells().expect("cells"), ["1B5X02NE"]);
        let again = lib.import(&set).expect("import");
        assert!(matches!(
            again.items[0].outcome,
            Outcome::Refused(Refusal::AlreadyInstalled { .. })
        ));
        // The library opens as a chart store.
        let (store, issues) = lib.store().expect("store");
        assert!(issues.is_empty());
        assert_eq!(store.cells().len(), 1);
    }

    #[test]
    fn finds_files_in_another_case() {
        let set = scratch("case");
        std::fs::copy(sample(), set.join("1b5x02ne.000")).expect("copy");
        // On a case-insensitive file system (macOS, Windows) the name as
        // asked for already opens; elsewhere the file's own name is found.
        let found = resolve_case(&set.join("1B5X02NE.000"));
        assert!(found.is_file(), "{}", found.display());
        assert!(
            found
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("1b5x02ne.000"))
        );
        assert!(!resolve_case(&set.join("MISSING.000")).exists());
    }

    #[test]
    fn an_update_without_its_cell_is_refused() {
        let set = scratch("orphan");
        // Any readable cell file named as an update stands in for one.
        std::fs::copy(sample(), set.join("1B5X02NE.001")).expect("copy");
        let lib = ChartLibrary::open(&scratch("lib-orphan")).expect("library");
        let r = lib.import(&set).expect("import");
        assert_eq!(r.items[0].outcome, Outcome::Refused(Refusal::NotInstalled));
    }
}
