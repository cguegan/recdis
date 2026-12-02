//! Route planning: waypoints, legs, distances and courses on WGS-84.
//!
//! RTZ exchange and the route check against the chart come later in
//! Phase 4.

pub mod geodesy;
pub mod route;

pub use geodesy::{Inverse, LegKind, METRES_PER_NM};
pub use route::{CrossTrack, Leg, Route, Waypoint};
