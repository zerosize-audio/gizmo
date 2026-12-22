//! egui's triangles filled in software, for systems without EGL. The 3D
//! background needs OpenGL and is left out. From the examples of `zerosize-ui`.

use std::collections::HashMap;

use nih_plug_egui::egui::{
    self, ClippedPrimitive, Color32, Pos2, Rect, TextureId, TexturesDelta, epaint,
};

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

pub struct Painter {
    w: usize,
    h: usize,
    textures: HashMap<TextureId, Texture>,
}

impl Painter {
    pub fn new(w: usize, h: usize) -> Result<Self, String> {
        let textures = HashMap::new();
        Ok(Self { w, h, textures })
    }

    pub fn textures(&mut self, delta: &TexturesDelta) {
        for (id, delta) in &delta.set {
            let [w, h] = delta.image.size();
            let px: Vec<Color32> = match &delta.image {
                egui::ImageData::Color(i) => i.pixels.clone(),
                egui::ImageData::Font(i) => i.srgba_pixels(None).collect(),
            };
            if let Some([ox, oy]) = delta.pos {
                let t = self.textures.get_mut(id).expect("known texture");
                for y in 0..h {
                    t.px[(oy + y) * t.w + ox..][..w].copy_from_slice(&px[y * w..][..w]);
                }
            } else {
                self.textures.insert(*id, Texture { w, h, px });
            }
        }
    }

    /// One frame as RGB, top row first.
    pub fn paint(&mut self, shapes: &[ClippedPrimitive], ppp: f32) -> Vec<u8> {
        let mut canvas = Canvas {
            w: self.w,
            h: self.h,
            px: vec![[0.0, 0.0, 0.0, 1.0]; self.w * self.h],
        };
        for p in shapes {
            let epaint::Primitive::Mesh(mesh) = &p.primitive else {
                continue;
            };
            let mut mesh = mesh.clone();
            let clip = Rect::from_min_max(p.clip_rect.min * ppp, p.clip_rect.max * ppp);
            for v in &mut mesh.vertices {
                v.pos = Pos2::new(v.pos.x * ppp, v.pos.y * ppp);
            }
            for t in mesh.indices.as_chunks::<3>().0 {
                canvas.triangle(
                    t.map(|i| &mesh.vertices[i as usize]),
                    &self.textures[&mesh.texture_id],
                    clip,
                );
            }
        }
        let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
        let px = canvas.px.iter();
        px.flat_map(|p| [p[0], p[1], p[2]].map(byte)).collect()
    }
}
