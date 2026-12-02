//! Headless rendering tests. They need a GPU adapter; a software one
//! (lavapipe on Linux, WARP on Windows) is enough. Without any adapter they
//! print why and pass, so a machine without graphics can still run the
//! other tests.

use recdis_model::geometry::{LonLat, Polygon};
use recdis_portrayal::display::{ColourToken, DisplayList, DrawItem, Palette, Shape};
use recdis_render::view::DEFAULT_PX_PER_MM;
use recdis_render::{Headless, Scene, View};

fn headless() -> Option<Headless> {
    match Headless::new() {
        Ok(h) => Some(h),
        Err(e) => {
            eprintln!("skipping: {e}");
            None
        }
    }
}

fn p(lon: f64, lat: f64) -> LonLat {
    LonLat { lon, lat }
}

fn close(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(&b).all(|(x, y)| x.abs_diff(*y) <= 2)
}

#[test]
fn draws_fills_lines_and_dots_where_the_view_says() {
    let Some(mut h) = headless() else { return };
    // Land on the west half of the view, deep water on the east half, a
    // coastline between them and a buoy in the water.
    let rect = |w: f64, e: f64| Polygon {
        exterior: vec![p(w, 9.99), p(e, 9.99), p(e, 10.01), p(w, 10.01), p(w, 9.99)],
        holes: Vec::new(),
    };
    let list = DisplayList {
        items: vec![
            DrawItem {
                colour: ColourToken::Land,
                scamin: None,
                shape: Shape::Area(rect(-0.01, 0.0)),
            },
            DrawItem {
                colour: ColourToken::DepthDeep,
                scamin: None,
                shape: Shape::Area(rect(0.0, 0.01)),
            },
            DrawItem {
                colour: ColourToken::Coastline,
                scamin: None,
                shape: Shape::Line {
                    points: vec![p(0.0, 9.99), p(0.0, 10.01)],
                    width_mm: 1.0,
                    dash: None,
                },
            },
            DrawItem {
                colour: ColourToken::AidToNavigation,
                scamin: None,
                shape: Shape::Dot {
                    pos: p(0.002, 10.0),
                    diameter_mm: 3.0,
                },
            },
        ],
    };
    let view = View {
        centre: p(0.0, 10.0),
        scale: 10_000.0,
        width_px: 400,
        height_px: 300,
        px_per_mm: DEFAULT_PX_PER_MM,
    };
    let img = h
        .render(&Scene::build(&list, Palette::Day), &view)
        .expect("renders");
    eprintln!("rendered on {}", h.adapter);
    let day = |t| Palette::Day.colour(t).0;
    assert!(close(img.pixel(100, 150), day(ColourToken::Land)));
    assert!(close(img.pixel(300, 50), day(ColourToken::DepthDeep)));
    assert!(close(img.pixel(200, 150), day(ColourToken::Coastline)));
    let (bx, by) = view.to_px(p(0.002, 10.0));
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let buoy = img.pixel(bx.round() as u32, by.round() as u32);
    assert!(close(buoy, day(ColourToken::AidToNavigation)), "{buoy:?}");
    // The coastline is 1 mm wide whatever the scale: about 3.8 px at 96 dpi.
    let dark = (190..210)
        .filter(|&x| close(img.pixel(x, 150), day(ColourToken::Coastline)))
        .count();
    assert!((3..=5).contains(&dark), "{dark} px");
}

#[test]
fn night_palette_is_dark() {
    let Some(mut h) = headless() else { return };
    let view = View {
        centre: p(0.0, 0.0),
        scale: 10_000.0,
        width_px: 64,
        height_px: 64,
        px_per_mm: DEFAULT_PX_PER_MM,
    };
    let img = h
        .render(
            &Scene::build(&DisplayList::default(), Palette::Night),
            &view,
        )
        .expect("renders");
    assert!(img.pixel(10, 10)[..3].iter().all(|&c| c < 40));
}

#[test]
fn scamin_hides_items_at_smaller_scales() {
    let Some(mut h) = headless() else { return };
    let list = DisplayList {
        items: vec![DrawItem {
            colour: ColourToken::AidToNavigation,
            scamin: Some(20_000),
            shape: Shape::Dot {
                pos: p(0.0, 0.0),
                diameter_mm: 5.0,
            },
        }],
    };
    let scene = Scene::build(&list, Palette::Day);
    let mut view = View {
        centre: p(0.0, 0.0),
        scale: 10_000.0,
        width_px: 64,
        height_px: 64,
        px_per_mm: DEFAULT_PX_PER_MM,
    };
    let aid = Palette::Day.colour(ColourToken::AidToNavigation).0;
    let img = h.render(&scene, &view).expect("renders");
    assert!(close(img.pixel(32, 32), aid));
    view.scale = 40_000.0;
    let img = h.render(&scene, &view).expect("renders");
    assert!(!close(img.pixel(32, 32), aid));
}

#[test]
fn glyphs_keep_their_size_and_turn() {
    use recdis_portrayal::display::Glyph;
    use std::sync::Arc;
    let Some(mut h) = headless() else { return };
    // A bar 4 mm long and 1 mm wide, pointing up from the pivot.
    let bar = Arc::new(Glyph {
        fills: vec![vec![vec![[-0.5, 0.0], [0.5, 0.0], [0.5, 4.0], [-0.5, 4.0]]]],
        strokes: Vec::new(),
    });
    let item = |rotation_deg| DrawItem {
        colour: ColourToken::AidToNavigation,
        scamin: None,
        shape: Shape::Glyph {
            pos: p(0.0, 0.0),
            rotation_deg,
            glyph: Arc::clone(&bar),
        },
    };
    let aid = Palette::Day.colour(ColourToken::AidToNavigation).0;
    let mm = DEFAULT_PX_PER_MM;
    for scale in [5_000.0, 50_000.0] {
        let view = View {
            centre: p(0.0, 0.0),
            scale,
            width_px: 100,
            height_px: 100,
            px_per_mm: mm,
        };
        let up = h
            .render(
                &Scene::build(
                    &DisplayList {
                        items: vec![item(0.0)],
                    },
                    Palette::Day,
                ),
                &view,
            )
            .expect("renders");
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let at = |mm_up: f64| (50.0 - mm_up * mm).round() as u32;
        // Same length in millimetres at both scales; screen y grows down.
        assert!(close(up.pixel(50, at(3.5)), aid), "scale {scale}");
        assert!(!close(up.pixel(50, at(4.6)), aid), "scale {scale}");
        // Turned 90 degrees clockwise it points right (east).
        let right = h
            .render(
                &Scene::build(
                    &DisplayList {
                        items: vec![item(90.0)],
                    },
                    Palette::Day,
                ),
                &view,
            )
            .expect("renders");
        assert!(close(right.pixel(50 + (3.5 * mm).round() as u32, 50), aid));
        assert!(!close(right.pixel(50, at(3.5)), aid));
    }
}

#[test]
fn dashes_keep_their_screen_size() {
    use recdis_portrayal::display::Dash;
    let Some(mut h) = headless() else { return };
    let mm = DEFAULT_PX_PER_MM;
    let aid = Palette::Day.colour(ColourToken::AidToNavigation).0;
    for scale in [5_000.0, 50_000.0] {
        // A dashed line right across the view, through its centre.
        let list = DisplayList {
            items: vec![DrawItem {
                colour: ColourToken::AidToNavigation,
                scamin: None,
                shape: Shape::Line {
                    points: vec![p(-1.0, 0.0), p(1.0, 0.0)],
                    width_mm: 1.0,
                    dash: Some(Dash {
                        on_mm: 4.0,
                        off_mm: 4.0,
                    }),
                },
            }],
        };
        let view = View {
            centre: p(0.0, 0.0),
            scale,
            width_px: 400,
            height_px: 20,
            px_per_mm: mm,
        };
        let img = h
            .render(&Scene::build(&list, Palette::Day), &view)
            .expect("renders");
        let on: Vec<bool> = (0..400).map(|x| close(img.pixel(x, 10), aid)).collect();
        // About half drawn, in runs of about 4 mm (15 px at 96 dpi).
        let drawn = on.iter().filter(|&&b| b).count();
        assert!(
            (150..=250).contains(&drawn),
            "scale {scale}: {drawn} px drawn"
        );
        let mut runs = Vec::new();
        let mut n = 0;
        for &b in &on {
            if b {
                n += 1;
            } else if n > 0 {
                runs.push(n);
                n = 0;
            }
        }
        let full: Vec<_> = runs.iter().skip(1).copied().collect();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let want = (4.0 * mm).round() as i32;
        assert!(
            full.iter().all(|&r| (r - want).abs() <= 2),
            "scale {scale}: runs {runs:?}, want {want}"
        );
    }
}
