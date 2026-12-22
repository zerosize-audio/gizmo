//! Draws the 3D background with a real OpenGL 3.2 core context. Skipped where
//! the system has no EGL without a window.
#![cfg(target_os = "linux")]

#[path = "../examples/common/offscreen.rs"]
mod offscreen;

use std::sync::Arc;

use gizmo_plugin::editor::{Headless, Page, SKIN};
use gizmo_plugin::engine::Shared;
use gizmo_plugin::files::Store;
use gizmo_plugin::params::{GizmoParams, WINDOW};
use offscreen::Painter;

const W: usize = WINDOW.0 as usize;
const H: usize = WINDOW.1 as usize;

fn draw(ui: &mut Headless, painter: &mut Painter, page: Page) -> Vec<[u8; 3]> {
    ui.show(page);
    let mut px = vec![];
    // Twice, so that the second frame starts from the state the first left.
    for _ in 0..2 {
        let out = ui.frame(1.0, vec![]);
        painter.textures(&out.textures_delta);
        let ppp = out.pixels_per_point;
        let shapes = ui.ctx().tessellate(out.shapes, ppp);
        px = painter.paint(&shapes, ppp);
    }
    px.as_chunks::<3>().0.to_vec()
}

fn different(a: &[[u8; 3]], b: &[[u8; 3]]) -> usize {
    a.iter().zip(b).filter(|(a, b)| a != b).count()
}

#[test]
fn the_backdrop_is_drawn_released_and_drawn_in_the_next_window() {
    let mut painter = match Painter::new(W, H) {
        Ok(painter) => painter,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    let folder = std::env::temp_dir().join(format!("gizmo-backdrop-{}", std::process::id()));
    let shared = Shared::new(Store::at(folder.clone()));
    let params = Arc::new(GizmoParams::new(Arc::clone(&shared)));
    let mut ui = Headless::new(params, shared);
    ui.show_backdrop(false);
    let plain = draw(&mut ui, &mut painter, Page::Home);
    assert!(!ui.backdrop_loaded());

    ui.show_backdrop(true);
    let home = draw(&mut ui, &mut painter, Page::Home);
    assert!(ui.backdrop_loaded());
    let lines = different(&home, &plain);
    assert!(
        (W * H / 100..W * H / 4).contains(&lines),
        "{lines} pixels drawn"
    );
    // Its ground is the skin's, to the last bit.
    let [r, g, b, _] = SKIN.ground.to_array();
    let ground = |px: &[[u8; 3]]| px.iter().filter(|p| **p == [r, g, b]).count();
    assert!(ground(&home) > W * H / 2, "{}", ground(&home));
    // It stays behind the text: no line is as bright as the ink.
    let changed = home.iter().zip(&plain).filter(|(a, b)| a != b);
    let light = |p: &[u8; 3]| p.iter().map(|&x| u32::from(x)).sum::<u32>();
    let bright = changed
        .filter(|(_, old)| **old == [r, g, b])
        .map(|(a, _)| light(a))
        .max();
    assert!(bright.is_some_and(|b| b < 2 * 765 / 3), "{bright:?}");

    let other = draw(&mut ui, &mut painter, Page::Arp);
    assert!(different(&other, &home) > W * H / 100);

    ui.show_backdrop(false);
    let off = draw(&mut ui, &mut painter, Page::Home);
    assert!(!ui.backdrop_loaded());
    assert_eq!(different(&off, &plain), 0);

    // The host closes the window with the backdrop on, and opens another.
    ui.show_backdrop(true);
    let _ = draw(&mut ui, &mut painter, Page::Home);
    drop(painter);
    ui.reopen();
    assert!(!ui.backdrop_loaded());
    let mut painter = Painter::new(W, H).expect("a second context");
    let again = draw(&mut ui, &mut painter, Page::Home);
    assert!(ui.backdrop_loaded() && different(&again, &plain) > W * H / 100);
    let _ = std::fs::remove_dir_all(folder);
}
