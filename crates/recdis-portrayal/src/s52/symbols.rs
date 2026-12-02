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

/// Length of a light's sector legs, mm.
const SECTOR_LEG_MM: f32 = 25.0;
/// Radius of a light's sector arc, mm.
const SECTOR_ARC_MM: f32 = 20.0;

/// A point `r` mm from the pivot on a bearing (degrees clockwise from
/// north), y up.
fn on_bearing(deg: f32, r: f32) -> [f32; 2] {
    let (s, c) = deg.to_radians().sin_cos();
    [r * s, r * c]
}

/// A dashed line from the pivot along a bearing: 3.6 mm dashes, 1.8 mm gaps.
fn dashed_leg(deg: f32, len: f32) -> Vec<GlyphStroke> {
    let mut out = Vec::new();
    let mut d = 0.0;
    while d < len {
        let e = (d + 3.6_f32).min(len);
        out.push(GlyphStroke {
            points: vec![on_bearing(deg, d), on_bearing(deg, e)],
            width_mm: 0.32,
            closed: false,
        });
        d = e + 1.8;
    }
    out
}

/// A sector light (`R_SEC_{from}_{to}_{token}[_{radius}[_N]]`, bearings in
/// tenths of a degree from seaward, arc radius in mm, 20 by default): black dashed legs along the sector limits and an
/// arc in the light's colour on a black edge, as LIGHTS06 draws them.
fn sector(it: &mut std::str::Split<'_, char>) -> Option<Symbol> {
    #[allow(clippy::cast_precision_loss)]
    let tenth = |s: &str| s.parse::<i64>().ok().map(|v| v as f32 / 10.0);
    let a = tenth(it.next()?)?;
    let b = tenth(it.next()?)?;
    let token = it.next()?.to_string();
    let radius = it
        .next()
        .and_then(|r| r.parse::<u8>().ok())
        .map_or(SECTOR_ARC_MM, f32::from);
    // `_N` at the end: no legs, the sector limits are drawn full length.
    let legs = it.next() != Some("N");
    // The legs point from the light out to sea: the bearings reversed.
    let (from, to) = (a + 180.0, b + 180.0);
    let span = (to - from).rem_euclid(360.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = ((span / 3.0).ceil() as usize).max(2);
    #[allow(clippy::cast_precision_loss)]
    let arc: Vec<[f32; 2]> = (0..=n)
        .map(|i| on_bearing(from + span * i as f32 / n as f32, radius))
        .collect();
    let mut black = Vec::new();
    if legs {
        black.extend(dashed_leg(from, SECTOR_LEG_MM));
        black.extend(dashed_leg(to, SECTOR_LEG_MM));
    }
    black.push(GlyphStroke {
        points: arc.clone(),
        width_mm: 1.3,
        closed: false,
    });
    let colour = Glyph {
        fills: Vec::new(),
        strokes: vec![GlyphStroke {
            points: arc,
            width_mm: 0.7,
            closed: false,
        }],
    };
    Some(Symbol {
        parts: vec![
            (
                "CHBLK".into(),
                0,
                Arc::new(Glyph {
                    fills: Vec::new(),
                    strokes: black,
                }),
            ),
            (token, 0, Arc::new(colour)),
        ],
    })
}

/// A ring or polyline, mm.
type Ring = Vec<[f32; 2]>;

/// Topmark shapes (S-57 TOPSHP), mm, y up, standing on `[0, 0]`: filled
/// rings and, for crosses, strokes.
fn topmark_shape(shape: u16) -> (Vec<Ring>, Vec<Ring>) {
    let up = |y: f32| vec![[-0.9, y], [0.9, y], [0.0, y + 1.3]];
    let down = |y: f32| vec![[-0.9, y + 1.3], [0.9, y + 1.3], [0.0, y]];
    match shape {
        1 => (vec![up(0.3)], vec![]),
        2 => (vec![down(0.3)], vec![]),
        3 => (vec![circle(0.0, 1.0, 0.7, 0.7, 16)], vec![]),
        4 => (
            vec![
                circle(0.0, 0.9, 0.6, 0.6, 16),
                circle(0.0, 2.2, 0.6, 0.6, 16),
            ],
            vec![],
        ),
        5 => (
            vec![vec![[-0.7, 0.3], [0.7, 0.3], [0.7, 1.7], [-0.7, 1.7]]],
            vec![],
        ),
        6 => (
            vec![vec![[-1.0, 0.3], [1.0, 0.3], [1.0, 1.3], [-1.0, 1.3]]],
            vec![],
        ),
        7 => (
            vec![],
            vec![vec![[-0.8, 0.3], [0.8, 1.9]], vec![[-0.8, 1.9], [0.8, 0.3]]],
        ),
        8 => (
            vec![],
            vec![vec![[0.0, 0.3], [0.0, 2.1]], vec![[-0.8, 1.4], [0.8, 1.4]]],
        ),
        // Two cones point to point (west), base to base (east).
        10 => (vec![up(0.3), down(1.6)], vec![]),
        11 => (vec![down(0.3), up(1.6)], vec![]),
        12 => (
            vec![vec![[0.0, 0.3], [0.8, 1.2], [0.0, 2.1], [-0.8, 1.2]]],
            vec![],
        ),
        // Two cones point up (north), point down (south).
        13 => (vec![up(0.3), up(1.6)], vec![]),
        14 => (vec![down(0.3), down(1.6)], vec![]),
        _ => (
            vec![vec![[-0.6, 0.3], [0.6, 0.3], [0.6, 1.5], [-0.6, 1.5]]],
            vec![],
        ),
    }
}

/// A topmark (`R_TOP_{shape}_{colour}_{floating}`): on top of a leaning
/// buoy when floating is 1, of an upright beacon otherwise.
fn topmark(it: &mut std::str::Split<'_, char>) -> Option<Symbol> {
    let shape: u16 = it.next()?.parse().ok()?;
    let colour: u16 = it.next()?.parse().ok()?;
    let floating = it.next()? == "1";
    // The top of the tallest buoy or beacon outline, leaned for buoys.
    let base = if floating {
        lean([0.0, 5.0])
    } else {
        [0.0, 4.6]
    };
    let at = |p: [f32; 2]| [p[0] + base[0], p[1] + base[1]];
    let (fills, lines) = topmark_shape(shape);
    let fills: Vec<Vec<[f32; 2]>> = fills
        .into_iter()
        .map(|r| r.into_iter().map(at).collect())
        .collect();
    let mut strokes: Vec<GlyphStroke> = fills
        .iter()
        .map(|r| GlyphStroke {
            points: r.clone(),
            width_mm: 0.2,
            closed: true,
        })
        .collect();
    // A short staff from the structure to the mark.
    strokes.push(GlyphStroke {
        points: vec![base, at([0.0, 0.3])],
        width_mm: 0.3,
        closed: false,
    });
    let colour_strokes: Vec<GlyphStroke> = lines
        .into_iter()
        .map(|l| GlyphStroke {
            points: l.into_iter().map(at).collect(),
            width_mm: 0.4,
            closed: false,
        })
        .collect();
    let mut parts = Vec::new();
    if !fills.is_empty() || !colour_strokes.is_empty() {
        parts.push((
            colour_token(colour).to_string(),
            0,
            Arc::new(Glyph {
                fills: vec![fills].into_iter().filter(|f| !f.is_empty()).collect(),
                strokes: colour_strokes,
            }),
        ));
    }
    parts.push((
        "CHBLK".into(),
        0,
        Arc::new(Glyph {
            fills: Vec::new(),
            strokes,
        }),
    ));
    Some(Symbol { parts })
}

/// Daymark board outlines (S-57 TOPSHP), mm, y up, standing on `[0, 0]`,
/// convex.
fn daymark_outline(shape: u16) -> Ring {
    match shape {
        12 => vec![[0.0, 0.3], [1.1, 1.4], [0.0, 2.5], [-1.1, 1.4]],
        20 => vec![[-1.3, 0.3], [1.3, 0.3], [1.3, 1.9], [-1.3, 1.9]],
        21 => vec![[-0.8, 0.3], [0.8, 0.3], [0.8, 2.7], [-0.8, 2.7]],
        24 => vec![[-1.2, 0.3], [1.2, 0.3], [0.0, 2.4]],
        25 => vec![[0.0, 0.3], [1.2, 2.4], [-1.2, 2.4]],
        // Square (19) and the default.
        _ => vec![[-1.0, 0.3], [1.0, 0.3], [1.0, 2.3], [-1.0, 2.3]],
    }
}

/// A daymark (`R_DAY_{shape}_{colours}_{pattern}_{on}`): the board in its
/// colour bands with a black edge, on a beacon's top (on = 1), a buoy's
/// top (2), or on its own position (0).
fn daymark(it: &mut std::str::Split<'_, char>) -> Option<Symbol> {
    let shape: u16 = it.next()?.parse().ok()?;
    let colours: Vec<u16> = it
        .next()?
        .split('-')
        .filter_map(|s| s.parse().ok())
        .collect();
    let pattern: u8 = it.next()?.parse().ok()?;
    let base = match it.next()? {
        "1" => [0.0, 4.6],
        "2" => lean([0.0, 5.0]),
        _ => [0.0, 0.0],
    };
    let at = |p: [f32; 2]| [p[0] + base[0], p[1] + base[1]];
    let outline = daymark_outline(shape);
    let colours = if colours.is_empty() { vec![0] } else { colours };
    let mut parts: Vec<(String, u8, Arc<Glyph>)> = Vec::new();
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
        parts.push((
            token.into(),
            0,
            Arc::new(Glyph {
                fills: vec![vec![band.into_iter().map(at).collect()]],
                strokes: Vec::new(),
            }),
        ));
    }
    parts.push((
        "CHBLK".into(),
        0,
        Arc::new(Glyph {
            fills: Vec::new(),
            strokes: vec![
                GlyphStroke {
                    points: outline.into_iter().map(at).collect(),
                    width_mm: 0.2,
                    closed: true,
                },
                GlyphStroke {
                    points: vec![base, at([0.0, 0.3])],
                    width_mm: 0.3,
                    closed: false,
                },
            ],
        }),
    ));
    Some(Symbol { parts })
}

/// Builds a buoy (`R_BOY_...`), beacon (`R_BCN_...`), sector light
/// (`R_SEC_...`), topmark (`R_TOP_...`) or daymark (`R_DAY_...`) symbol.
pub fn generated(name: &str) -> Option<Symbol> {
    let mut it = name.strip_prefix("R_")?.split('_');
    let kind = it.next()?;
    match kind {
        "SEC" => return sector(&mut it),
        "TOP" => return topmark(&mut it),
        "DAY" => return daymark(&mut it),
        _ => {}
    }
    let shape: u8 = it.next()?.parse().ok()?;
    let colours: Vec<u16> = it
        .next()?
        .split('-')
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse().ok())
        .collect();
    let pattern: u8 = it.next().and_then(|s| s.parse().ok()).unwrap_or(1);
    // `_M` at the end: a mooring buoy, with its ring on top.
    let mooring = it.next() == Some("M");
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
    let top = outline.iter().map(|p| p[1]).fold(f32::MIN, f32::max);
    let outline_pts: Vec<_> = outline.into_iter().map(tilt).collect();
    let mut ring = Vec::new();
    if mooring {
        let c = tilt([0.0, top + 0.5]);
        ring.push(GlyphStroke {
            points: circle(c[0], c[1], 0.45, 0.45, 12),
            width_mm: 0.3,
            closed: true,
        });
    }
    let black = Glyph {
        fills: Vec::new(),
        strokes: ring
            .into_iter()
            .chain([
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
            ])
            .collect(),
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
        // A mooring buoy has one more black ring than a plain one.
        let rings = |n: &str| {
            generated(n)
                .expect("buoy")
                .parts
                .last()
                .map_or(0, |p| p.2.strokes.len())
        };
        assert_eq!(rings("R_BOY_6_1-5_1_M"), rings("R_BOY_6_1-5_1") + 1);
        assert!(generated("BOYCAN01").is_none());
        assert_eq!(
            generated("R_BOY_4__1").expect("no colour").parts[0].0,
            "CHGRF"
        );
    }

    #[test]
    fn sector_legs_point_out_to_sea() {
        // Visible from seaward between 212 and 159 degrees: legs on 32 and
        // 339 degrees from the light, the arc in the light's colour.
        let s = generated("R_SEC_2120_1590_LITGN").expect("sector");
        let tokens: Vec<_> = s.parts.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(tokens, ["CHBLK", "LITGN"]);
        let legs = &s.parts[0].2.strokes;
        let far = |b: f32| on_bearing(b, SECTOR_LEG_MM);
        let ends: Vec<[f32; 2]> = legs
            .iter()
            .filter_map(|l| l.points.last().copied())
            .collect();
        for b in [32.0, 339.0] {
            let e = far(b);
            assert!(
                ends.iter().any(|p| (p[0] - e[0]).hypot(p[1] - e[1]) < 0.01),
                "no leg on {b}"
            );
        }
        // The arc runs clockwise from 32 through south to 339 degrees.
        let arc = &s.parts[1].2.strokes[0].points;
        let south = on_bearing(180.0, SECTOR_ARC_MM);
        assert!(
            arc.iter()
                .any(|p| (p[0] - south[0]).hypot(p[1] - south[1]) < 0.6)
        );
        assert!(arc.iter().all(|p| p[1] < SECTOR_ARC_MM * 0.95));
    }

    #[test]
    fn full_length_sectors_drop_the_legs() {
        let with = generated("R_SEC_2120_1590_LITGN_20").expect("sector");
        let without = generated("R_SEC_2120_1590_LITGN_20_N").expect("sector");
        // Only the arc's black edge is left.
        assert!(with.parts[0].2.strokes.len() > 1);
        assert_eq!(without.parts[0].2.strokes.len(), 1);
    }

    #[test]
    fn daymarks_in_their_colours() {
        // A red-white-red board in vertical stripes on a beacon.
        let d = generated("R_DAY_21_3-1-3_2_1").expect("daymark");
        let tokens: Vec<_> = d.parts.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(tokens, ["CHRED", "CHWHT", "CHRED", "CHBLK"]);
        let low = d.parts[0].2.fills[0]
            .iter()
            .flatten()
            .map(|p| p[1])
            .fold(f32::MAX, f32::min);
        assert!(low > 4.6, "{low}");
        // No colour: grey.
        assert_eq!(
            generated("R_DAY_19__1_0").expect("grey").parts[0].0,
            "CHGRF"
        );
    }

    #[test]
    fn topmarks_sit_on_buoys_and_beacons() {
        let on_buoy = generated("R_TOP_4_2_1").expect("buoy topmark");
        let on_beacon = generated("R_TOP_4_2_0").expect("beacon topmark");
        assert_eq!(on_buoy.parts[0].0, "CHBLK");
        let low = |s: &Symbol| {
            s.parts[0].2.fills[0]
                .iter()
                .flatten()
                .map(|p| p[1])
                .fold(f32::MAX, f32::min)
        };
        assert!(low(&on_buoy) > 5.0 && low(&on_beacon) > 4.6);
        // Two spheres: two rings.
        assert_eq!(on_buoy.parts[0].2.fills[0].len(), 2);
        // A cross is drawn with strokes in its colour.
        let cross = generated("R_TOP_7_6_0").expect("cross");
        assert_eq!(cross.parts[0].0, "CHYLW");
        assert_eq!(cross.parts[0].2.strokes.len(), 2);
        // West (point to point) is narrowest at the middle, east (base to
        // base) widest there.
        let width_at_middle = |shape: u16| {
            let (rings, _) = topmark_shape(shape);
            rings
                .iter()
                .flatten()
                .filter(|p| (p[1] - 1.6).abs() < 1e-4)
                .map(|p| p[0].abs())
                .fold(0.0_f32, f32::max)
        };
        assert!(width_at_middle(10) < 0.01, "west");
        assert!(width_at_middle(11) > 0.8, "east");
    }
}
