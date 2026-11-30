//! ISO 8211 and S-57 ENC reader for Recdis.
//!
//! Layers, lowest first:
//! - [`iso8211`]: record leaders and directories.
//! - [`ddf`]: field definitions and typed subfield values.
//! - [`s57`]: S-57 dataset, feature and vector records.
//! - [`update`]: applying update files to a base cell.
//! - [`catalogue`]: S-57 object classes and attributes.

pub mod catalogue;
pub mod ddf;
pub mod iso8211;
pub mod s57;
pub mod update;
