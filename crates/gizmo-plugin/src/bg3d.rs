//! The instrument itself behind the pages, as a hidden-line drawing.
//!
//! The edges of the model are projected and tested against a small depth
//! buffer on the CPU, and leave as ordinary egui lines. That needs no OpenGL
//! state of its own, so nothing has to survive a closed editor, and headless
//! screenshots show the same picture. The result is kept until the camera
//! moves again.

use std::collections::HashMap;
use std::time::Duration;

use nih_plug_egui::egui::{self, Pos2, Rect, Shape, Stroke, pos2};
use zerosize_ui::Skin;

const MODEL: &[u8] = include_bytes!("../assets/gizmo_cad.glb");

type V = [f32; 3];

/// Where the camera stands: angles in degrees, distance and target in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BgView {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: V,
}

impl BgView {
    const fn new(yaw: f32, pitch: f32, distance: f32, target: V) -> Self {
        Self {
            yaw,
            pitch,
            distance,
            target,
        }
    }

    pub const HOME: Self = Self::new(-24.0, 34.0, 1.75, [0.0, 0.03, 0.0]);
    pub const WAVE: Self = Self::new(-32.0, 40.0, 0.80, [-0.24, 0.10, -0.06]);
    pub const FILTER: Self = Self::new(28.0, 42.0, 0.80, [0.24, 0.10, -0.06]);
    pub const ENVELOPE: Self = Self::new(18.0, 26.0, 0.75, [0.36, 0.10, -0.04]);
    pub const MODULATION: Self = Self::new(-40.0, 32.0, 0.62, [-0.42, 0.07, 0.06]);
    pub const MIX: Self = Self::new(8.0, 30.0, 0.80, [0.0, 0.06, 0.08]);
    pub const EFFECTS: Self = Self::new(0.0, 48.0, 0.72, [0.0, 0.11, -0.08]);
    pub const ARP: Self = Self::new(20.0, 22.0, 0.90, [0.10, 0.06, 0.10]);
    pub const ANALYZER: Self = Self::new(205.0, 26.0, 1.45, [0.0, 0.05, 0.0]);
    pub const ROM: Self = Self::new(0.0, 76.0, 1.70, [0.0, 0.05, 0.0]);
    pub const SETUP: Self = Self::new(158.0, 20.0, 1.10, [-0.10, 0.06, -0.10]);

    fn towards(self, to: Self, k: f32) -> Self {
        let mix = |a: f32, b: f32| {
            if (b - a).abs() < 1e-3 {
                b
            } else {
                a + (b - a) * k
            }
        };
        Self {
            yaw: mix(self.yaw, to.yaw),
            pitch: mix(self.pitch, to.pitch),
            distance: mix(self.distance, to.distance),
            target: [0, 1, 2].map(|i| mix(self.target[i], to.target[i])),
        }
    }
}

/// An edge and the normals of the two faces that meet there.
struct Edge {
    ends: [u32; 2],
    normals: [V; 2],
}

struct Model {
    points: Vec<V>,
    faces: Vec<[u32; 3]>,
    edges: Vec<Edge>,
}

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn unit(a: V) -> V {
    a.map(|x| x / dot(a, a).sqrt().max(1e-12))
}

impl Model {
    /// Reads positions and triangles of a binary glTF file as this crate's
    /// generator writes it: one buffer, float positions, 32-bit indices.
    fn read(glb: &[u8]) -> Option<Self> {
        let word = |at: usize| Some(u32::from_le_bytes(*glb.get(at..)?.first_chunk()?) as usize);
        let len = word(12)?;
        let json: serde_json::Value = serde_json::from_slice(glb.get(20..20 + len)?).ok()?;
        let bin = glb.get(28 + len..)?;
        let number = |v: &serde_json::Value| v.as_u64().map(|n| n as usize);
        let bytes = |accessor: usize| {
            let view = number(&json["accessors"][accessor]["bufferView"])?;
            let view = &json["bufferViews"][view];
            let at = number(&view["byteOffset"])?;
            Some(
                bin.get(at..at + number(&view["byteLength"])?)?
                    .as_chunks::<4>()
                    .0,
            )
        };
        let (mut points, mut faces, mut edges) = (vec![], vec![], vec![]);
        for mesh in json["meshes"].as_array()? {
            let p = &mesh["primitives"][0];
            let first = points.len() as u32;
            let coords: Vec<f32> = bytes(number(&p["attributes"]["POSITION"])?)?
                .iter()
                .map(|b| f32::from_le_bytes(*b))
                .collect();
            points.extend_from_slice(coords.as_chunks::<3>().0);
            let own: Vec<u32> = bytes(number(&p["indices"])?)?
                .iter()
                .map(|b| u32::from_le_bytes(*b) + first)
                .collect();
            faces.extend_from_slice(own.as_chunks::<3>().0);
        }
        let normal = |f: [u32; 3]| {
            let [a, b, c] = f.map(|i| points[i as usize]);
            unit(cross(sub(b, a), sub(c, a)))
        };
        let mut open: HashMap<(u32, u32), V> = HashMap::new();
        for &f in &faces {
            let n = normal(f);
            for i in 0..3 {
                let (a, b) = (f[i], f[(i + 1) % 3]);
                if let Some(other) = open.remove(&(b, a)) {
                    // Diagonals of flat faces are not edges.
                    if dot(n, other) < 0.999 {
                        edges.push(Edge {
                            ends: [a, b],
                            normals: [n, other],
                        });
                    }
                } else {
                    open.insert((a, b), n);
                }
            }
        }
        open.is_empty().then_some(Self {
            points,
            faces,
            edges,
        })
    }
}

/// Depth buffer over the page; coarse, as it only has to order parts.
const COLUMNS: usize = 480;
const ROWS: usize = 360;

struct Drawing {
    view: BgView,
    size: egui::Vec2,
    lines: Vec<[Pos2; 2]>,
}

pub struct Bg3d {
    model: Option<Model>,
    pub visible: bool,
    now: BgView,
    goal: BgView,
    /// Follows the pointer and the sound a little.
    lean: [f32; 2],
    pointer: [f32; 2],
    level: f32,
    drawing: Option<Drawing>,
    depth: Vec<f32>,
}

impl Bg3d {
    #[must_use]
    pub fn new(visible: bool) -> Self {
        Self {
            model: Model::read(MODEL),
            visible,
            now: BgView::HOME,
            goal: BgView::HOME,
            lean: [0.0; 2],
            pointer: [0.0; 2],
            level: 0.0,
            drawing: None,
            depth: vec![],
        }
    }

    pub const fn look(&mut self, view: BgView) {
        self.goal = view;
    }

    /// Arrives at once, for still pictures.
    pub const fn jump(&mut self, view: BgView) {
        (self.now, self.goal) = (view, view);
    }

    /// Loudness of the output, 0 to 1. The camera comes a little closer.
    pub fn hear(&mut self, level: f32) {
        self.level = (level.clamp(0.0, 1.0) * 20.0).round() / 20.0;
    }

    fn view(&self) -> BgView {
        BgView {
            yaw: self.now.yaw + self.lean[0],
            pitch: self.now.pitch + self.lean[1],
            ..self.now
        }
    }

    fn goal_now(&self) -> BgView {
        BgView {
            distance: self.goal.distance * (1.0 - 0.02 * self.level),
            ..self.goal
        }
    }

    fn draw(&mut self, view: BgView, size: egui::Vec2) -> Vec<[Pos2; 2]> {
        let Some(model) = &self.model else {
            return vec![];
        };
        let (sy, cy) = view.yaw.to_radians().sin_cos();
        let (sp, cp) = view.pitch.to_radians().sin_cos();
        let back = [sy * cp, sp, cy * cp];
        let right = [cy, 0.0, -sy];
        let up = cross(back, right);
        let eye = [0, 1, 2].map(|i| view.target[i] + back[i] * view.distance);
        // Buffer coordinates and distance along the line of sight.
        let focal = 1.35 * ROWS as f32;
        let seen: Vec<V> = model
            .points
            .iter()
            .map(|&p| {
                let d = sub(p, eye);
                let z = -dot(d, back);
                let k = focal / z.max(0.05);
                [
                    COLUMNS as f32 / 2.0 + dot(d, right) * k,
                    ROWS as f32 / 2.0 - dot(d, up) * k,
                    z,
                ]
            })
            .collect();

        self.depth.clear();
        // Inverse distance, which is linear on the screen.
        self.depth.resize(COLUMNS * ROWS, 0.0);
        for f in &model.faces {
            let [a, b, c] = f.map(|i| seen[i as usize]);
            let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            // Y points down, so faces turned to us have negative area.
            if area >= -1e-6 || a[2].min(b[2]).min(c[2]) < 0.05 {
                continue;
            }
            let range = |k: usize, end: usize| {
                let low = a[k].min(b[k]).min(c[k]).max(0.0) as usize;
                low..(a[k].max(b[k]).max(c[k]).max(0.0).ceil() as usize).min(end)
            };
            for y in range(1, ROWS) {
                for x in range(0, COLUMNS) {
                    let p = [x as f32 + 0.5, y as f32 + 0.5];
                    let side = |a: V, b: V| {
                        ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])) / area
                    };
                    let w = [side(b, c), side(c, a), side(a, b)];
                    if w.iter().all(|&w| w >= 0.0) {
                        let near = w[0] / a[2] + w[1] / b[2] + w[2] / c[2];
                        let at = &mut self.depth[y * COLUMNS + x];
                        *at = at.max(near);
                    }
                }
            }
        }

        let scale = (size.x / COLUMNS as f32).max(size.y / ROWS as f32);
        let place = |p: [f32; 2]| {
            pos2(
                size.x / 2.0 + (p[0] - COLUMNS as f32 / 2.0) * scale,
                size.y / 2.0 + (p[1] - ROWS as f32 / 2.0) * scale,
            )
        };
        let mut lines = vec![];
        for e in &model.edges {
            let towards = |n: V| dot(n, sub(eye, model.points[e.ends[0] as usize])) > 0.0;
            let facing = e.normals.map(towards);
            // Sharp edges with a visible side, and outlines of round parts.
            let sharp = dot(e.normals[0], e.normals[1]) < 0.85;
            if !(facing[0] != facing[1] || sharp && facing[0]) {
                continue;
            }
            let [a, b] = e.ends.map(|i| seen[i as usize]);
            if a[2].min(b[2]) < 0.05 {
                continue;
            }
            let length = (b[0] - a[0]).hypot(b[1] - a[1]);
            let steps = (length / 3.0).ceil().clamp(1.0, 200.0) as usize;
            let at = |t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            let visible = |i: usize| {
                let t = (i as f32 + 0.5) / steps as f32;
                let [x, y] = at(t);
                let near = (1.0 - t) / a[2] + t / b[2];
                let inside = x >= 0.0 && y >= 0.0 && x < COLUMNS as f32 && y < ROWS as f32;
                // A line lies on its own surface; look at the farthest of the
                // cells around it.
                inside
                    && [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)]
                        .into_iter()
                        .any(|(dx, dy): (f32, f32)| {
                            let (x, y) = ((x + dx).max(0.0) as usize, (y + dy).max(0.0) as usize);
                            let cell = self.depth.get(y * COLUMNS + x.min(COLUMNS - 1));
                            cell.is_none_or(|&d| near * 1.004 >= d)
                        })
            };
            let mut from = None;
            for i in 0..=steps {
                let on = i < steps && visible(i);
                match (from, on) {
                    (None, true) => from = Some(i),
                    (Some(start), false) => {
                        let end = |i: usize| place(at(i as f32 / steps as f32));
                        lines.push([end(start), end(i)]);
                        from = None;
                    }
                    _ => {}
                }
            }
        }
        lines
    }
}

impl zerosize_ui::Backdrop for Bg3d {
    fn step(&mut self, dt: f32) {
        let k = 1.0 - (-dt * 6.0).exp();
        self.now = self.now.towards(self.goal_now(), k);
        for (lean, to) in self
            .lean
            .iter_mut()
            .zip([self.pointer[0] * 2.0, self.pointer[1]])
        {
            *lean += (to - *lean) * k;
            if (to - *lean).abs() < 0.02 {
                *lean = to;
            }
        }
    }

    fn set_pointer(&mut self, x: f32, y: f32) {
        // In steps, so that small movements do not redraw everything.
        self.pointer = [x, y].map(|v| (v.clamp(-1.0, 1.0) * 8.0).round() / 8.0);
    }

    fn repaint_after(&self) -> Option<Duration> {
        let still =
            self.now == self.goal_now() && self.lean == [self.pointer[0] * 2.0, self.pointer[1]];
        (self.visible && !still).then(|| Duration::from_millis(33))
    }

    fn shape(&mut self, rect: Rect, skin: &Skin) -> Option<Shape> {
        if !self.visible {
            return None;
        }
        let view = self.view();
        let kept = self
            .drawing
            .take()
            .filter(|d| d.view == view && d.size == rect.size());
        let drawing = kept.unwrap_or_else(|| Drawing {
            view,
            size: rect.size(),
            lines: self.draw(view, rect.size()),
        });
        let stroke = Stroke::new(1.0_f32, skin.mix(0.17));
        let offset = rect.min.to_vec2();
        let lines = drawing
            .lines
            .iter()
            .map(|l| Shape::line_segment(l.map(|p| p + offset), stroke))
            .collect();
        self.drawing = Some(drawing);
        Some(Shape::Vec(lines))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nih_plug_egui::egui::vec2;

    #[test]
    fn the_model_is_closed_and_has_the_published_size() {
        let m = Model::read(MODEL).expect("closed model");
        let size = [0, 1, 2].map(|k| {
            let v = m.points.iter().map(|p| p[k]);
            v.clone().fold(f32::MIN, f32::max) - v.fold(f32::MAX, f32::min)
        });
        for (s, want) in size.into_iter().zip([1.029, 0.127, 0.343]) {
            assert!((s - want).abs() < 0.006, "{size:?}");
        }
    }

    #[test]
    fn hidden_edges_are_left_out() {
        let mut bg = Bg3d::new(true);
        let size = vec2(1280.0, 960.0);
        let length = |l: &[[Pos2; 2]]| l.iter().map(|[a, b]| a.distance(*b)).sum::<f32>();
        let top = length(&bg.draw(BgView::ROM, size));
        // From below only the case and its feet can be seen.
        let below = BgView {
            pitch: -80.0,
            ..BgView::ROM
        };
        let below = length(&bg.draw(below, size));
        assert!(top > 5000.0 && below < top / 3.0, "{top} {below}");
    }
}
