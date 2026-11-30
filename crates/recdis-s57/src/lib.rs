//! ISO 8211 and S-57 ENC reader for Recdis.
//!
//! Layers, lowest first:
//! - [`iso8211`]: record leaders and directories.
//! - [`ddf`]: field definitions and typed subfield values.
//! - [`s57`]: S-57 dataset, feature and vector records.
//! - [`update`]: applying update files to a base cell.
//! - [`geometry`]: points, lines and areas from the chain-node topology.
//! - [`catalogue`]: S-57 object classes and attributes.
//! - [`convert`]: a cell after updates, as a product-neutral [`recdis_model::Dataset`].

pub mod catalogue;
pub mod convert;
pub mod ddf;
pub mod geometry;
pub mod iso8211;
pub mod s57;
pub mod update;
