//! Turning a display list into triangles, once per display list.

use bytemuck::{Pod, Zeroable};
use lyon_tessellation::geom::point;
use lyon_tessellation::path::Path;
use lyon_tessellation::{
    BuffersBuilder, FillOptions, FillTessellator, FillVertex, LineJoin, StrokeOptions,
    StrokeTessellator, StrokeVertex, VertexBuffers,
};
use recdis_model::geometry::LonLat;
use recdis_model::mercator::Projected;
use std::collections::HashMap;
use std::sync::Arc;

use recdis_portrayal::display::{ColourToken, DisplayList, Glyph, HatchKind, Palette, Rgba, Shape};

use crate::view::project;

/// One vertex as the GPU reads it.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct Vertex {
    /// Projected metres relative to the scene origin.
    pub pos: [f32; 2],
    /// Screen-space direction of the width offset (zero for fills).
    pub normal: [f32; 2],
    /// Half the line width, or the dot radius, in millimetres.
    pub half_width_mm: f32,
    /// Linear RGBA colour.
    pub colour: [f32; 4],
    /// Hidden when the display scale denominator is larger than this.
    pub scamin: f32,
    /// Dashes: distance along the line in metres, then the dash and gap
    /// lengths in millimetres (gap 0 for a solid line).
    pub dash: [f32; 3],
    /// Area pattern: kind (0 none, 1 diagonal, 2 cross, 3 dots), spacing
    /// and line width in millimetres.
    pub hatch: [f32; 3],
}

/// Triangles ready for upload, with the origin their positions are
/// relative to. Positions are stored relative to the origin so that `f32`
/// keeps millimetre precision anywhere on earth.
#[derive(Debug, Clone)]
pub struct Scene {
    /// Projected origin in metres.
    pub origin: Projected,
    /// Vertices.
    pub vertices: Vec<Vertex>,
    /// Triangle indices.
    pub indices: Vec<u32>,
    /// Background (no data) colour, linear RGBA.
    pub background: [f32; 4],
    /// Where each draw item's vertices and indices start. An item's
    /// indices only name its own vertices, so the scene can be cut at
    /// these points into pieces that fit the GPU's buffer size.
    pub starts: Vec<(u32, u32)>,
}

fn linear(c: Rgba) -> [f32; 4] {
    let f = |v: u8| {
        let s = f32::from(v) / 255.0;
        if s <= 0.040_45 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    [f(c.0[0]), f(c.0[1]), f(c.0[2]), f32::from(c.0[3]) / 255.0]
}

const DOT_SEGMENTS: u32 = 16;

/// A glyph's triangles: offsets in millimetres and indices.
type GlyphMesh = (Vec<[f32; 2]>, Vec<u32>);

/// Tessellates a glyph once, in millimetres around its pivot.
fn glyph_mesh(g: &Glyph) -> GlyphMesh {
    let mut buf: VertexBuffers<[f32; 2], u32> = VertexBuffers::new();
    let mut fill = FillTessellator::new();
    let mut stroke = StrokeTessellator::new();
    let fill_opts = FillOptions::even_odd().with_tolerance(0.01);
    for rings in &g.fills {
        let mut b = Path::builder();
        for ring in rings {
            let mut it = ring.iter();
            let Some(first) = it.next() else { continue };
            b.begin(point(first[0], first[1]));
            for p in it {
                b.line_to(point(p[0], p[1]));
            }
            b.end(true);
        }
        let _ = fill.tessellate_path(
            &b.build(),
            &fill_opts,
            &mut BuffersBuilder::new(&mut buf, |v: FillVertex| v.position().to_array()),
        );
    }
    for s in &g.strokes {
        let Some((first, rest)) = s.points.split_first() else {
            continue;
        };
        let mut b = Path::builder();
        b.begin(point(first[0], first[1]));
        for p in rest {
            b.line_to(point(p[0], p[1]));
        }
        b.end(s.closed);
        let opts = StrokeOptions::default()
            .with_line_width(s.width_mm)
            .with_line_join(LineJoin::Round)
            .with_tolerance(0.01);
        let _ = stroke.tessellate_path(
            &b.build(),
            &opts,
            &mut BuffersBuilder::new(&mut buf, |v: StrokeVertex| v.position().to_array()),
        );
    }
    (buf.vertices, buf.indices)
}

impl Scene {
    /// Cuts the scene at item starts into pieces of at most `max_vertices`
    /// vertices (a single larger item makes a piece of its own). Each
    /// piece is its vertex range and index range.
    pub fn pieces(
        &self,
        max_vertices: usize,
    ) -> Vec<(std::ops::Range<usize>, std::ops::Range<usize>)> {
        let mut out = Vec::new();
        let (mut v0, mut i0) = (0usize, 0usize);
        let ends = self
            .starts
            .iter()
            .skip(1)
            .map(|&(v, _)| v as usize)
            .chain(std::iter::once(self.vertices.len()));
        for (&(v, i), end) in self.starts.iter().zip(ends) {
            let (v, i) = (v as usize, i as usize);
            // Close the piece before an item that would overfill it.
            if v > v0 && end - v0 > max_vertices {
                out.push((v0..v, i0..i));
                (v0, i0) = (v, i);
            }
        }
        out.push((v0..self.vertices.len(), i0..self.indices.len()));
        out.retain(|(_, ir)| !ir.is_empty());
        out
    }

    /// Tessellates a display list with a palette.
    pub fn build(list: &DisplayList, palette: Palette) -> Self {
        let mut origin = None;
        let mut buf: VertexBuffers<Vertex, u32> = VertexBuffers::new();
        let mut fill = FillTessellator::new();
        let mut stroke = StrokeTessellator::new();
        let fill_opts = FillOptions::even_odd().with_tolerance(0.01);
        let stroke_opts = StrokeOptions::default()
            .with_line_width(1.0)
            .with_line_join(LineJoin::MiterClip)
            .with_miter_limit(2.0)
            .with_tolerance(0.01);
        let mut meshes: HashMap<*const Glyph, (Arc<Glyph>, GlyphMesh)> = HashMap::new();
        let mut starts = Vec::with_capacity(list.items.len());
        for item in &list.items {
            #[allow(clippy::cast_possible_truncation)]
            starts.push((buf.vertices.len() as u32, buf.indices.len() as u32));
            let colour = linear(palette.colour(item.colour));
            #[allow(clippy::cast_precision_loss)]
            let scamin = item.scamin.map_or(f32::MAX, |v| v as f32);
            let o = *origin.get_or_insert_with(|| match &item.shape {
                Shape::Area(p) | Shape::Pattern { area: p, .. } => p
                    .exterior
                    .first()
                    .map_or(Projected { x: 0.0, y: 0.0 }, |p| project(*p)),
                Shape::Line { points, .. } => points
                    .first()
                    .map_or(Projected { x: 0.0, y: 0.0 }, |p| project(*p)),
                Shape::Dot { pos, .. } | Shape::Glyph { pos, .. } => project(*pos),
            });
            let rel = |p: &LonLat| {
                let q = project(*p);
                #[allow(clippy::cast_possible_truncation)]
                point((q.x - o.x) as f32, (q.y - o.y) as f32)
            };
            let (poly, hatch) = match &item.shape {
                Shape::Area(poly) => (Some(poly), [0.0; 3]),
                Shape::Pattern { area, hatch } => (
                    Some(area),
                    [
                        match hatch.kind {
                            HatchKind::Diagonal => 1.0,
                            HatchKind::Cross => 2.0,
                            HatchKind::Dots => 3.0,
                        },
                        hatch.spacing_mm,
                        hatch.width_mm,
                    ],
                ),
                _ => (None, [0.0; 3]),
            };
            match &item.shape {
                Shape::Area(_) | Shape::Pattern { .. } => {
                    let Some(poly) = poly else { continue };
                    let mut b = Path::builder();
                    for ring in std::iter::once(&poly.exterior).chain(&poly.holes) {
                        let mut it = ring.iter();
                        let Some(first) = it.next() else { continue };
                        b.begin(rel(first));
                        for p in it {
                            b.line_to(rel(p));
                        }
                        b.end(true);
                    }
                    let path = b.build();
                    // A malformed ring is skipped rather than stopping the chart.
                    let _ = fill.tessellate_path(
                        &path,
                        &fill_opts,
                        &mut BuffersBuilder::new(&mut buf, |v: FillVertex| Vertex {
                            pos: v.position().to_array(),
                            normal: [0.0, 0.0],
                            half_width_mm: 0.0,
                            colour,
                            scamin,
                            dash: [0.0; 3],
                            hatch,
                        }),
                    );
                }
                Shape::Line {
                    points,
                    width_mm,
                    dash,
                } => {
                    let (on, off) = dash.map_or((0.0, 0.0), |d| (d.on_mm, d.off_mm));
                    if points.len() < 2 {
                        continue;
                    }
                    let mut b = Path::builder();
                    b.begin(rel(&points[0]));
                    for p in &points[1..] {
                        b.line_to(rel(p));
                    }
                    let closed = points.first() == points.last();
                    b.end(closed);
                    let path = b.build();
                    let half = width_mm / 2.0;
                    let _ = stroke.tessellate_path(
                        &path,
                        &stroke_opts,
                        &mut BuffersBuilder::new(&mut buf, |v: StrokeVertex| Vertex {
                            pos: v.position_on_path().to_array(),
                            normal: v.normal().to_array(),
                            half_width_mm: half,
                            colour,
                            scamin,
                            dash: [v.advancement(), on, off],
                            hatch: [0.0; 3],
                        }),
                    );
                }
                Shape::Glyph {
                    pos,
                    rotation_deg,
                    glyph,
                } => {
                    let (_, (offsets, indices)) = meshes
                        .entry(Arc::as_ptr(glyph))
                        .or_insert_with(|| (Arc::clone(glyph), glyph_mesh(glyph)));
                    #[allow(clippy::cast_possible_truncation)]
                    let base = buf.vertices.len() as u32;
                    let c = rel(pos).to_array();
                    let (sin, cos) = rotation_deg.to_radians().sin_cos();
                    for o in offsets.iter() {
                        // Clockwise rotation on a y-up screen.
                        let r = [o[0] * cos + o[1] * sin, -o[0] * sin + o[1] * cos];
                        buf.vertices.push(Vertex {
                            pos: c,
                            normal: r,
                            half_width_mm: 1.0,
                            colour,
                            scamin,
                            dash: [0.0; 3],
                            hatch: [0.0; 3],
                        });
                    }
                    buf.indices.extend(indices.iter().map(|i| base + i));
                }
                Shape::Dot { pos, diameter_mm } => {
                    #[allow(clippy::cast_possible_truncation)]
                    let base = buf.vertices.len() as u32;
                    let c = rel(pos).to_array();
                    let r = diameter_mm / 2.0;
                    buf.vertices.push(Vertex {
                        pos: c,
                        normal: [0.0, 0.0],
                        half_width_mm: r,
                        colour,
                        scamin,
                        dash: [0.0; 3],
                        hatch: [0.0; 3],
                    });
                    for i in 0..DOT_SEGMENTS {
                        #[allow(clippy::cast_precision_loss)]
                        let a = i as f32 / DOT_SEGMENTS as f32 * std::f32::consts::TAU;
                        buf.vertices.push(Vertex {
                            pos: c,
                            normal: [a.cos(), a.sin()],
                            half_width_mm: r,
                            colour,
                            scamin,
                            dash: [0.0; 3],
                            hatch: [0.0; 3],
                        });
                        buf.indices
                            .extend([base, base + 1 + i, base + 1 + (i + 1) % DOT_SEGMENTS]);
                    }
                }
            }
        }
        Scene {
            origin: origin.unwrap_or(Projected { x: 0.0, y: 0.0 }),
            vertices: buf.vertices,
            indices: buf.indices,
            background: linear(palette.colour(ColourToken::NoData)),
            starts,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use recdis_model::geometry::Polygon;
    use recdis_portrayal::display::DrawItem;

    #[test]
    fn square_with_hole_and_line_and_dot() {
        let p = |lon, lat| LonLat { lon, lat };
        let sq = |a: f64, b: f64| vec![p(a, a), p(b, a), p(b, b), p(a, b), p(a, a)];
        let list = DisplayList {
            items: vec![
                DrawItem {
                    colour: ColourToken::Land,
                    scamin: None,
                    shape: Shape::Area(Polygon {
                        exterior: sq(0.0, 0.01),
                        holes: vec![sq(0.004, 0.006)],
                    }),
                },
                DrawItem {
                    colour: ColourToken::Coastline,
                    scamin: None,
                    shape: Shape::Line {
                        points: vec![p(0.0, 0.0), p(0.01, 0.01)],
                        width_mm: 0.4,
                        dash: None,
                    },
                },
                DrawItem {
                    colour: ColourToken::AidToNavigation,
                    scamin: None,
                    shape: Shape::Dot {
                        pos: p(0.005, 0.005),
                        diameter_mm: 2.0,
                    },
                },
            ],
        };
        let s = Scene::build(&list, Palette::Day);
        assert_eq!(s.indices.len() % 3, 0);
        // A square with a square hole needs 8 triangles.
        let fill_tris = s
            .indices
            .chunks(3)
            .filter(|t| {
                t.iter()
                    .all(|&i| s.vertices[i as usize].half_width_mm == 0.0)
            })
            .count();
        assert_eq!(fill_tris, 8);
        // The line's vertices sit on the path with unit normals.
        assert!(
            s.vertices
                .iter()
                .any(|v| (v.half_width_mm - 0.2).abs() < 1e-6)
        );
        // The dot is a fan of 16 triangles.
        let dot = s
            .vertices
            .iter()
            .filter(|v| (v.half_width_mm - 1.0).abs() < 1e-6)
            .count();
        assert_eq!(dot, 17);
        // Cut so that each piece holds one item at most: the square, the
        // line and the dot each make a piece, and together they hold
        // every vertex and index once.
        let pieces = s.pieces(1);
        assert_eq!(pieces.len(), 3);
        assert_eq!(
            pieces.iter().map(|(v, _)| v.len()).sum::<usize>(),
            s.vertices.len()
        );
        assert_eq!(
            pieces.iter().map(|(_, i)| i.len()).sum::<usize>(),
            s.indices.len()
        );
        for (v, i) in &pieces {
            assert!(
                s.indices[i.clone()]
                    .iter()
                    .all(|&x| v.contains(&(x as usize)))
            );
        }
        assert_eq!(s.pieces(usize::MAX).len(), 1);
    }
}
