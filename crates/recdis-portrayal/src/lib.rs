//! Portrayal: features to a toolkit-free display list.
//!
//! Phase 1 holds a [`plain`] portrayal that draws depth shades, land,
//! coastline, contours, aids to navigation and dangers with fixed rules, so
//! charts can be seen before the S-52 Presentation Library is imported in
//! Phase 2. The [`display`] list is what S-52 portrayal will produce too.
//!
//! The plain portrayal is not S-52 and must not be used for navigation.

pub mod display;
pub mod pick;
pub mod plain;
pub mod s52;

pub use display::{
    ColourToken, Dash, DisplayList, DrawItem, Glyph, GlyphStroke, Hatch, HatchKind, Palette, Rgba,
    Shape,
};
pub use plain::{PlainSettings, portray};
