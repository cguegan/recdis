//! Product-neutral feature model and geodesy for Recdis.
//!
//! The feature model follows the S-100 General Feature Model so that S-57 and
//! S-101 readers produce the same structures. Phase 0 only defines positions
//! and the display projection.

pub mod mercator;
pub mod position;

pub use position::{Position, PositionError};
