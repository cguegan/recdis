//! Text declutter: labels that would overlap on the screen are hidden.
//!
//! Text is drawn at a fixed size in millimetres, so two labels that sit
//! apart at a large scale run into each other as the chart zooms out. For
//! each label this pass finds the display scale at which it first
//! overlaps a label of higher display priority (or a later one of the
//! same priority, drawn over it) that is still shown there, and lowers the label's
//! SCAMIN to the scale just before it. The renderer already hides items
//! above their SCAMIN, so zooming needs no new display list and the
//! chart stays readable at every scale.
//!
//! The scales are tried in steps of 2^(1/4) (about 19 %) from 1:500 to
//! 1:50 000 000; within a step, labels may touch slightly before one is
//! hidden. A label hidden at one scale stays hidden at every smaller
//! scale, as on paper charts. S-52 leaves text placement to the
//! manufacturer; soundings and symbols are not decluttered.

use std::collections::HashMap;

use recdis_model::mercator::{self, MAX_LAT, WGS84_F};
use recdis_model::position::Position;

use crate::display::{DrawItem, Glyph, Shape};

/// Space kept clear around each label, mm.
const MARGIN_MM: f32 = 0.4;
/// Grid cell for finding neighbours, mm on the screen.
const CELL_MM: f64 = 8.0;
/// Scales tried, as denominators: 1:500 times 2^(i/4).
const STEPS_PER_DOUBLING: i32 = 4;
const FIRST_SCALE: f64 = 500.0;
const LAST_SCALE: f64 = 50_000_000.0;

/// A label's box in millimetres around its point, x right and y up.
#[derive(Debug, Clone, Copy)]
struct Bounds {
    min: [f32; 2],
    max: [f32; 2],
}

fn bounds(g: &Glyph) -> Option<Bounds> {
    let mut pts = g
        .fills
        .iter()
        .flatten()
        .flatten()
        .chain(g.strokes.iter().flat_map(|s| s.points.iter()));
    let first = *pts.next()?;
    let mut b = Bounds {
        min: first,
        max: first,
    };
    for p in pts {
        for ((lo, hi), v) in b.min.iter_mut().zip(b.max.iter_mut()).zip(p) {
            *lo = lo.min(*v);
            *hi = hi.max(*v);
        }
    }
    for (lo, hi) in b.min.iter_mut().zip(b.max.iter_mut()) {
        *lo -= MARGIN_MM;
        *hi += MARGIN_MM;
    }
    Some(b)
}

/// Mercator point scale factor at a latitude (ellipsoidal), as the view
/// uses for its scale.
fn point_scale(lat_deg: f64) -> f64 {
    let e2 = WGS84_F * (2.0 - WGS84_F);
    let phi = lat_deg.clamp(-MAX_LAT, MAX_LAT).to_radians();
    (1.0 - e2 * phi.sin().powi(2)).sqrt() / phi.cos()
}

struct Label {
    item: usize,
    /// Projected position, metres.
    x: f64,
    y: f64,
    b: Bounds,
    /// Largest scale denominator at which the label is shown.
    scamin: f64,
}

/// A label's box at a scale, mm on the screen.
fn screen_box(l: &Label, mm_per_m: f64) -> [f64; 4] {
    let (cx, cy) = (l.x * mm_per_m, l.y * mm_per_m);
    [
        cx + f64::from(l.b.min[0]),
        cy + f64::from(l.b.min[1]),
        cx + f64::from(l.b.max[0]),
        cy + f64::from(l.b.max[1]),
    ]
}

fn overlap(a: &[f64; 4], b: &[f64; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// Hides overlapping labels. `labels` lists the display list indices of
/// the text items, with each one's display priority; a higher priority
/// keeps its place, then the later label (drawn on top).
pub(crate) fn declutter(items: &mut [DrawItem], labels: &[(usize, u8)]) {
    let mut order: Vec<&(usize, u8)> = labels.iter().collect();
    // Later items are drawn over earlier ones, and cells come coarse to
    // fine: a label of a larger scale cell wins over the same label of a
    // smaller scale cell underneath it.
    order.sort_by_key(|(i, pr)| (std::cmp::Reverse(*pr), std::cmp::Reverse(*i)));
    let mut ls: Vec<Label> = Vec::with_capacity(order.len());
    for &&(i, _) in &order {
        let Some(DrawItem {
            scamin,
            shape: Shape::Glyph { pos, glyph, .. },
            ..
        }) = items.get(i)
        else {
            continue;
        };
        let Some(b) = bounds(glyph) else { continue };
        let Some(p) = Position::new(pos.lat.clamp(-MAX_LAT, MAX_LAT), pos.lon)
            .ok()
            .and_then(|p| mercator::forward(p, 0.0))
        else {
            continue;
        };
        ls.push(Label {
            item: i,
            x: p.x,
            y: p.y,
            b,
            scamin: scamin.map_or(f64::INFINITY, f64::from),
        });
    }
    if ls.len() < 2 {
        return;
    }
    // One point scale for the whole list, as the view uses one for the
    // whole screen.
    #[allow(clippy::cast_precision_loss)]
    let lat = labels
        .iter()
        .filter_map(|(i, _)| match &items.get(*i)?.shape {
            Shape::Glyph { pos, .. } => Some(pos.lat),
            _ => None,
        })
        .sum::<f64>()
        / labels.len() as f64;
    let ps = point_scale(lat);
    // Largest scale tried at which each label was shown clear (0: none).
    let mut clear = vec![0.0; ls.len()];
    let mut hidden = vec![false; ls.len()];
    let mut step = 0;
    loop {
        let scale = FIRST_SCALE * 2f64.powf(f64::from(step) / f64::from(STEPS_PER_DOUBLING));
        if scale > LAST_SCALE {
            break;
        }
        let mm_per_m = 1000.0 / (scale * ps);
        let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        let mut placed: Vec<[f64; 4]> = Vec::new();
        let mut any = false;
        for (k, l) in ls.iter().enumerate() {
            if hidden[k] || l.scamin < scale {
                continue;
            }
            any = true;
            let bx = screen_box(l, mm_per_m);
            #[allow(clippy::cast_possible_truncation)]
            let cells = |bx: &[f64; 4]| {
                let (x0, y0) = (
                    (bx[0] / CELL_MM).floor() as i64,
                    (bx[1] / CELL_MM).floor() as i64,
                );
                let (x1, y1) = (
                    (bx[2] / CELL_MM).floor() as i64,
                    (bx[3] / CELL_MM).floor() as i64,
                );
                (x0..=x1).flat_map(move |x| (y0..=y1).map(move |y| (x, y)))
            };
            let hit = cells(&bx).any(|c| {
                grid.get(&c)
                    .is_some_and(|v| v.iter().any(|&j| overlap(&placed[j], &bx)))
            });
            if hit {
                hidden[k] = true;
                continue;
            }
            clear[k] = scale;
            let j = placed.len();
            placed.push(bx);
            for c in cells(&bx) {
                grid.entry(c).or_default().push(j);
            }
        }
        if !any {
            break;
        }
        step += 1;
    }
    for (k, l) in ls.iter().enumerate() {
        if !hidden[k] {
            continue;
        }
        // Shown up to the last scale tried where it was clear; never if
        // it was never clear (it sits on a label of higher priority).
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let keep = clear[k].min(f64::from(u32::MAX)) as u32;
        let item = &mut items[l.item];
        item.scamin = Some(item.scamin.map_or(keep, |s| s.min(keep)));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::display::ColourToken;
    use recdis_model::geometry::LonLat;
    use std::sync::Arc;

    /// A label 10 mm wide and 3 mm high, centred on its point.
    fn label(lat: f64, lon: f64, scamin: Option<u32>) -> DrawItem {
        DrawItem {
            colour: ColourToken::Fixed([crate::display::Rgba([0, 0, 0, 255]); 3]),
            scamin,
            shape: Shape::Glyph {
                pos: LonLat { lon, lat },
                rotation_deg: 0.0,
                glyph: Arc::new(Glyph {
                    fills: vec![vec![vec![
                        [-5.0, -1.5],
                        [5.0, -1.5],
                        [5.0, 1.5],
                        [-5.0, 1.5],
                    ]]],
                    strokes: Vec::new(),
                }),
            },
        }
    }

    /// Two labels 0.01° of longitude apart side by side (1 113 projected
    /// metres): their boxes, 10.8 mm wide with the margins, touch near
    /// 1:93 000 at 25°N (point scale 1.103); the last step before is
    /// 1:90 500.
    #[test]
    fn lower_priority_label_hides_as_the_chart_zooms_out() {
        let mut items = vec![label(25.0, -81.0, None), label(25.0, -80.99, None)];
        declutter(&mut items, &[(0, 5), (1, 8)]);
        // The higher priority label keeps its place at every scale.
        assert_eq!(items[1].scamin, None);
        let s = f64::from(items[0].scamin.unwrap());
        assert!((70_000.0..=93_000.0).contains(&s), "{s}");
    }

    #[test]
    fn labels_apart_stay_and_scamin_is_kept() {
        // 1° apart: they meet only near 1:10 000 000, above their SCAMIN.
        let mut items = vec![
            label(25.0, -81.0, Some(1_000_000)),
            label(25.0, -80.0, Some(1_000_000)),
        ];
        declutter(&mut items, &[(0, 5), (1, 5)]);
        assert_eq!(items[0].scamin, Some(1_000_000));
        assert_eq!(items[1].scamin, Some(1_000_000));
    }

    /// The same label in a coarse cell and in a finer cell drawn over
    /// it: the finer cell's label (later) is kept, the other never shown.
    #[test]
    fn a_label_on_another_is_never_shown() {
        let mut items = vec![label(25.0, -81.0, None), label(25.0, -81.0, None)];
        declutter(&mut items, &[(0, 5), (1, 5)]);
        assert_eq!(items[0].scamin, Some(0));
        assert_eq!(items[1].scamin, None);
    }

    /// A label hidden by its own SCAMIN does not push others out.
    #[test]
    fn labels_out_of_scamin_do_not_block() {
        let mut items = vec![label(25.0, -81.0, Some(10_000)), label(25.0, -80.99, None)];
        declutter(&mut items, &[(0, 9), (1, 5)]);
        assert_eq!(items[0].scamin, Some(10_000));
        assert_eq!(items[1].scamin, None);
    }
}
