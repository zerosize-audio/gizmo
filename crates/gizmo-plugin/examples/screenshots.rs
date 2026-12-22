//! Pictures of every page, drawn without a window or a graphics card.
//!
//! ```text
//! SYNTH_FW_PATH=os.zip cargo run --release -p gizmo-plugin --example screenshots -- docs/screenshots
//! ```
//!
//! Without the operating system only the first start is drawn. The rasterizer
//! comes from the examples of `zerosize-ui`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use gizmo_plugin::editor::{Headless, Page, SKIN};
use gizmo_plugin::engine::{Control, Engine, Shared, Status};
use gizmo_plugin::files::Store;
use gizmo_plugin::params::GizmoParams;
use nih_plug_egui::egui::{self, Color32, Pos2, Rect, TextureId, epaint};

struct Canvas {
    w: usize,
    h: usize,
    px: Vec<[f32; 4]>,
}

impl Canvas {
    fn blend(&mut self, x: usize, y: usize, src: [f32; 4]) {
        let d = &mut self.px[y * self.w + x];
        for k in 0..4 {
            d[k] = src[k] + d[k] * (1.0 - src[3]);
        }
    }

    fn triangle(&mut self, v: [&epaint::Vertex; 3], tex: &Texture, clip: Rect) {
        let [a, b, c] = v.map(|v| v.pos);
        let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if area.abs() < 1e-6 {
            return;
        }
        let x0 = a.x.min(b.x).min(c.x).max(clip.left()).max(0.0).floor() as usize;
        let x1 =
            (a.x.max(b.x)
                .max(c.x)
                .min(clip.right())
                .min(self.w as f32)
                .ceil() as usize)
                .min(self.w);
        let y0 = a.y.min(b.y).min(c.y).max(clip.top()).max(0.0).floor() as usize;
        let y1 =
            (a.y.max(b.y)
                .max(c.y)
                .min(clip.bottom())
                .min(self.h as f32)
                .ceil() as usize)
                .min(self.h);
        for y in y0..y1 {
            for x in x0..x1 {
                let p = Pos2::new(x as f32 + 0.5, y as f32 + 0.5);
                let w0 = ((b.x - p.x) * (c.y - p.y) - (b.y - p.y) * (c.x - p.x)) / area;
                let w1 = ((c.x - p.x) * (a.y - p.y) - (c.y - p.y) * (a.x - p.x)) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let lerp =
                    |f: &dyn Fn(&epaint::Vertex) -> f32| w0 * f(v[0]) + w1 * f(v[1]) + w2 * f(v[2]);
                let t = tex.sample(lerp(&|v| v.uv.x), lerp(&|v| v.uv.y));
                let col: [f32; 4] = std::array::from_fn(|k| {
                    lerp(&|v| f32::from(v.color.to_array()[k]) / 255.0) * t[k]
                });
                self.blend(x, y, col);
            }
        }
    }
}

struct Texture {
    w: usize,
    h: usize,
    px: Vec<Color32>,
}

impl Texture {
    fn sample(&self, u: f32, v: f32) -> [f32; 4] {
        let x = ((u * self.w as f32) as usize).min(self.w - 1);
        let y = ((v * self.h as f32) as usize).min(self.h - 1);
        self.px[y * self.w + x]
            .to_array()
            .map(|c| f32::from(c) / 255.0)
    }
}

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

/// Draws the editor's latest state after a few frames.
fn picture(ui: &mut Headless, textures: &mut HashMap<TextureId, Texture>, ppp: f32) -> Image {
    let mut last = None;
    for _ in 0..4 {
        let out = ui.frame(ppp, vec![]);
        for (id, delta) in &out.textures_delta.set {
            let [w, h] = delta.image.size();
            let px: Vec<Color32> = match &delta.image {
                egui::ImageData::Color(i) => i.pixels.clone(),
                egui::ImageData::Font(i) => i.srgba_pixels(None).collect(),
            };
            if let Some([ox, oy]) = delta.pos {
                let t = textures.get_mut(id).expect("known texture");
                for y in 0..h {
                    t.px[(oy + y) * t.w + ox..][..w].copy_from_slice(&px[y * w..][..w]);
                }
            } else {
                textures.insert(*id, Texture { w, h, px });
            }
        }
        last = Some(out);
    }
    let out = last.expect("four frames");
    let ppp = out.pixels_per_point;
    let (w, h) = ((1280.0 * ppp) as usize, (960.0 * ppp) as usize);
    let ground = SKIN.ground.to_array().map(|c| f32::from(c) / 255.0);
    let mut canvas = Canvas {
        w,
        h,
        px: vec![ground; w * h],
    };
    for p in ui.ctx().tessellate(out.shapes, ppp) {
        let epaint::Primitive::Mesh(mut mesh) = p.primitive else {
            continue;
        };
        let clip = Rect::from_min_max(p.clip_rect.min * ppp, p.clip_rect.max * ppp);
        for v in &mut mesh.vertices {
            v.pos = Pos2::new(v.pos.x * ppp, v.pos.y * ppp);
        }
        for t in mesh.indices.as_chunks::<3>().0 {
            canvas.triangle(
                t.map(|i| &mesh.vertices[i as usize]).each_ref().map(|v| *v),
                &textures[&mesh.texture_id],
                clip,
            );
        }
    }
    let rgb = canvas
        .px
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]].map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8))
        .collect();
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
    let ppp = 2.0;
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
    let mut textures = HashMap::new();
    let mut ui = Headless::new(Arc::clone(&params), Arc::clone(&shared));
    let mut engine = Engine::start(&shared, shared.store.settings());
    wait(Status::NoOs);
    picture(&mut ui, &mut textures, ppp).save(&out.join("onboarding.png"));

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
            picture(&mut ui, &mut textures, ppp).save(&out.join(file));
        }
    }
    drop(ui);
    drop(engine);
    let _ = std::fs::remove_dir_all(folder);
}
