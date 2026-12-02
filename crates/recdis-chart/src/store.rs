//! The chart store: the cells of an exchange set, a spatial index over them,
//! loading with updates, a cache of loaded cells, and cell selection for a
//! view.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use recdis_model::feature::{Dataset, UsageBand};
use recdis_model::geometry::BBox;
use recdis_protection::{CellDecryptor, CellId, ProtectionError, UnencryptedOnly};
use recdis_s57::convert;
use recdis_s57::s57::{self, S57Error};
use recdis_s57::update::{self, UpdateError};
use rstar::primitives::{GeomWithData, Rectangle};
use rstar::{AABB, RTree};

use crate::catalog::{self, CatalogError, crc32};

/// One file of a cell, with the CRC the catalogue gives for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellFileRef {
    /// Path on disk.
    pub path: PathBuf,
    /// Expected CRC-32, when the catalogue lists one.
    pub crc: Option<u32>,
}

/// One cell known to the store.
#[derive(Debug, Clone, PartialEq)]
pub struct CellEntry {
    /// Cell name, for example `US5FL14M`.
    pub name: String,
    /// Navigational purpose, from the third character of the name (the
    /// S-57 naming convention) or from the cell itself.
    pub usage: Option<UsageBand>,
    /// The base cell file (`.000`).
    pub base: CellFileRef,
    /// Update files in sequence (`.001`, `.002`, ...).
    pub updates: Vec<CellFileRef>,
    /// Coverage. West is greater than east when the cell crosses the
    /// antimeridian.
    pub bbox: BBox,
}

/// Why the store could not open or load a cell.
#[derive(Debug, Clone, PartialEq)]
pub enum StoreError {
    /// A file could not be read.
    Io {
        /// The file.
        path: PathBuf,
        /// The system's message.
        message: String,
    },
    /// The exchange set catalogue is malformed.
    Catalog(CatalogError),
    /// A file's CRC does not match the catalogue: the file is damaged or
    /// was changed after the exchange set was made.
    CrcMismatch {
        /// The file.
        path: PathBuf,
        /// CRC the catalogue gives.
        expected: u32,
        /// CRC of the file on disk.
        actual: u32,
    },
    /// The cell is encrypted, or the protection provider refused it.
    Protection {
        /// The file.
        path: PathBuf,
        /// The provider's reason.
        error: ProtectionError,
    },
    /// A file is not a valid S-57 cell.
    S57 {
        /// The file.
        path: PathBuf,
        /// What is wrong.
        error: S57Error,
    },
    /// An update could not be applied.
    Update {
        /// The update file.
        path: PathBuf,
        /// What is wrong.
        error: UpdateError,
    },
    /// The producer has cancelled the cell (an update with edition 0).
    Cancelled(String),
    /// No cell of that name is in the store.
    UnknownCell(String),
    /// The cell has no geometry to give it a coverage.
    NoCoverage(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, message } => write!(f, "{}: {message}", path.display()),
            Self::Catalog(e) => write!(f, "catalogue: {e}"),
            Self::CrcMismatch {
                path,
                expected,
                actual,
            } => write!(
                f,
                "{}: CRC is {actual:08X}, the catalogue says {expected:08X}; the file is damaged",
                path.display()
            ),
            Self::Protection { path, error } => write!(f, "{}: {error}", path.display()),
            Self::S57 { path, error } => write!(f, "{}: {error}", path.display()),
            Self::Update { path, error } => write!(f, "{}: {error}", path.display()),
            Self::Cancelled(n) => write!(f, "cell {n} has been cancelled by its producer"),
            Self::UnknownCell(n) => write!(f, "cell {n} is not in the chart store"),
            Self::NoCoverage(n) => write!(f, "cell {n} has no coverage"),
        }
    }
}

impl std::error::Error for StoreError {}

/// The cells chosen for one view, in drawing order (coarsest band first, so
/// finer data is drawn over it).
#[derive(Debug, Clone, PartialEq)]
pub struct Selection<'a> {
    /// Cells to draw.
    pub cells: Vec<&'a CellEntry>,
    /// True when cells of a finer band than the display scale calls for
    /// cover part of the view (S-52 "larger scale data available").
    pub finer_available: bool,
}

type IndexItem = GeomWithData<Rectangle<[f64; 2]>, usize>;

/// Number of loaded cells kept in memory by default.
pub const DEFAULT_CACHE_CELLS: usize = 64;

/// The chart store.
pub struct ChartStore {
    cells: Vec<CellEntry>,
    by_name: BTreeMap<String, usize>,
    index: RTree<IndexItem>,
    decryptor: Box<dyn CellDecryptor>,
    cache: Mutex<VecDeque<(usize, Arc<Dataset>)>>,
    cache_cells: usize,
}

impl fmt::Debug for ChartStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChartStore")
            .field("cells", &self.cells.len())
            .field("decryptor", &self.decryptor.name())
            .finish_non_exhaustive()
    }
}

/// A cell left out when the store was opened, and why.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenIssue {
    /// Cell name.
    pub cell: String,
    /// The reason.
    pub error: StoreError,
}

fn read_file(path: &Path) -> Result<Vec<u8>, StoreError> {
    std::fs::read(path).map_err(|e| StoreError::Io {
        path: path.to_path_buf(),
        message: e.to_string(),
    })
}

fn usage_from_name(name: &str) -> Option<UsageBand> {
    let c = name.as_bytes().get(2)?;
    UsageBand::from_number(c.checked_sub(b'0')?)
}

fn update_number(path: &Path) -> Option<u32> {
    path.extension()?.to_str()?.parse().ok()
}

/// Finds the exchange set catalogue: `CATALOG.031` in `root` or in
/// `root/ENC_ROOT`, whatever the case of the name.
/// A cell's name from its file name, in capitals.
fn cell_name(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().to_ascii_uppercase())
        .unwrap_or_default()
}

/// Checks a cell file's CRC and makes it plain. The catalogue CRC of an
/// unencrypted file covers the file; for an S-63 encrypted file it covers
/// the decrypted cell, so it is checked after decryption.
pub(crate) fn open_cell_bytes(
    decryptor: &dyn CellDecryptor,
    name: &str,
    path: &Path,
    bytes: &[u8],
    crc: Option<u32>,
) -> Result<Vec<u8>, StoreError> {
    let check = |data: &[u8]| match crc {
        Some(expected) if crc32(data) != expected => Err(StoreError::CrcMismatch {
            path: path.to_path_buf(),
            expected,
            actual: crc32(data),
        }),
        _ => Ok(()),
    };
    let encrypted = !recdis_protection::looks_like_plain_iso8211(bytes);
    if !encrypted {
        check(bytes)?;
    }
    let id = CellId {
        name: name.to_string(),
        edition: 0,
        update: update_number(path).unwrap_or(0),
    };
    let plain = decryptor
        .decrypt(&id, bytes)
        .map_err(|error| StoreError::Protection {
            path: path.to_path_buf(),
            error,
        })?;
    if encrypted {
        check(&plain)?;
    }
    Ok(plain)
}

pub(crate) fn find_catalog(root: &Path) -> Option<PathBuf> {
    for dir in [root.to_path_buf(), root.join("ENC_ROOT")] {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            if e.file_name().eq_ignore_ascii_case("CATALOG.031") {
                return Some(e.path());
            }
        }
    }
    None
}

fn scan_cells(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            scan_cells(&p, out);
        } else if p.extension().is_some_and(|x| x == "000") {
            out.push(p);
        }
    }
}

impl ChartStore {
    /// Opens a folder of ENCs with the default protection provider, which
    /// accepts unencrypted cells only.
    ///
    /// The folder is an exchange set (with `CATALOG.031`, directly or under
    /// `ENC_ROOT`) or any tree of cell files. Cells that cannot be used are
    /// left out and listed in the second value; the store opens anyway.
    pub fn open(root: &Path) -> Result<(Self, Vec<OpenIssue>), StoreError> {
        Self::open_with(root, Box::new(UnencryptedOnly))
    }

    /// Opens a folder of ENCs with a given protection provider.
    pub fn open_with(
        root: &Path,
        decryptor: Box<dyn CellDecryptor>,
    ) -> Result<(Self, Vec<OpenIssue>), StoreError> {
        let mut store = Self {
            cells: Vec::new(),
            by_name: BTreeMap::new(),
            index: RTree::new(),
            decryptor,
            cache: Mutex::new(VecDeque::new()),
            cache_cells: DEFAULT_CACHE_CELLS,
        };
        let mut issues = Vec::new();
        let candidates = match find_catalog(root) {
            Some(cat) => Self::from_catalog(&cat)?,
            None => {
                let mut bases = Vec::new();
                scan_cells(root, &mut bases);
                bases.sort();
                bases
                    .into_iter()
                    .map(|b| {
                        // Every update file next to the base, in order. A
                        // re-issued base already holds its first updates,
                        // so its own files may start later than .001.
                        let stem = b.file_stem().map(std::ffi::OsStr::to_os_string);
                        let mut numbered: Vec<(u32, PathBuf)> = b
                            .parent()
                            .and_then(|d| std::fs::read_dir(d).ok())
                            .into_iter()
                            .flatten()
                            .flatten()
                            .map(|e| e.path())
                            .filter(|p| p.file_stem().map(std::ffi::OsStr::to_os_string) == stem)
                            .filter_map(|p| update_number(&p).filter(|n| *n > 0).map(|n| (n, p)))
                            .collect();
                        numbered.sort();
                        let updates = numbered
                            .into_iter()
                            .map(|(_, path)| CellFileRef { path, crc: None })
                            .collect();
                        (CellFileRef { path: b, crc: None }, updates, None)
                    })
                    .collect()
            }
        };
        let mut items = Vec::new();
        for (base, updates, bbox) in candidates {
            let name = base
                .path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let mut entry = CellEntry {
                usage: usage_from_name(&name),
                name: name.clone(),
                base,
                updates,
                bbox: bbox.unwrap_or(BBox::new(0.0, 0.0, 0.0, 0.0)),
            };
            let checked = if bbox.is_some() {
                store.check_not_cancelled(&entry)
            } else {
                // No coverage in the catalogue: load the cell to find it.
                store
                    .load_entry(&entry)
                    .and_then(|d| {
                        entry.usage = d.usage.or(entry.usage);
                        d.bbox.ok_or_else(|| StoreError::NoCoverage(name.clone()))
                    })
                    .map(|b| entry.bbox = b)
            };
            if let Err(error) = checked {
                issues.push(OpenIssue { cell: name, error });
                continue;
            }
            let i = store.cells.len();
            for b in entry.bbox.split_antimeridian() {
                items.push(GeomWithData::new(
                    Rectangle::from_corners([b.west, b.south], [b.east, b.north]),
                    i,
                ));
            }
            store.by_name.insert(name, i);
            store.cells.push(entry);
        }
        store.index = RTree::bulk_load(items);
        Ok((store, issues))
    }

    /// Base cells, their updates and coverage from the catalogue.
    #[allow(clippy::type_complexity)]
    fn from_catalog(
        path: &Path,
    ) -> Result<Vec<(CellFileRef, Vec<CellFileRef>, Option<BBox>)>, StoreError> {
        let root = path.parent().unwrap_or(Path::new("."));
        let entries = catalog::read_catalog(&read_file(path)?).map_err(StoreError::Catalog)?;
        let mut bases = BTreeMap::new();
        // Updates are matched to their base by cell name: an S-63 exchange
        // set keeps them in their own folders (`GB/NAME/1/0/NAME.000`,
        // `GB/NAME/1/1/NAME.001`).
        let mut updates: BTreeMap<String, Vec<(u32, CellFileRef)>> = BTreeMap::new();
        for e in entries.iter().filter(|e| e.is_cell()) {
            let p = crate::library::resolve_case(&root.join(&e.file));
            let Some(n) = update_number(&p) else {
                continue;
            };
            let r = CellFileRef {
                path: p.clone(),
                crc: e.crc,
            };
            if n == 0 {
                bases.insert(p, (r, e.bbox));
            } else {
                updates.entry(cell_name(&p)).or_default().push((n, r));
            }
        }
        Ok(bases
            .into_iter()
            .map(|(p, (r, bbox))| {
                let mut u = updates.remove(&cell_name(&p)).unwrap_or_default();
                u.sort_by_key(|(n, _)| *n);
                (r, u.into_iter().map(|(_, r)| r).collect(), bbox)
            })
            .collect())
    }

    /// Reads one file: checks its CRC, passes it through the protection
    /// provider and parses it.
    fn read_cell_file(&self, name: &str, f: &CellFileRef) -> Result<s57::CellFile, StoreError> {
        let bytes = read_file(&f.path)?;
        let plain = open_cell_bytes(self.decryptor.as_ref(), name, &f.path, &bytes, f.crc)?;
        s57::read_cell(&plain).map_err(|error| StoreError::S57 {
            path: f.path.clone(),
            error,
        })
    }

    /// A cancelled cell's last update has edition 0. Reading only that small
    /// file keeps opening a large exchange set fast.
    fn check_not_cancelled(&self, e: &CellEntry) -> Result<(), StoreError> {
        let Some(last) = e.updates.last() else {
            return Ok(());
        };
        let u = self.read_cell_file(&e.name, last)?;
        if u.dataset.edition == 0 {
            return Err(StoreError::Cancelled(e.name.clone()));
        }
        Ok(())
    }

    fn load_entry(&self, e: &CellEntry) -> Result<Dataset, StoreError> {
        let mut cell = self.read_cell_file(&e.name, &e.base)?;
        for u in &e.updates {
            let upd = self.read_cell_file(&e.name, u)?;
            update::apply(&mut cell, &upd).map_err(|error| match error {
                UpdateError::CellCancelled => StoreError::Cancelled(e.name.clone()),
                error => StoreError::Update {
                    path: u.path.clone(),
                    error,
                },
            })?;
        }
        // Geometry problems leave single features without geometry; the
        // reader tests hold the cells to zero problems.
        Ok(convert::to_dataset(&cell).0)
    }

    /// Sets how many loaded cells are kept in memory (at least one).
    pub fn set_cache_cells(&mut self, n: usize) {
        self.cache_cells = n.max(1);
    }

    /// Every usable cell, in name order of the catalogue or the folder.
    pub fn cells(&self) -> &[CellEntry] {
        &self.cells
    }

    /// A cell by name.
    pub fn cell(&self, name: &str) -> Option<&CellEntry> {
        self.by_name.get(name).map(|&i| &self.cells[i])
    }

    /// Loads a cell with all its updates, from the cache when it is there.
    pub fn load(&self, name: &str) -> Result<Arc<Dataset>, StoreError> {
        let &i = self
            .by_name
            .get(name)
            .ok_or_else(|| StoreError::UnknownCell(name.to_string()))?;
        {
            let mut cache = self.cache.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(pos) = cache.iter().position(|(j, _)| *j == i) {
                let hit = cache.remove(pos).map(|(_, d)| d);
                if let Some(d) = hit {
                    cache.push_front((i, Arc::clone(&d)));
                    return Ok(d);
                }
            }
        }
        // Loading runs outside the lock so other views stay responsive.
        let d = Arc::new(self.load_entry(&self.cells[i])?);
        let mut cache = self.cache.lock().unwrap_or_else(|p| p.into_inner());
        cache.retain(|(j, _)| *j != i);
        cache.push_front((i, Arc::clone(&d)));
        cache.truncate(self.cache_cells);
        Ok(d)
    }

    /// Cells whose coverage meets the box, in no particular order.
    pub fn cells_in(&self, view: BBox) -> Vec<&CellEntry> {
        let mut found: Vec<usize> = view
            .split_antimeridian()
            .into_iter()
            .flat_map(|b| {
                self.index
                    .locate_in_envelope_intersecting(AABB::from_corners(
                        [b.west, b.south],
                        [b.east, b.north],
                    ))
                    .map(|it| it.data)
                    .collect::<Vec<_>>()
            })
            .collect();
        found.sort_unstable();
        found.dedup();
        found.into_iter().map(|i| &self.cells[i]).collect()
    }

    /// Chooses the cells to draw for a view at a display scale (the
    /// denominator, 50 000 for 1:50 000).
    ///
    /// Cells of the band the scale calls for and every coarser band are
    /// drawn, coarsest first. Finer cells are left out, so a small-scale
    /// view is not cluttered with harbour detail, and reported through
    /// [`Selection::finer_available`]. Cells without a known band are
    /// treated as the finest.
    pub fn select(&self, view: BBox, scale_denominator: u32) -> Selection<'_> {
        let target = UsageBand::for_scale(scale_denominator);
        let band = |c: &CellEntry| c.usage.unwrap_or(UsageBand::Berthing);
        let mut cells = Vec::new();
        let mut finer_available = false;
        for c in self.cells_in(view) {
            if band(c) <= target {
                cells.push(c);
            } else {
                finer_available = true;
            }
        }
        cells.sort_by(|a, b| band(a).cmp(&band(b)).then_with(|| a.name.cmp(&b.name)));
        Selection {
            cells,
            finer_available,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_band_from_cell_name() {
        assert_eq!(usage_from_name("US5FL14M"), Some(UsageBand::Harbour));
        assert_eq!(usage_from_name("US1GLBCF"), Some(UsageBand::Overview));
        assert_eq!(usage_from_name("GBX00001"), None);
        assert_eq!(usage_from_name("U"), None);
    }

    #[test]
    fn req_chart_006_damaged_files_are_refused_by_crc() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../recdis-s57/tests/data/1B5X02NE.000");
        let bytes = std::fs::read(&path).expect("sample");
        let (store, _) = ChartStore::open(Path::new("/nonexistent")).expect("opens empty");
        let good = CellFileRef {
            path: path.clone(),
            crc: Some(crc32(&bytes)),
        };
        assert!(store.read_cell_file("1B5X02NE", &good).is_ok());
        let bad = CellFileRef {
            path,
            crc: Some(crc32(&bytes) ^ 1),
        };
        assert!(matches!(
            store.read_cell_file("1B5X02NE", &bad),
            Err(StoreError::CrcMismatch { .. })
        ));
    }

    #[test]
    fn update_numbers_from_extension() {
        assert_eq!(update_number(Path::new("a/US5FL14M.000")), Some(0));
        assert_eq!(update_number(Path::new("a/US5FL14M.012")), Some(12));
        assert_eq!(update_number(Path::new("a/README.TXT")), None);
    }
}
