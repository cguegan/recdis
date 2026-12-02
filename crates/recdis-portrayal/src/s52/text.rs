//! Chart text as glyph shapes: names, light descriptions and sounding
//! figures, drawn from an open font's outlines so they go through the same
//! symbol pipeline as everything else.
//!
//! The font is Ubuntu Light (Ubuntu Font Licence), the one egui already
//! ships, read with `skrifa`; outlines are lightly emboldened for
//! legibility.

use std::sync::OnceLock;

use skrifa::instance::{LocationRef, Size};
use skrifa::metrics::{GlyphMetrics, Metrics};
use skrifa::outline::{DrawSettings, OutlineGlyphCollection, OutlinePen};
use skrifa::{FontRef, GlyphId, MetadataProvider};

use crate::display::{Glyph, GlyphStroke};

/// Millimetres per point.
pub const MM_PER_PT: f32 = 0.3528;
/// Extra stroke round each letter, as a share of the body size.
const EMBOLDEN: f32 = 0.035;
/// Segments per curve when flattening outlines.
const CURVE_STEPS: usize = 4;

/// The bundled font, parsed once.
struct Font {
    font: FontRef<'static>,
    outlines: OutlineGlyphCollection<'static>,
    advances: GlyphMetrics<'static>,
    metrics: Metrics,
}

impl Font {
    fn glyph(&self, c: char) -> Option<GlyphId> {
        self.font.charmap().map(c)
    }

    fn advance(&self, id: GlyphId) -> f32 {
        self.advances.advance_width(id).unwrap_or(0.0)
    }

    fn units_per_em(&self) -> f32 {
        f32::from(self.metrics.units_per_em.max(1))
    }
}

fn face() -> &'static Font {
    static FONT: OnceLock<Font> = OnceLock::new();
    FONT.get_or_init(|| {
        let font = FontRef::new(epaint_default_fonts::UBUNTU_LIGHT)
            .unwrap_or_else(|e| panic!("bundled font: {e}"));
        Font {
            outlines: font.outline_glyphs(),
            advances: font.glyph_metrics(Size::unscaled(), LocationRef::default()),
            metrics: font.metrics(Size::unscaled(), LocationRef::default()),
            font,
        }
    })
}

struct Rings {
    rings: Vec<Vec<[f32; 2]>>,
    pos: [f32; 2],
    scale: f32,
    dx: f32,
}

impl Rings {
    fn pt(&self, x: f32, y: f32) -> [f32; 2] {
        [(x + self.dx) * self.scale, y * self.scale]
    }
}

impl OutlinePen for Rings {
    fn move_to(&mut self, x: f32, y: f32) {
        self.pos = [x, y];
        let p = self.pt(x, y);
        self.rings.push(vec![p]);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.pos = [x, y];
        let p = self.pt(x, y);
        if let Some(r) = self.rings.last_mut() {
            r.push(p);
        }
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let [x0, y0] = self.pos;
        for i in 1..=CURVE_STEPS {
            #[allow(clippy::cast_precision_loss)]
            let t = i as f32 / CURVE_STEPS as f32;
            let u = 1.0 - t;
            self.line_to(
                u * u * x0 + 2.0 * u * t * x1 + t * t * x,
                u * u * y0 + 2.0 * u * t * y1 + t * t * y,
            );
        }
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let [x0, y0] = self.pos;
        for i in 1..=CURVE_STEPS {
            #[allow(clippy::cast_precision_loss)]
            let t = i as f32 / CURVE_STEPS as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            self.line_to(
                a * x0 + b * x1 + c * x2 + d * x,
                a * y0 + b * y1 + c * y2 + d * y,
            );
        }
    }

    fn close(&mut self) {}
}

/// Horizontal placement of text against its point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HAlign {
    /// Centred.
    Centre,
    /// Ending at the point.
    Right,
    /// Starting at the point.
    Left,
}

/// Vertical placement of text against its point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VAlign {
    /// Baseline at the point.
    Bottom,
    /// Centred on the capitals.
    Centre,
    /// Capitals hanging from the point.
    Top,
}

/// Moves every point of a font contour `d` mm to the left of its
/// direction of travel. TrueType outer contours run clockwise and holes
/// counter-clockwise (y up), so this thickens the strokes of the letters
/// either way, at no cost in triangles, where an outline stroke would
/// quadruple them.
fn embolden(ring: &[[f32; 2]], d: f32) -> Vec<[f32; 2]> {
    let n = ring.len();
    let unit = |a: [f32; 2], b: [f32; 2]| {
        let (x, y) = (b[0] - a[0], b[1] - a[1]);
        let l = x.hypot(y);
        if l > 1e-6 { [x / l, y / l] } else { [0.0, 0.0] }
    };
    (0..n)
        .map(|i| {
            let p = ring[i];
            let a = unit(ring[(i + n - 1) % n], p);
            let b = unit(p, ring[(i + 1) % n]);
            // Left normals of the two edges, and their bisector.
            let (na, nb) = ([-a[1], a[0]], [-b[1], b[0]]);
            let m = [na[0] + nb[0], na[1] + nb[1]];
            let l = m[0].hypot(m[1]);
            if l < 1e-6 {
                return p;
            }
            // Keep the offset at d from both edges, within limits at
            // sharp corners.
            let k = (2.0 / l).min(2.0);
            [p[0] + m[0] / l * d * k, p[1] + m[1] / l * d * k]
        })
        .collect()
}

/// Text laid out as one glyph, in millimetres around its point. `size_mm`
/// is the body size; `offset_mm` moves the text (x right, y up).
pub fn layout(text: &str, size_mm: f32, h: HAlign, v: VAlign, offset_mm: [f32; 2]) -> Glyph {
    let f = face();
    let scale = size_mm / f.units_per_em();
    let mut b = Rings {
        rings: Vec::new(),
        pos: [0.0, 0.0],
        scale,
        dx: 0.0,
    };
    for c in text.chars() {
        let Some(id) = f.glyph(c) else { continue };
        if let Some(outline) = f.outlines.get(id) {
            let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
            // A glyph that fails to draw is left out, not fatal.
            let _ = outline.draw(settings, &mut b);
        }
        b.dx += f.advance(id);
    }
    let width = b.dx * scale;
    let cap = f.metrics.cap_height.map_or(0.7 * size_mm, |c| c * scale);
    let x = match h {
        HAlign::Centre => -width / 2.0,
        HAlign::Right => -width,
        HAlign::Left => 0.0,
    };
    let y = match v {
        VAlign::Bottom => 0.0,
        VAlign::Centre => -cap / 2.0,
        VAlign::Top => -cap,
    };
    let shift = |p: [f32; 2]| [p[0] + x + offset_mm[0], p[1] + y + offset_mm[1]];
    let rings: Vec<Vec<[f32; 2]>> = b
        .rings
        .into_iter()
        .filter(|r| r.len() >= 3)
        .map(|r| embolden(&r, EMBOLDEN * size_mm / 2.0))
        .map(|r| r.into_iter().map(shift).collect())
        .collect();
    Glyph {
        fills: if rings.is_empty() {
            Vec::new()
        } else {
            vec![rings]
        },
        strokes: Vec::new(),
    }
}

/// The width of text in millimetres at a body size.
pub fn width(text: &str, size_mm: f32) -> f32 {
    let f = face();
    let units: f32 = text
        .chars()
        .filter_map(|c| f.glyph(c))
        .map(|id| f.advance(id))
        .sum();
    units * size_mm / f.units_per_em()
}

/// A sounding figure (after SNDFRM04 in spirit): whole metres, with the
/// decimetres as a smaller lowered figure for depths under 31 m; drying
/// heights are underlined. Centred on the sounding.
pub fn sounding(depth: f64, size_mm: f32) -> Glyph {
    let d = depth.abs();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let tenths = (d * 10.0).floor() as u64;
    let (whole, frac) = (tenths / 10, tenths % 10);
    let main = whole.to_string();
    let small = (d < 31.0 && frac > 0).then(|| frac.to_string());
    let w_main = width(&main, size_mm);
    let w_small = small.as_ref().map_or(0.0, |s| width(s, size_mm * 0.75));
    let left = -(w_main + w_small) / 2.0;
    let mut g = layout(&main, size_mm, HAlign::Left, VAlign::Centre, [left, 0.0]);
    if let Some(s) = small {
        let sub = layout(
            &s,
            size_mm * 0.75,
            HAlign::Left,
            VAlign::Centre,
            [left + w_main, -0.3 * size_mm],
        );
        g.fills.extend(sub.fills);
        g.strokes.extend(sub.strokes);
    }
    if depth < 0.0 {
        let y = -0.45 * size_mm;
        g.strokes.push(GlyphStroke {
            points: vec![[left, y], [left + w_main, y]],
            width_mm: 0.1 * size_mm,
            closed: false,
        });
    }
    g
}

/// Formats attribute values with a C `printf` format as S-52 `TE` uses:
/// `%s`, `%d`, `%5.1lf` and the like. Missing values give `None`.
pub fn printf(format: &str, values: &[Option<String>]) -> Option<String> {
    let mut out = String::new();
    let mut vals = values.iter();
    let mut chars = format.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let mut spec = String::new();
        while let Some(&n) = chars.peek() {
            chars.next();
            if n.is_ascii_alphabetic() && n != 'l' {
                spec.push(n);
                break;
            }
            spec.push(n);
        }
        if spec == "%" {
            out.push('%');
            continue;
        }
        let v = vals.next()?.as_ref()?;
        let kind = spec.chars().last().unwrap_or('s');
        let precision = spec.split('.').nth(1).and_then(|p| {
            p.trim_end_matches(|c: char| c.is_ascii_alphabetic())
                .parse::<usize>()
                .ok()
        });
        match kind {
            'f' => {
                let x: f64 = v.parse().ok()?;
                out.push_str(&format!("{x:.*}", precision.unwrap_or(1)));
            }
            'd' => {
                let x: f64 = v.parse().ok()?;
                #[allow(clippy::cast_possible_truncation)]
                out.push_str(&(x.round() as i64).to_string());
            }
            _ => out.push_str(v),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embolden_moves_outer_contours_out_and_holes_in() {
        // A clockwise square (outer contour) grows; counter-clockwise
        // (a hole) shrinks.
        let cw = [[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]];
        let out = embolden(&cw, 0.1);
        assert!((out[0][0] + 0.1).abs() < 1e-5 && (out[0][1] + 0.1).abs() < 1e-5);
        let ccw: Vec<_> = cw.iter().rev().copied().collect();
        let inn = embolden(&ccw, 0.1);
        assert!((inn[3][0] - 0.1).abs() < 1e-5 && (inn[3][1] - 0.1).abs() < 1e-5);
    }

    #[test]
    fn layout_places_text() {
        let g = layout("Key West", 3.5, HAlign::Centre, VAlign::Bottom, [0.0, 0.0]);
        let xs: Vec<f32> = g.fills[0].iter().flatten().map(|p| p[0]).collect();
        let (lo, hi) = xs
            .iter()
            .fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
        assert!((lo + hi).abs() < 0.6, "centred: {lo}..{hi}");
        assert!(hi - lo > 8.0 && hi - lo < 20.0, "{}", hi - lo);
        let left = layout("A", 3.5, HAlign::Left, VAlign::Top, [0.0, 0.0]);
        // Within the thickening of the outline (at most 0.12 mm here).
        assert!(
            left.fills[0]
                .iter()
                .flatten()
                .all(|p| p[0] >= -0.13 && p[1] <= 0.13)
        );
        assert!(
            layout("", 3.5, HAlign::Left, VAlign::Top, [0.0, 0.0])
                .fills
                .is_empty()
        );
    }

    #[test]
    fn soundings() {
        let deep = sounding(42.7, 2.5);
        let shallow = sounding(4.3, 2.5);
        // 42.7 shows "42" only; 4.3 shows "4" and a small "3".
        assert!(!deep.fills.is_empty() && !shallow.fills.is_empty());
        assert_eq!(
            sounding(-1.2, 2.5)
                .strokes
                .iter()
                .filter(|s| !s.closed)
                .count(),
            1
        );
        assert!(width("42", 2.5) > width("4", 2.5));
    }

    #[test]
    fn printf_formats() {
        let s = |v: &str| Some(v.to_string());
        assert_eq!(
            printf("clr %4.1lf", &[s("12.25")]).as_deref(),
            Some("clr 12.2")
        );
        assert_eq!(printf("%s, %s", &[s("A"), s("B")]).as_deref(), Some("A, B"));
        assert_eq!(printf("%d m", &[s("12.6")]).as_deref(), Some("13 m"));
        assert_eq!(printf("by %s", &[None]), None);
        assert_eq!(printf("100%%", &[]).as_deref(), Some("100%"));
    }
}
