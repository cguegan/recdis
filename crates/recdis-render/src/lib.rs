//! Chart renderer: draws a portrayal display list with wgpu, in a window
//! or headless.
//!
//! - [`view`]: the view (centre, scale, size, pixel pitch) and conversions.
//! - [`scene`]: display list to triangles, once per display list.
//! - [`gpu`]: the wgpu pipeline that draws a scene into any render pass.
//! - [`headless`]: offscreen rendering to an image.
//!
//! Lines and dots keep their width in millimetres at every scale: the
//! shader offsets their vertices on the screen, so zooming never
//! re-tessellates.

pub mod gpu;
pub mod headless;
pub mod scene;
pub mod view;

pub use gpu::ChartRenderer;
pub use headless::{Headless, Image, RenderError};
pub use scene::Scene;
pub use view::View;
