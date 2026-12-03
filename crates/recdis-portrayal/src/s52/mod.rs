//! S-52 portrayal (IHO S-52 Edition 6.1 with Presentation Library 4.0).
//!
//! The pieces, in the order a feature goes through them:
//!
//! - [`library`] holds the colour and look-up tables. Recdis ships an open
//!   library of its own; the official IHO library is laid over it when a
//!   user owns it (ADR 0010).
//! - [`lookup`] picks the look-up entry for a feature.
//! - [`instruction`] parses the entry's symbology instructions.
//! - [`csp`] runs the conditional symbology procedures.
//! - [`settings`] holds the mariner's choices that steer all of it.
//! - [`portray`] puts it together into a display list.

pub mod csp;
mod declutter;
pub mod instruction;
pub mod library;
pub mod lookup;
pub mod portray;
pub mod settings;
pub mod sheet;
pub mod symbols;
pub mod text;
pub mod vector;
