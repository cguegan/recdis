//! Product-neutral feature model and geodesy for Recdis.
//!
//! The feature model follows the S-100 General Feature Model so that S-57 and
//! S-101 readers produce the same structures:
//! - [`feature`]: features, typed attributes, relations and datasets.
//! - [`geometry`]: points, soundings, lines, areas and bounding boxes.
//! - [`position`] and [`mercator`]: WGS 84 positions and the display projection.

pub mod feature;
pub mod geometry;
pub mod mercator;
pub mod position;

pub use feature::{Attribute, AttributeValue, Dataset, Feature, FeatureId, Primitive, UsageBand};
pub use geometry::{BBox, Geometry, LonLat, Polygon, Sounding};
pub use position::{Position, PositionError};
