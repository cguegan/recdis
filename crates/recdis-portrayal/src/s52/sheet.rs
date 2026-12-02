//! A symbol sheet: every symbol of a library in a labelled grid, to review
//! the drawings (`recdis-tools symbols`).

use std::sync::Arc;

use recdis_model::geometry::LonLat;

use super::library::Library;
use super::portray::resolve;
use super::text;
use crate::display::{DisplayList, DrawItem, Shape};

/// Buoy, beacon and topmark shapes Recdis draws, with a typical colouring
/// each:
/// (label, generated symbol name).
pub fn generated_examples() -> Vec<(String, String)> {
    let buoys = [
        (1, "conical", "3"),
        (2, "can", "4"),
        (3, "spherical", "3-1_2"),
        (4, "pillar", "2-6-2"),
        (5, "spar", "6"),
        (6, "barrel", "1"),
        (7, "super-buoy", "6"),
        (4, "pillar", "3-4-3"),
        (4, "pillar", "6-2"),
        (4, "pillar", "2-3-2"),
    ];
    let beacons = [
        (1, "stake", "3"),
        (3, "tower", "4"),
        (6, "cairn", "1"),
        (3, "tower", "6-2-6"),
    ];
    let colour_names = |c: &str| {
        c.split('_')
            .next()
            .unwrap_or("")
            .split('-')
            .map(|x| match x {
                "1" => "W",
                "2" => "B",
                "3" => "R",
                "4" => "G",
                "6" => "Y",
                _ => "?",
            })
            .collect::<Vec<_>>()
            .join("")
    };
    let mut out = Vec::new();
    for (shape, name, colours) in buoys {
        let (c, pat) = colours.split_once('_').unwrap_or((colours, "1"));
        out.push((
            format!("buoy {name} {}", colour_names(colours)),
            format!("R_BOY_{shape}_{c}_{pat}"),
        ));
    }
    for (shape, name, colours) in beacons {
        out.push((
            format!("beacon {name} {}", colour_names(colours)),
            format!("R_BCN_{shape}_{colours}_1"),
        ));
    }
    // Topmarks, on a buoy's top: (TOPSHP, colour, label).
    let topmarks = [
        (13, 2, "north"),
        (11, 2, "east"),
        (14, 2, "south"),
        (10, 2, "west"),
        (4, 2, "isolated danger"),
        (3, 3, "safe water"),
        (7, 6, "special"),
        (1, 4, "cone G"),
        (5, 3, "can R"),
    ];
    for (shape, colour, name) in topmarks {
        out.push((
            format!("topmark {name}"),
            format!("R_TOP_{shape}_{colour}_1"),
        ));
    }
    out
}

/// Lays symbols out in a grid of `columns`, `cell_m` metres apart on the
/// ground round longitude and latitude 0, each with its label below.
pub fn sheet(
    lib: &Library,
    symbols: &[(String, String)],
    columns: usize,
    cell_m: f64,
) -> DisplayList {
    let mut items = Vec::new();
    let deg = cell_m / 111_320.0;
    let label = resolve(lib, "CHBLK", 0);
    for (i, (name, symbol)) in symbols.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)]
        let pos = LonLat {
            lon: ((i % columns) as f64 + 0.5) * deg,
            lat: -((i / columns) as f64 + 0.5) * deg,
        };
        if let Some(sym) = lib.symbol(symbol) {
            for (token, transparency, glyph) in &sym.parts {
                items.push(DrawItem {
                    colour: resolve(lib, token, *transparency),
                    scamin: None,
                    shape: Shape::Glyph {
                        pos,
                        rotation_deg: 0.0,
                        glyph: Arc::clone(glyph),
                    },
                });
            }
        }
        items.push(DrawItem {
            colour: label,
            scamin: None,
            shape: Shape::Glyph {
                pos,
                rotation_deg: 0.0,
                glyph: Arc::new(text::layout(
                    name,
                    2.4,
                    text::HAlign::Centre,
                    text::VAlign::Top,
                    [0.0, -6.0],
                )),
            },
        });
    }
    DisplayList { items }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_example_draws() {
        let lib = Library::builtin();
        let ex = generated_examples();
        assert!(ex.iter().all(|(_, s)| lib.symbol(s).is_some()));
        let list = sheet(&lib, &ex, 5, 200.0);
        assert!(list.items.len() > ex.len() * 2);
    }
}
