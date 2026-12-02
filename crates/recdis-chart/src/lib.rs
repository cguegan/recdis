//! Chart store: exchange set import, spatial index, loading with updates,
//! a cache of loaded cells, and cell selection.
//!
//! - [`catalog`]: the exchange set catalogue `CATALOG.031` and CRC checks.
//! - [`store`]: the [`ChartStore`] itself.
//! - [`library`]: the [`ChartLibrary`] of installed cells, and import of
//!   exchange sets into it (new cells, updates, new editions, re-issues and
//!   cancellations, with the S-64 checks).
//!
//! A persistent on-disk cache of converted cells (SENC) comes later; cells
//! are converted when first loaded and kept in memory.

pub mod catalog;
pub mod library;
pub mod store;

pub use library::{ChartLibrary, ImportReport, Outcome, Refusal};
pub use store::{CellEntry, ChartStore, Selection, StoreError};
