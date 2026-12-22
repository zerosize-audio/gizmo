//! Pictures of every page, drawn without a window or a graphics card.
//!
//! ```text
//! SYNTH_FW_PATH=os.zip cargo run --release -p gizmo-plugin --example screenshots -- docs/screenshots
//! ```
//!
//! Without the operating system only the first start is drawn. On Linux
//! egui's OpenGL painter draws them on an EGL surface (package `libegl1`),
//! 3D background included; elsewhere they are drawn in software, without it.

#[cfg(target_os = "linux")]
#[path = "common/offscreen.rs"]
mod painter;
#[cfg(not(target_os = "linux"))]
#[path = "common/software.rs"]
mod painter;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use gizmo_plugin::editor::{Headless, Page};
use gizmo_plugin::engine::{Control, Engine, Shared, Status};
use gizmo_plugin::files::Store;
use gizmo_plugin::params::{DESIGN, GizmoParams, WINDOW};
use painter::Painter;

/// Pixels per point of the display the pictures stand for.
const PPP: f32 = 2.0;

/// An RGB image.
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
}

impl Image {
    pub fn save(&self, path: &std::path::Path) {
        let file = std::fs::File::create(path).expect("create png");
        let mut enc =
            png::Encoder::new(std::io::BufWriter::new(file), self.w as u32, self.h as u32);
        enc.set_color(png::ColorType::Rgb);
        enc.write_header()
            .and_then(|mut wr| wr.write_image_data(&self.rgb))
            .expect("write png");
    }
}

/// Draws the editor after three seconds, when the backdrop has settled.
fn picture(ui: &mut Headless, painter: &mut Painter) -> Image {
    let mut last = None;
    for _ in 0..90 {
        let out = ui.frame(PPP, vec![]);
        painter.textures(&out.textures_delta);
        last = Some(out);
    }
    let out = last.expect("ninety frames");
    let ppp = out.pixels_per_point;
    let [w, h] = [DESIGN.0, DESIGN.1].map(|n| (n as f32 * ppp).round() as usize);
    let shapes = ui.ctx().tessellate(out.shapes, ppp);
    let rgb = painter.paint(&shapes, ppp);
    Image { w, h, rgb }
}

fn main() {
    let out = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "screenshots".into()),
    );
    std::fs::create_dir_all(&out).expect("output folder");
    let folder = std::env::temp_dir().join(format!("gizmo-pictures-{}", std::process::id()));
    let shared = Shared::new(Store::at(folder.clone()));
    let params = Arc::new(GizmoParams::new(Arc::clone(&shared)));
    let wait = |status: Status| {
        let start = Instant::now();
        while shared.status() != status {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "never {status:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let [w, h] = [WINDOW.0, WINDOW.1].map(|n| (n as f32 * PPP) as usize);
    let mut painter = Painter::new(w, h).expect("a surface to draw on");
    let mut ui = Headless::new(Arc::clone(&params), Arc::clone(&shared));
    let mut engine = Engine::start(&shared, shared.store.settings());
    wait(Status::NoOs);
    picture(&mut ui, &mut painter).save(&out.join("onboarding.png"));

    if let Some(os) = std::env::var_os("SYNTH_FW_PATH") {
        shared
            .store
            .import_os(&PathBuf::from(os))
            .expect("operating system");
        shared.send(Control::Boot(shared.store.settings()));
        wait(Status::Running);
        shared.offline.store(true, Relaxed);
        shared.send(Control::Preset(9));
        let mut play = |seconds: f32| {
            for _ in 0..(seconds * 44_100.0) as usize {
                shared.analyzer.push(engine.pull());
            }
        };
        play(0.6);
        for note in [48, 60, 64, 67] {
            shared.send(Control::Midi([0x90, note, 110]));
        }
        play(1.0);
        for (page, name) in Page::ALL.into_iter().zip(Page::LABELS) {
            play(0.05);
            ui.show(page);
            let file = format!("{}.png", name.to_lowercase());
            picture(&mut ui, &mut painter).save(&out.join(file));
        }
    }
    drop(ui);
    drop(engine);
    let _ = std::fs::remove_dir_all(folder);
}
