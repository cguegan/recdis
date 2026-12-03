//! Route planning: waypoints, legs, distances and courses on WGS-84, and
//! route exchange in RTZ (IEC 61174).
//!
//! The route check against the chart comes later in Phase 4.

pub mod check;
pub mod geodesy;
pub mod route;
pub mod rtz;

pub use geodesy::{Inverse, LegKind, METRES_PER_NM};
pub use route::{CrossTrack, Leg, Route, Waypoint};
