//! The S-52 vector symbol language (Presentation Library Part I, section
//! 9.3): pen commands that draw symbols, line styles and patterns.
//!
//! Commands, separated by `;`, in units of 0.01 mm with y down from the
//! top-left of the bounding box:
//!
//! - `SPx` selects the pen colour by letter (see the colour references).
//! - `SWn` sets the pen width to n units of 0.32 mm.
//! - `STn` sets transparency: 0 opaque, 1 25 %, 2 50 %, 3 75 %.
//! - `PUx,y` moves without drawing; `PDx,y[,x,y...]` draws (a bare `PD`
//!   draws a dot).
//! - `CIr` draws a circle of radius r round the current point.
//! - `AAx,y,a` draws an arc round centre x,y through a degrees.
//! - `PM0` starts a polygon at the current point, `PM1` closes a ring and
//!   starts the next, `PM2` ends it; `FP` fills it, `EP` outlines it.

use std::collections::BTreeMap;
use std::fmt;

use crate::display::{Glyph, GlyphStroke};

/// Millimetres per unit of `SW`.
const PEN_UNIT_MM: f32 = 0.32;
/// Segments of a full circle.
const CIRCLE_SEGMENTS: usize = 24;

/// Why a vector program did not run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VectorError(pub String);

impl fmt::Display for VectorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for VectorError {}

/// Parsed colour references such as `ACHBLKBCHRED`: letter to token.
pub fn colour_refs(s: &str) -> Result<BTreeMap<char, String>, VectorError> {
    let chars: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).collect();
    if !chars.len().is_multiple_of(6) {
        return Err(VectorError(format!(
            "colour references {s}: not letter + 5-letter token"
        )));
    }
    Ok(chars
        .chunks(6)
        .map(|c| (c[0], c[1..].iter().collect()))
        .collect())
}

/// A symbol after running its program: glyphs by colour token and
/// transparency, in drawing order of first use.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Drawing {
    /// (token, transparency 0 to 3, glyph).
    pub parts: Vec<(String, u8, Glyph)>,
}

struct Pen<'a> {
    refs: &'a BTreeMap<char, String>,
    pivot: [f32; 2],
    colour: Option<char>,
    width: f32,
    transparency: u8,
    pos: [f32; 2],
    polygon: Option<Vec<Vec<[f32; 2]>>>,
    out: Drawing,
}

impl Pen<'_> {
    /// Units (0.01 mm, y down) to millimetres around the pivot, y up.
    fn mm(&self, p: [f32; 2]) -> [f32; 2] {
        [
            (p[0] - self.pivot[0]) / 100.0,
            (self.pivot[1] - p[1]) / 100.0,
        ]
    }

    fn glyph(&mut self) -> Result<&mut Glyph, VectorError> {
        let c = self
            .colour
            .ok_or_else(|| VectorError("drawing before SP".into()))?;
        let token = self
            .refs
            .get(&c)
            .ok_or_else(|| VectorError(format!("pen {c} has no colour reference")))?
            .clone();
        let t = self.transparency;
        let i = match self
            .out
            .parts
            .iter()
            .position(|(k, tr, _)| *k == token && *tr == t)
        {
            Some(i) => i,
            None => {
                self.out.parts.push((token, t, Glyph::default()));
                self.out.parts.len() - 1
            }
        };
        Ok(&mut self.out.parts[i].2)
    }

    fn stroke(&mut self, points: Vec<[f32; 2]>, closed: bool) -> Result<(), VectorError> {
        let width_mm = self.width;
        let points = points.into_iter().map(|p| self.mm(p)).collect();
        self.glyph()?.strokes.push(GlyphStroke {
            points,
            width_mm,
            closed,
        });
        Ok(())
    }

    fn circle(&self, centre: [f32; 2], r: f32) -> Vec<[f32; 2]> {
        (0..CIRCLE_SEGMENTS)
            .map(|i| {
                #[allow(clippy::cast_precision_loss)]
                let a = i as f32 / CIRCLE_SEGMENTS as f32 * std::f32::consts::TAU;
                [centre[0] + r * a.cos(), centre[1] + r * a.sin()]
            })
            .collect()
    }

    fn arc(&self, centre: [f32; 2], degrees: f32) -> Vec<[f32; 2]> {
        let [dx, dy] = [self.pos[0] - centre[0], self.pos[1] - centre[1]];
        let r = dx.hypot(dy);
        let start = dy.atan2(dx);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let n = ((degrees.abs() / 15.0).ceil() as usize).max(2);
        (1..=n)
            .map(|i| {
                #[allow(clippy::cast_precision_loss)]
                let a = start + degrees.to_radians() * i as f32 / n as f32;
                [centre[0] + r * a.cos(), centre[1] + r * a.sin()]
            })
            .collect()
    }
}

fn numbers(s: &str) -> Result<Vec<f32>, VectorError> {
    if s.trim().is_empty() {
        return Ok(Vec::new());
    }
    s.split(',')
        .map(|v| {
            v.trim()
                .parse::<f32>()
                .map_err(|_| VectorError(format!("{s}: not a number")))
        })
        .collect()
}

/// Runs a vector program. `pivot` is the pivot point in program units.
pub fn draw(
    program: &str,
    refs: &BTreeMap<char, String>,
    pivot: [f32; 2],
) -> Result<Drawing, VectorError> {
    let mut pen = Pen {
        refs,
        pivot,
        colour: None,
        width: PEN_UNIT_MM,
        transparency: 0,
        pos: [0.0, 0.0],
        polygon: None,
        out: Drawing::default(),
    };
    for cmd in program.split(';').map(str::trim).filter(|c| !c.is_empty()) {
        let (op, arg) = cmd.split_at(cmd.len().min(2));
        let n = numbers(arg).map_err(|e| VectorError(format!("{cmd}: {e}")));
        match op {
            "SP" => pen.colour = arg.chars().next(),
            "SW" => pen.width = n?.first().copied().unwrap_or(1.0).max(1.0) * PEN_UNIT_MM,
            "ST" => {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let t = n?.first().copied().unwrap_or(0.0).clamp(0.0, 3.0) as u8;
                pen.transparency = t;
            }
            "PU" => {
                let v = n?;
                if let [.., x, y] = v[..] {
                    pen.pos = [x, y];
                    if let Some(rings) = &mut pen.polygon
                        && let Some(r) = rings.last_mut()
                        && r.len() <= 1
                    {
                        *r = vec![pen.pos];
                    }
                }
            }
            "PD" => {
                let v = n?;
                let mut pts = vec![pen.pos];
                pts.extend(v.chunks_exact(2).map(|c| [c[0], c[1]]));
                pen.pos = *pts.last().unwrap_or(&pen.pos);
                if let Some(rings) = &mut pen.polygon {
                    if let Some(r) = rings.last_mut() {
                        r.extend_from_slice(&pts[1..]);
                    }
                } else if pts.len() == 1 {
                    // A dot: a pen-wide circle.
                    let c = pen.circle(pen.pos, pen.width * 50.0);
                    let c = c.into_iter().map(|p| pen.mm(p)).collect();
                    pen.glyph()?.fills.push(vec![c]);
                } else {
                    pen.stroke(pts, false)?;
                }
            }
            "CI" => {
                let r = n?.first().copied().unwrap_or(0.0);
                let ring = pen.circle(pen.pos, r);
                if let Some(rings) = &mut pen.polygon {
                    // A circle inside a polygon is a ring of its own.
                    if rings.last().is_some_and(|r| r.len() <= 1) {
                        rings.pop();
                    }
                    rings.push(ring);
                } else {
                    pen.stroke(ring, true)?;
                }
            }
            "AA" => {
                let v = n?;
                let [x, y, a] = v[..] else {
                    return Err(VectorError(format!("{cmd}: AA needs x,y,angle")));
                };
                let pts = pen.arc([x, y], a);
                let mut line = vec![pen.pos];
                line.extend_from_slice(&pts);
                pen.pos = *line.last().unwrap_or(&pen.pos);
                if let Some(rings) = &mut pen.polygon {
                    if let Some(r) = rings.last_mut() {
                        r.extend_from_slice(&pts);
                    }
                } else {
                    pen.stroke(line, false)?;
                }
            }
            "PM" => match arg.trim() {
                "0" => pen.polygon = Some(vec![vec![pen.pos]]),
                "1" => {
                    if let Some(rings) = &mut pen.polygon {
                        rings.push(vec![pen.pos]);
                    }
                }
                "2" => {
                    if let Some(rings) = &mut pen.polygon {
                        rings.retain(|r| r.len() >= 3);
                    }
                }
                other => return Err(VectorError(format!("{cmd}: PM{other}"))),
            },
            "FP" => {
                let rings = pen.polygon.take().unwrap_or_default();
                let rings: Vec<_> = rings
                    .into_iter()
                    .filter(|r| r.len() >= 3)
                    .map(|r| r.into_iter().map(|p| pen.mm(p)).collect())
                    .collect();
                if !rings.is_empty() {
                    pen.glyph()?.fills.push(rings);
                }
            }
            "EP" => {
                for r in pen.polygon.take().unwrap_or_default() {
                    if r.len() >= 2 {
                        pen.stroke(r, true)?;
                    }
                }
            }
            other => return Err(VectorError(format!("{cmd}: unknown command {other}"))),
        }
    }
    Ok(pen.out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_references() {
        let r = colour_refs("ACHBLKBCHRED").expect("refs");
        assert_eq!((r[&'A'].as_str(), r[&'B'].as_str()), ("CHBLK", "CHRED"));
        assert!(colour_refs("ACHBL").is_err());
    }

    #[test]
    fn lines_polygons_and_circles() {
        let refs = colour_refs("ACHBLKBCHRED").expect("refs");
        // A 2 mm square filled red with a black outline, pivot at its centre,
        // and a 0.5 mm black circle.
        let d = draw(
            "SPB;PU0,0;PM0;PD200,0,200,200,0,200;PM2;FP;SPA;SW2;PU0,0;PD200,0,200,200,0,200,0,0;PU100,100;CI50",
            &refs,
            [100.0, 100.0],
        )
        .expect("draws");
        assert_eq!(d.parts.len(), 2);
        let (red, _, fill) = &d.parts[0];
        assert_eq!(red, "CHRED");
        assert_eq!(
            fill.fills[0][0],
            vec![[-1.0, 1.0], [1.0, 1.0], [1.0, -1.0], [-1.0, -1.0]]
        );
        let (black, _, lines) = &d.parts[1];
        assert_eq!(black, "CHBLK");
        assert_eq!(lines.strokes.len(), 2);
        assert!((lines.strokes[0].width_mm - 0.64).abs() < 1e-6);
        assert!(lines.strokes[1].closed && lines.strokes[1].points.len() == CIRCLE_SEGMENTS);
        let r = lines.strokes[1].points[0];
        assert!((r[0] - 0.5).abs() < 1e-6 && r[1].abs() < 1e-6);
    }

    #[test]
    fn filled_circle_and_errors() {
        let refs = colour_refs("ACHBLK").expect("refs");
        let d = draw("SPA;PU100,100;PM0;CI100;PM2;FP", &refs, [100.0, 100.0]).expect("draws");
        assert_eq!(d.parts[0].2.fills[0][0].len(), CIRCLE_SEGMENTS);
        assert!(draw("PD10,10", &refs, [0.0, 0.0]).is_err());
        assert!(draw("SPZ;PD10,10", &refs, [0.0, 0.0]).is_err());
        assert!(draw("SPA;XX1", &refs, [0.0, 0.0]).is_err());
    }
}
