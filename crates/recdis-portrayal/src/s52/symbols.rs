//! Symbols: drawn from a symbol library, or for buoys and beacons built
//! by Recdis from the feature's shape and colours.
//!
//! Generated names start with `R_`, for example `R_BOY_2_3-4-3_1`: a buoy
//! of shape 2 (can) with red, green, red horizontal bands (colour pattern
//! 1). Both the paper-chart and simplified tables use them for now.

use std::sync::Arc;

use super::vector::Drawing;
use crate::display::{Glyph, GlyphStroke};

/// A ready-to-draw symbol: glyphs by colour token and transparency.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Symbol {
    /// (token, transparency, glyph), in drawing order.
    pub parts: Vec<(String, u8, Arc<Glyph>)>,
}

impl From<Drawing> for Symbol {
    fn from(d: Drawing) -> Self {
        Self {
            parts: d
                .parts
                .into_iter()
                .map(|(t, tr, g)| (t, tr, Arc::new(g)))
                .collect(),
        }
    }
}

/// The colour token of an S-57 COLOUR code.
pub fn colour_token(code: u16) -> &'static str {
    match code {
        1 => "CHWHT",
        2 => "CHBLK",
        3 => "CHRED",
        4 => "CHGRN",
        5 => "RESBL",
        6 => "CHYLW",
        7 => "CHGRD",
        8 => "CHBRN",
        9 | 11 => "CHCOR",
        10 | 12 => "CHMGD",
        13 => "CHMGF",
        _ => "CHGRF",
    }
}

/// Shear applied to buoys so they lean like paper-chart buoys.
const LEAN: f32 = 0.25;
/// Radius of the position circle, mm.
const POSITION_MM: f32 = 0.6;

fn circle(cx: f32, cy: f32, rx: f32, ry: f32, n: usize) -> Vec<[f32; 2]> {
    (0..n)
        .map(|i| {
            #[allow(clippy::cast_precision_loss)]
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            [cx + rx * a.cos(), cy + ry * a.sin()]
        })
        .collect()
}

/// Outline of a buoy shape (S-57 BOYSHP), mm, y up, upright, convex.
fn buoy_outline(shape: u8) -> Vec<[f32; 2]> {
    match shape {
        1 => vec![[-1.5, 0.6], [1.5, 0.6], [0.0, 4.2]],
        2 => vec![[-1.4, 0.6], [1.4, 0.6], [1.4, 3.8], [-1.4, 3.8]],
        3 => circle(0.0, 2.1, 1.5, 1.5, 20),
        5 => vec![[-0.5, 0.6], [0.5, 0.6], [0.3, 5.0], [-0.3, 5.0]],
        6 => circle(0.0, 2.0, 1.8, 1.2, 20),
        7 => vec![[-2.2, 0.6], [2.2, 0.6], [1.5, 3.0], [-1.5, 3.0]],
        // Pillar, and the default for other shapes.
        _ => vec![[-1.3, 0.6], [1.3, 0.6], [0.6, 4.8], [-0.6, 4.8]],
    }
}

/// Outline of a beacon shape (S-57 BCNSHP), mm, y up, upright, convex.
fn beacon_outline(shape: u8) -> Vec<[f32; 2]> {
    match shape {
        1 | 2 | 5 => vec![[-0.3, 0.6], [0.3, 0.6], [0.3, 4.5], [-0.3, 4.5]],
        6 => vec![[-1.2, 0.6], [1.2, 0.6], [0.0, 3.0]],
        // Towers and the default.
        _ => vec![[-1.2, 0.6], [1.2, 0.6], [0.6, 4.5], [-0.6, 4.5]],
    }
}

/// Clips a convex polygon to the half-plane `dot(n, p) >= d`
/// (Sutherland-Hodgman).
fn clip(poly: &[[f32; 2]], n: [f32; 2], d: f32) -> Vec<[f32; 2]> {
    let side = |p: [f32; 2]| n[0] * p[0] + n[1] * p[1] - d;
    let mut out = Vec::new();
    for (i, &a) in poly.iter().enumerate() {
        let b = poly[(i + 1) % poly.len()];
        let (sa, sb) = (side(a), side(b));
        if sa >= 0.0 {
            out.push(a);
        }
        if (sa >= 0.0) != (sb >= 0.0) {
            let t = sa / (sa - sb);
            out.push([a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]);
        }
    }
    out
}

/// Splits a convex outline into bands: horizontal for pattern 1 and the
/// default, vertical for pattern 2.
fn bands(outline: &[[f32; 2]], colours: usize, pattern: u8) -> Vec<Vec<[f32; 2]>> {
    if colours <= 1 {
        return vec![outline.to_vec()];
    }
    let axis = if pattern == 2 { 0 } else { 1 };
    let (lo, hi) = outline.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| {
        (lo.min(p[axis]), hi.max(p[axis]))
    });
    #[allow(clippy::cast_precision_loss)]
    let step = (hi - lo) / colours as f32;
    (0..colours)
        .map(|i| {
            #[allow(clippy::cast_precision_loss)]
            let i = i as f32;
            if axis == 1 {
                // Horizontal bands run top down, the S-57 colour order.
                let top = hi - step * i;
                clip(&clip(outline, [0.0, -1.0], -top), [0.0, 1.0], top - step)
            } else {
                let left = lo + step * i;
                clip(
                    &clip(outline, [1.0, 0.0], left),
                    [-1.0, 0.0],
                    -(left + step),
                )
            }
        })
        .collect()
}

fn lean(p: [f32; 2]) -> [f32; 2] {
    [p[0] + p[1] * LEAN, p[1]]
}

/// Builds a buoy (`R_BOY_...`) or beacon (`R_BCN_...`) symbol.
pub fn generated(name: &str) -> Option<Symbol> {
    let mut it = name.strip_prefix("R_")?.split('_');
    let kind = it.next()?;
    let shape: u8 = it.next()?.parse().ok()?;
    let colours: Vec<u16> = it
        .next()?
        .split('-')
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse().ok())
        .collect();
    let pattern: u8 = it.next().and_then(|s| s.parse().ok()).unwrap_or(1);
    let (outline, leaning) = match kind {
        "BOY" => (buoy_outline(shape), true),
        "BCN" => (beacon_outline(shape), false),
        _ => return None,
    };
    let tilt = |p: [f32; 2]| if leaning { lean(p) } else { p };
    let mut parts: Vec<(String, u8, Arc<Glyph>)> = Vec::new();
    let colours = if colours.is_empty() { vec![0] } else { colours };
    for (band, code) in bands(&outline, colours.len(), pattern)
        .into_iter()
        .zip(&colours)
    {
        if band.len() < 3 {
            continue;
        }
        let token = if *code == 0 {
            "CHGRF"
        } else {
            colour_token(*code)
        };
        let glyph = Glyph {
            fills: vec![vec![band.into_iter().map(tilt).collect()]],
            strokes: Vec::new(),
        };
        parts.push((token.into(), 0, Arc::new(glyph)));
    }
    let outline_pts: Vec<_> = outline.into_iter().map(tilt).collect();
    let black = Glyph {
        fills: Vec::new(),
        strokes: vec![
            GlyphStroke {
                points: outline_pts,
                width_mm: 0.3,
                closed: true,
            },
            GlyphStroke {
                points: circle(0.0, 0.0, POSITION_MM, POSITION_MM, 16),
                width_mm: 0.3,
                closed: true,
            },
        ],
    };
    parts.push(("CHBLK".into(), 0, Arc::new(black)));
    Some(Symbol { parts })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(p: &[[f32; 2]]) -> f32 {
        let mut a = 0.0;
        for (i, q) in p.iter().enumerate() {
            let r = p[(i + 1) % p.len()];
            a += q[0] * r[1] - r[0] * q[1];
        }
        a.abs() / 2.0
    }

    #[test]
    fn bands_split_the_shape() {
        let can = buoy_outline(2);
        let whole = area(&can);
        let h = bands(&can, 3, 1);
        assert_eq!(h.len(), 3);
        let sum: f32 = h.iter().map(|b| area(b)).sum();
        assert!((sum - whole).abs() < 1e-4, "{sum} vs {whole}");
        // Horizontal bands go from the top down.
        assert!(h[0].iter().all(|p| p[1] >= 2.7 - 1e-4), "{:?}", h[0]);
        let v = bands(&can, 2, 2);
        assert!(v[0].iter().all(|p| p[0] <= 1e-4) && v[1].iter().all(|p| p[0] >= -1e-4));
    }

    #[test]
    fn generated_symbols() {
        let s = generated("R_BOY_2_3-4-3_1").expect("buoy");
        let tokens: Vec<_> = s.parts.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(tokens, ["CHRED", "CHGRN", "CHRED", "CHBLK"]);
        let b = generated("R_BCN_1_6__").expect("beacon");
        assert_eq!(b.parts[0].0, "CHYLW");
        assert!(generated("R_XXX_1_3").is_none());
        assert!(generated("BOYCAN01").is_none());
        assert_eq!(
            generated("R_BOY_4__1").expect("no colour").parts[0].0,
            "CHGRF"
        );
    }
}
