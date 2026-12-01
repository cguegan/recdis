//! Chart store: exchange set import, spatial index, loading with updates,
//! a cache of loaded cells, and cell selection.
//!
//! - [`catalog`]: the exchange set catalogue `CATALOG.031` and CRC checks.
//! - [`store`]: the [`ChartStore`] itself.
//!
//! A persistent on-disk cache of converted cells (SENC) comes later; cells
//! are converted when first loaded and kept in memory.

pub mod catalog;
pub mod store;

pub use store::{CellEntry, ChartStore, Selection, StoreError};
