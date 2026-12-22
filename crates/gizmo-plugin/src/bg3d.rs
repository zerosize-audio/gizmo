//! The instrument itself behind the pages, drawn with OpenGL.
//!
//! A hidden-line drawing after Bluebox's: the solids fill the depth buffer in
//! the colour of the ground, then their sharp edges and, chosen in the vertex
//! shader, the outlines of their round parts are drawn over them. A drafting
//! floor, the measures of the case and brackets around the part a page is
//! about complete it. All colours come from the skin.
//!
//! The scene is drawn into a multisampled buffer of its own, because egui's
//! has neither samples nor, in every host, a depth buffer. Hosts destroy the
//! OpenGL context with the window, so [`Bg3d::reset_gl_context`] has to be
//! called whenever an editor opens.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use nih_plug::nih_error;
use nih_plug_egui::egui::{self, Color32, PaintCallback, PaintCallbackInfo, Rect, Shape};
use nih_plug_egui::egui_glow::{CallbackFn, glow, glow::HasContext as _};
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
    /// Centre and size of the brackets, and how much of them shows.
    brackets: (V, V, f32),
}

impl BgView {
    const fn new(yaw: f32, pitch: f32, distance: f32, target: V) -> Self {
        Self {
            yaw,
            pitch,
            distance,
            target,
            brackets: ([0.0, 0.08, 0.0], [0.9, 0.12, 0.3], 0.0),
        }
    }

    const fn around(mut self, center: V, size: V) -> Self {
        self.brackets = (center, size, 1.0);
        self
    }

    pub const HOME: Self = Self::new(-24.0, 34.0, 1.75, [0.0, 0.03, 0.0]);
    // The brackets repeat positions of `cad/gizmo.sculta`, in metres and with
    // Y up. A test checks that each holds controls.
    /// Pitch and wave.
    pub const WAVE: Self = Self::new(-32.0, 40.0, 0.62, [-0.02, 0.10, -0.06])
        .around([-0.0067, 0.1137, -0.1070], [0.0523, 0.0297, 0.0607]);
    /// Cutoff, resonance and their modulation.
    pub const FILTER: Self = Self::new(28.0, 42.0, 0.62, [0.08, 0.10, -0.05])
        .around([0.0851, 0.1121, -0.0908], [0.0996, 0.0275, 0.0275]);
    /// Attack to release and the buttons beside them.
    pub const ENVELOPE: Self = Self::new(16.0, 28.0, 0.62, [0.11, 0.10, -0.08])
        .around([0.1143, 0.1153, -0.1272], [0.1210, 0.0275, 0.0277]);
    /// Speed and shape of the LFO.
    pub const MODULATION: Self = Self::new(-36.0, 32.0, 0.62, [0.18, 0.10, -0.06])
        .around([0.1890, 0.1122, -0.0905], [0.0629, 0.0276, 0.0259]);
    /// The five FIZMO knobs.
    pub const MIX: Self = Self::new(8.0, 30.0, 0.72, [0.09, 0.09, -0.02])
        .around([0.0900, 0.1097, -0.0615], [0.2392, 0.0254, 0.0213]);
    /// Selection, variation and mix of the effects.
    pub const EFFECTS: Self = Self::new(-10.0, 48.0, 0.60, [-0.09, 0.10, -0.06])
        .around([-0.0923, 0.1115, -0.0826], [0.0650, 0.0263, 0.0211]);
    /// The keyboard.
    pub const ARP: Self = Self::new(20.0, 22.0, 0.90, [0.10, 0.06, 0.10])
        .around([0.040, 0.068, 0.0905], [0.86, 0.040, 0.148]);
    /// The connectors at the back.
    pub const ANALYZER: Self = Self::new(205.0, 22.0, 0.95, [0.10, 0.04, -0.05])
        .around([0.1090, 0.0193, -0.1665], [0.2680, 0.0274, 0.0190]);
    pub const ROM: Self = Self::new(0.0, 76.0, 1.70, [0.0, 0.05, 0.0]);
    /// Power switch and inlet.
    pub const SETUP: Self = Self::new(158.0, 18.0, 0.62, [0.20, 0.04, -0.12])
        .around([0.225, 0.022, -0.166], [0.032, 0.026, 0.022]);

    fn towards(self, to: Self, k: f32) -> Self {
        let mix = |a: f32, b: f32| {
            if (b - a).abs() < 1e-3 {
                b
            } else {
                a + (b - a) * k
            }
        };
        let mix3 = |a: V, b: V| [0, 1, 2].map(|i| mix(a[i], b[i]));
        let (from, goal) = (self.brackets, to.brackets);
        Self {
            yaw: mix(self.yaw, to.yaw),
            pitch: mix(self.pitch, to.pitch),
            distance: mix(self.distance, to.distance),
            target: mix3(self.target, to.target),
            brackets: (
                mix3(from.0, goal.0),
                mix3(from.1, goal.1),
                mix(from.2, goal.2),
            ),
        }
    }
}

/// What a solid belongs to, which decides how strongly it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Case,
    Controls,
    Display,
    Detail,
}

impl Part {
    fn named(name: &str) -> Self {
        match name {
            "body" | "base" | "cheeks" | "panel" | "fizmo_panel" => Self::Case,
            "fizmo_knobs" | "knobs" | "buttons" | "wheels" => Self::Controls,
            "display" => Self::Display,
            _ => Self::Detail,
        }
    }
}

/// An edge and the normals of the two faces that meet there.
struct Edge {
    part: Part,
    ends: [u32; 2],
    normals: [V; 2],
}

struct Model {
    points: Vec<V>,
    faces: Vec<(Part, [u32; 3])>,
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
    /// Reads the binary glTF file that Sculta writes: one buffer, a mesh of
    /// one primitive for each part, nodes without transforms. Flat shading
    /// splits its vertices, so equal positions are joined again.
    fn read(glb: &[u8]) -> Option<Self> {
        let word = |at: usize| Some(u32::from_le_bytes(*glb.get(at..)?.first_chunk()?) as usize);
        let len = word(12)?;
        let json: serde_json::Value = serde_json::from_slice(glb.get(20..20 + len)?).ok()?;
        let bin = glb.get(28 + len..)?;
        let number = |v: &serde_json::Value| v.as_u64().map(|n| n as usize);
        // Type of the numbers and their bytes.
        let read = |accessor: &serde_json::Value| {
            let accessor = &json["accessors"][number(accessor)?];
            let view = &json["bufferViews"][number(&accessor["bufferView"])?];
            let at = number(&view["byteOffset"]).unwrap_or(0);
            let bytes = bin.get(at..at + number(&view["byteLength"])?)?;
            Some((number(&accessor["componentType"])?, bytes))
        };
        let (mut points, mut faces, mut edges) = (vec![], vec![], vec![]);
        for mesh in json["meshes"].as_array()? {
            let part = Part::named(mesh["name"].as_str()?);
            let p = &mesh["primitives"][0];
            let (5126, coords) = read(&p["attributes"]["POSITION"])? else {
                return None;
            };
            let coords: Vec<f32> = coords
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b))
                .collect();
            let mut known: HashMap<[i32; 3], u32> = HashMap::new();
            let joined: Vec<u32> = coords
                .as_chunks::<3>()
                .0
                .iter()
                .map(|&p| {
                    // To a hundredth of a millimetre.
                    *known
                        .entry(p.map(|x| (x * 1e5).round() as i32))
                        .or_insert_with(|| {
                            points.push(p);
                            points.len() as u32 - 1
                        })
                })
                .collect();
            let indices: Vec<usize> = match read(&p["indices"])? {
                (5123, b) => {
                    let b = b.as_chunks::<2>().0.iter();
                    b.map(|b| u16::from_le_bytes(*b).into()).collect()
                }
                (5125, b) => {
                    let b = b.as_chunks::<4>().0.iter();
                    b.map(|b| u32::from_le_bytes(*b) as usize).collect()
                }
                _ => return None,
            };
            // Buffers are padded to four bytes, which can add one index.
            for f in indices.as_chunks::<3>().0 {
                let [a, b, c] = f.map(|i| joined.get(i).copied());
                faces.push((part, [a?, b?, c?]));
            }
        }
        let normal = |f: [u32; 3]| {
            let [a, b, c] = f.map(|i| points[i as usize]);
            unit(cross(sub(b, a), sub(c, a)))
        };
        let mut open: HashMap<(u32, u32), V> = HashMap::new();
        for &(part, f) in &faces {
            let n = normal(f);
            for i in 0..3 {
                let (a, b) = (f[i], f[(i + 1) % 3]);
                if let Some(other) = open.remove(&(b, a)) {
                    // Diagonals of flat faces are not edges.
                    if dot(n, other) < 0.999 {
                        edges.push(Edge {
                            part,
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

/// Vertices of one kind in the common buffer: first and count.
type Span = (i32, i32);

/// Everything there is to draw, in one buffer. A vertex is a position, the
/// middle of its edge and the normals of the faces beside that edge; without
/// normals it is always drawn.
#[derive(Default)]
struct Geometry {
    data: Vec<f32>,
    solids: Span,
    display: Span,
    case: Span,
    controls: Span,
    detail: Span,
    dots: Span,
    floor: Span,
    /// Corners of a cube around the origin with sides of 1.
    brackets: Span,
    /// A square with sides of 1, across the X axis.
    section: Span,
}

const FLOATS: usize = 12;
const FLOOR: f32 = -0.06;

impl Geometry {
    fn new(model: &Model) -> Self {
        let mut g = Self::default();
        let faces = |which: fn(Part) -> bool| {
            let own = model.faces.iter().filter(move |(part, _)| which(*part));
            own.flat_map(|(_, f)| f.map(|i| model.points[i as usize]))
        };
        g.solids = g.add(faces(|_| true));
        g.display = g.add(faces(|p| p == Part::Display));
        g.case = g.edges(model, |p| p == Part::Case);
        g.controls = g.edges(model, |p| matches!(p, Part::Controls | Part::Display));
        g.detail = g.edges(model, |p| p == Part::Detail);

        g.dots = g.add((0..25 * 17).map(|i| {
            let (x, z) = ((i % 25) as f32, (i / 25) as f32);
            [(x - 12.0) * 0.125, FLOOR, (z - 8.0) * 0.125]
        }));

        let (low, high) = model
            .points
            .iter()
            .fold(([f32::MAX; 3], [f32::MIN; 3]), |b, p| {
                let of = |a: V, f: fn(f32, f32) -> f32| [0, 1, 2].map(|k| f(a[k], p[k]));
                (of(b.0, f32::min), of(b.1, f32::max))
            });
        let mut lines: Vec<[V; 2]> = vec![];
        let mut flat = |a: [f32; 2], b: [f32; 2]| lines.push([a, b].map(|[x, z]| [x, FLOOR, z]));
        flat([-1.5, 0.0], [1.5, 0.0]);
        flat([0.0, -1.0], [0.0, 1.0]);
        let [x0, x1, z0, z1] = [low[0], high[0], low[2], high[2]];
        for (a, b) in [([x0, z0], [x1, z0]), ([x0, z1], [x1, z1])] {
            flat(a, b);
        }
        for (a, b) in [([x0, z0], [x0, z1]), ([x1, z0], [x1, z1])] {
            flat(a, b);
        }
        // Width in front and depth at the right, with their witness lines.
        let (front, right) = (z1 + 0.085, x1 + 0.085);
        flat([x0, front], [x1, front]);
        flat([right, z0], [right, z1]);
        for x in [x0, x1] {
            flat([x, z1 + 0.025], [x, front + 0.025]);
        }
        for z in [z0, z1] {
            flat([x1 + 0.025, z], [right + 0.025, z]);
        }
        for (x, z) in [(x0, z0), (x1, z0), (x0, z1), (x1, z1)] {
            lines.push([[x, low[1], z], [x, FLOOR, z]]);
        }
        g.floor = g.add(lines.into_iter().flatten());

        let corners = (0..8).map(|i| [0, 1, 2].map(|k| if i >> k & 1 == 0 { -0.5 } else { 0.5 }));
        g.brackets = g.add(corners.flat_map(|c: V| {
            (0..3).flat_map(move |k| {
                let mut arm = c;
                arm[k] *= 0.6;
                [c, arm]
            })
        }));
        let square = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)];
        g.section =
            g.add((0..4).flat_map(|i| [square[i], square[(i + 1) % 4]].map(|(y, z)| [0.0, y, z])));
        g
    }

    fn vertex(&mut self, p: V, mid: V, normals: [V; 2]) {
        for v in [p, mid, normals[0], normals[1]] {
            self.data.extend(v);
        }
    }

    fn span(&self, first: usize) -> Span {
        let first = first / FLOATS;
        let count = self.data.len() / FLOATS - first;
        (first as i32, count as i32)
    }

    fn add(&mut self, points: impl Iterator<Item = V>) -> Span {
        let first = self.data.len();
        for p in points {
            self.vertex(p, p, [[0.0; 3]; 2]);
        }
        self.span(first)
    }

    fn edges(&mut self, model: &Model, which: fn(Part) -> bool) -> Span {
        let first = self.data.len();
        for e in model.edges.iter().filter(|e| which(e.part)) {
            let [a, b] = e.ends.map(|i| model.points[i as usize]);
            let mid = [0, 1, 2].map(|k| f32::midpoint(a[k], b[k]));
            // Between the facets of a round part only the outline is drawn.
            let sharp = dot(e.normals[0], e.normals[1]) < 0.85;
            let normals = if sharp { [[0.0; 3]; 2] } else { e.normals };
            self.vertex(a, mid, normals);
            self.vertex(b, mid, normals);
        }
        self.span(first)
    }
}

/// All that one frame needs, computed before egui paints.
#[derive(Clone, Copy)]
struct Frame {
    view: BgView,
    /// Where the section stands, in metres from the middle, and its strength.
    section: (f32, f32),
    ground: V,
    ink: V,
    accent: V,
    /// Physical pixels per logical one. Lines are one logical pixel wide.
    backing: f32,
}

/// Height of the page over the distance to it, twice.
const FOCAL: f32 = 2.7;
const NEAR: f32 = 0.08;
const FAR: f32 = 12.0;

impl BgView {
    fn eye(&self) -> (V, [V; 3]) {
        let (sy, cy) = self.yaw.to_radians().sin_cos();
        let (sp, cp) = self.pitch.to_radians().sin_cos();
        let back = [sy * cp, sp, cy * cp];
        let right = [cy, 0.0, -sy];
        let eye = [0, 1, 2].map(|i| self.target[i] + back[i] * self.distance);
        (eye, [right, cross(back, right), back])
    }

    /// Clip space from metres relative to the eye, column by column.
    fn matrix(&self, aspect: f32) -> [f32; 16] {
        let (_, [right, up, back]) = self.eye();
        let depth = (FAR + NEAR) / (NEAR - FAR);
        let mut m = [0.0; 16];
        for k in 0..3 {
            m[4 * k] = right[k] * FOCAL / aspect;
            m[4 * k + 1] = up[k] * FOCAL;
            m[4 * k + 2] = back[k] * depth;
            m[4 * k + 3] = -back[k];
        }
        m[14] = 2.0 * FAR * NEAR / (NEAR - FAR);
        m
    }
}

const VERTEX: &str = "#version 150 core
in vec3 aPoint;
in vec3 aMiddle;
in vec3 aNormalA;
in vec3 aNormalB;
uniform mat4 uMatrix;
uniform vec3 uEye;
uniform vec3 uScale;
uniform vec3 uMove;
uniform float uPull;
uniform float uDot;
out vec2 vFloor;
void main() {
    vec3 seen = uEye - aMiddle;
    vFloor = aPoint.xz;
    gl_PointSize = uDot;
    if (dot(aNormalA, seen) * dot(aNormalB, seen) > 0.0) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        return;
    }
    // Moved along the line of sight, an edge comes out of its own surface
    // and stays where it is on the screen.
    vec3 p = (aPoint * uScale + uMove - uEye) * uPull;
    gl_Position = uMatrix * vec4(p, 1.0);
}
";

const FRAGMENT: &str = "#version 150 core
in vec2 vFloor;
uniform vec4 uColor;
uniform float uFade;
out vec4 oColor;
void main() {
    float far = smoothstep(0.5, 1.5, length(vFloor)) * uFade;
    oColor = vec4(uColor.rgb, uColor.a * (1.0 - far));
}
";

const ATTRIBUTES: [&str; 4] = ["aPoint", "aMiddle", "aNormalA", "aNormalB"];
const UNIFORMS: [&str; 8] = [
    "uMatrix", "uEye", "uScale", "uMove", "uPull", "uDot", "uColor", "uFade",
];

/// OpenGL objects, deleted together. Collected one by one, so that a failure
/// half way leaves nothing behind.
#[derive(Default)]
struct Objects {
    programs: Vec<glow::Program>,
    arrays: Vec<glow::VertexArray>,
    buffers: Vec<glow::Buffer>,
    frames: Vec<glow::Framebuffer>,
    renders: Vec<glow::Renderbuffer>,
}

impl Objects {
    /// # Safety
    /// The context that made the objects must be current.
    unsafe fn delete(self, gl: &glow::Context) {
        unsafe {
            self.programs.iter().for_each(|&x| gl.delete_program(x));
            self.arrays.iter().for_each(|&x| gl.delete_vertex_array(x));
            self.buffers.iter().for_each(|&x| gl.delete_buffer(x));
            self.frames.iter().for_each(|&x| gl.delete_framebuffer(x));
            self.renders.iter().for_each(|&x| gl.delete_renderbuffer(x));
        }
    }

    unsafe fn program(&mut self, gl: &glow::Context) -> Result<glow::Program, String> {
        unsafe {
            let program = gl.create_program()?;
            self.programs.push(program);
            for (kind, source) in [
                (glow::VERTEX_SHADER, VERTEX),
                (glow::FRAGMENT_SHADER, FRAGMENT),
            ] {
                let shader = gl.create_shader(kind)?;
                gl.shader_source(shader, source);
                gl.compile_shader(shader);
                let compiled = gl.get_shader_compile_status(shader);
                let log = gl.get_shader_info_log(shader);
                gl.attach_shader(program, shader);
                // Goes with the program.
                gl.delete_shader(shader);
                if !compiled {
                    return Err(log);
                }
            }
            for (i, name) in (0..).zip(ATTRIBUTES) {
                gl.bind_attrib_location(program, i, name);
            }
            gl.link_program(program);
            if gl.get_program_link_status(program) {
                Ok(program)
            } else {
                Err(gl.get_program_info_log(program))
            }
        }
    }

    /// A framebuffer with a renderbuffer for every attachment. Leaves it bound.
    unsafe fn frame(
        &mut self,
        gl: &glow::Context,
        [w, h]: [i32; 2],
        samples: i32,
        attachments: &[(u32, u32)],
    ) -> Result<glow::Framebuffer, String> {
        unsafe {
            let frame = gl.create_framebuffer()?;
            self.frames.push(frame);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(frame));
            for &(attachment, format) in attachments {
                let render = gl.create_renderbuffer()?;
                self.renders.push(render);
                gl.bind_renderbuffer(glow::RENDERBUFFER, Some(render));
                gl.renderbuffer_storage_multisample(glow::RENDERBUFFER, samples, format, w, h);
                gl.framebuffer_renderbuffer(
                    glow::FRAMEBUFFER,
                    attachment,
                    glow::RENDERBUFFER,
                    Some(render),
                );
            }
            gl.bind_renderbuffer(glow::RENDERBUFFER, None);
            match gl.check_framebuffer_status(glow::FRAMEBUFFER) {
                glow::FRAMEBUFFER_COMPLETE => Ok(frame),
                status => Err(format!("framebuffer status {status:#x}")),
            }
        }
    }
}

/// Where the scene is drawn, and where its samples are averaged.
struct Target {
    size: [i32; 2],
    drawn: glow::Framebuffer,
    resolved: glow::Framebuffer,
    objects: Objects,
}

impl Target {
    unsafe fn new(gl: &glow::Context, size: [i32; 2]) -> Result<Self, String> {
        const COLOR: (u32, u32) = (glow::COLOR_ATTACHMENT0, glow::RGBA8);
        const DEPTH: (u32, u32) = (glow::DEPTH_ATTACHMENT, glow::DEPTH_COMPONENT24);
        unsafe {
            let samples = gl.get_parameter_i32(glow::MAX_SAMPLES).clamp(0, 4);
            let mut objects = Objects::default();
            let made = objects
                .frame(gl, size, samples, &[COLOR, DEPTH])
                .and_then(|drawn| Ok((drawn, objects.frame(gl, size, 0, &[COLOR])?)));
            match made {
                Ok((drawn, resolved)) => Ok(Self {
                    size,
                    drawn,
                    resolved,
                    objects,
                }),
                Err(e) => {
                    objects.delete(gl);
                    Err(e)
                }
            }
        }
    }
}

/// Colour and manner of one draw call.
#[derive(Clone, Copy)]
struct Pen {
    color: V,
    alpha: f32,
    scale: V,
    at: V,
    pull: f32,
    fade: f32,
}

impl Pen {
    const fn new(color: V, alpha: f32) -> Self {
        Self {
            color,
            alpha,
            scale: [1.0; 3],
            at: [0.0; 3],
            pull: 0.998,
            fade: 0.0,
        }
    }
}

struct Scene {
    /// Address of the context the objects belong to.
    context: usize,
    geometry: Geometry,
    program: glow::Program,
    array: glow::VertexArray,
    uniforms: [Option<glow::UniformLocation>; 8],
    objects: Objects,
    target: Option<Target>,
}

fn address(gl: &glow::Context) -> usize {
    std::ptr::from_ref(gl).addr()
}

impl Scene {
    unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        let model = Model::read(MODEL).ok_or("the model cannot be read")?;
        let mut geometry = Geometry::new(&model);
        let bytes: Vec<u8> = std::mem::take(&mut geometry.data)
            .into_iter()
            .flat_map(f32::to_ne_bytes)
            .collect();
        let mut objects = Objects::default();
        let made = unsafe {
            objects.program(gl).and_then(|program| {
                let array = gl.create_vertex_array()?;
                objects.arrays.push(array);
                let buffer = gl.create_buffer()?;
                objects.buffers.push(buffer);
                gl.bind_vertex_array(Some(array));
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
                gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &bytes, glow::STATIC_DRAW);
                for i in 0..ATTRIBUTES.len() as u32 {
                    let stride = FLOATS as i32 * 4;
                    gl.enable_vertex_attrib_array(i);
                    gl.vertex_attrib_pointer_f32(i, 3, glow::FLOAT, false, stride, i as i32 * 12);
                }
                gl.bind_vertex_array(None);
                gl.bind_buffer(glow::ARRAY_BUFFER, None);
                Ok((program, array))
            })
        };
        match made {
            Ok((program, array)) => Ok(Self {
                context: address(gl),
                geometry,
                program,
                array,
                uniforms: UNIFORMS.map(|name| unsafe { gl.get_uniform_location(program, name) }),
                objects,
                target: None,
            }),
            Err(e) => {
                unsafe { objects.delete(gl) };
                Err(e)
            }
        }
    }

    unsafe fn delete(self, gl: &glow::Context) {
        unsafe {
            if let Some(target) = self.target {
                target.objects.delete(gl);
            }
            self.objects.delete(gl);
        }
    }

    unsafe fn draw(&self, gl: &glow::Context, mode: u32, (first, count): Span, pen: Pen) {
        if pen.alpha < 0.002 {
            return;
        }
        let [_, _, scale, at, pull, _, color, fade] = &self.uniforms;
        let [r, g, b] = pen.color;
        unsafe {
            gl.uniform_3_f32_slice(scale.as_ref(), &pen.scale);
            gl.uniform_3_f32_slice(at.as_ref(), &pen.at);
            gl.uniform_1_f32(pull.as_ref(), pen.pull);
            gl.uniform_4_f32(color.as_ref(), r, g, b, pen.alpha);
            gl.uniform_1_f32(fade.as_ref(), pen.fade);
            gl.draw_arrays(mode, first, count);
        }
    }

    unsafe fn scene(&self, gl: &glow::Context, frame: &Frame, [w, h]: [i32; 2]) {
        let Frame {
            view,
            section,
            ground,
            ink,
            accent,
            ..
        } = *frame;
        let g = &self.geometry;
        let line = |alpha| Pen::new(ink, alpha);
        unsafe {
            gl.viewport(0, 0, w, h);
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::CULL_FACE);
            gl.color_mask(true, true, true, true);
            gl.depth_mask(true);
            gl.clear_color(ground[0], ground[1], ground[2], 1.0);
            gl.clear_depth_f32(1.0);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);

            gl.use_program(Some(self.program));
            gl.bind_vertex_array(Some(self.array));
            let matrix = view.matrix(w as f32 / h as f32);
            gl.uniform_matrix_4_f32_slice(self.uniforms[0].as_ref(), false, &matrix);
            gl.uniform_3_f32_slice(self.uniforms[1].as_ref(), &view.eye().0);
            // Dots keep their size on the page when the window is scaled.
            gl.uniform_1_f32(self.uniforms[5].as_ref(), (h as f32 / 400.0).max(1.5));

            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LESS);
            gl.disable(glow::BLEND);
            let solid = Pen {
                pull: 1.0,
                ..Pen::new(ground, 1.0)
            };
            self.draw(gl, glow::TRIANGLES, g.solids, solid);

            gl.depth_mask(false);
            gl.enable(glow::BLEND);
            gl.blend_equation(glow::FUNC_ADD);
            gl.blend_func_separate(
                glow::SRC_ALPHA,
                glow::ONE_MINUS_SRC_ALPHA,
                glow::ONE,
                glow::ONE_MINUS_SRC_ALPHA,
            );
            let floor = |alpha| Pen {
                fade: 1.0,
                pull: 1.0,
                ..line(alpha)
            };
            gl.enable(glow::PROGRAM_POINT_SIZE);
            self.draw(gl, glow::POINTS, g.dots, floor(0.16));
            gl.disable(glow::PROGRAM_POINT_SIZE);
            self.draw(gl, glow::LINES, g.floor, floor(0.10));

            gl.depth_func(glow::LEQUAL);
            self.draw(gl, glow::TRIANGLES, g.display, Pen::new(accent, 0.10));

            // Of lines on top of each other the strongest counts. Added up,
            // small controls would become as bright as the text.
            let mixed = |alpha: f32| {
                let color = [0, 1, 2].map(|k| ground[k] + (ink[k] - ground[k]) * alpha);
                Pen::new(color, 1.0)
            };
            let light = |c: V| c.iter().sum::<f32>();
            gl.blend_equation(if light(ink) > light(ground) {
                glow::MAX
            } else {
                glow::MIN
            });
            // A hint of the case behind what hides it.
            gl.depth_func(glow::GREATER);
            self.draw(gl, glow::LINES, g.case, mixed(0.03));
            gl.depth_func(glow::LEQUAL);
            self.draw(gl, glow::LINES, g.case, mixed(0.20));
            self.draw(gl, glow::LINES, g.controls, mixed(0.24));
            self.draw(gl, glow::LINES, g.detail, mixed(0.13));
            gl.blend_equation(glow::FUNC_ADD);

            let cut = Pen {
                scale: [1.0, 0.17, 0.40],
                at: [section.0, 0.065, 0.0],
                ..Pen::new(accent, section.1 * 0.30)
            };
            self.draw(gl, glow::LINES, g.section, cut);
            let (at, scale, shown) = view.brackets;
            let brackets = Pen {
                scale,
                at,
                ..Pen::new(accent, shown * 0.32)
            };
            self.draw(gl, glow::LINES, g.brackets, brackets);

            // As egui leaves things.
            gl.depth_mask(true);
            gl.depth_func(glow::LESS);
            gl.disable(glow::DEPTH_TEST);
            gl.bind_vertex_array(None);
            gl.use_program(None);
        }
    }

    /// Draws the frame and copies it to `onto`, which stays bound.
    unsafe fn paint(
        &mut self,
        gl: &glow::Context,
        info: &PaintCallbackInfo,
        onto: Option<glow::Framebuffer>,
        frame: &Frame,
    ) -> Result<(), String> {
        let page = info.viewport_in_pixels();
        if page.width_px <= 0 || page.height_px <= 0 {
            return Ok(());
        }
        let size = [page.width_px, page.height_px]
            .map(|n| ((n as f32 / frame.backing).round() as i32).max(1));
        unsafe {
            if self.target.as_ref().is_none_or(|t| t.size != size) {
                if let Some(old) = self.target.take() {
                    old.objects.delete(gl);
                }
                let made = Target::new(gl, size);
                gl.bind_framebuffer(glow::FRAMEBUFFER, onto);
                self.target = Some(made?);
            }
            let Some(target) = &self.target else {
                return Ok(());
            };
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target.drawn));
            self.scene(gl, frame, size);

            let [w, h] = size;
            let copy = |from, to, [x0, y0, x1, y1]: [i32; 4], filter| {
                gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(from));
                gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, to);
                gl.blit_framebuffer(0, 0, w, h, x0, y0, x1, y1, glow::COLOR_BUFFER_BIT, filter);
            };
            // Samples can only be averaged at the same size and format.
            copy(
                target.drawn,
                Some(target.resolved),
                [0, 0, w, h],
                glow::NEAREST,
            );
            let clip = info.clip_rect_in_pixels();
            gl.enable(glow::SCISSOR_TEST);
            gl.scissor(
                clip.left_px,
                clip.from_bottom_px,
                clip.width_px,
                clip.height_px,
            );
            let (x, y) = (page.left_px, page.from_bottom_px);
            let to = [x, y, x + page.width_px, y + page.height_px];
            copy(target.resolved, onto, to, glow::LINEAR);
            gl.bind_framebuffer(glow::FRAMEBUFFER, onto);
        }
        Ok(())
    }
}

/// The renderer, which lives and dies with the window's OpenGL context.
#[derive(Default)]
enum Renderer {
    #[default]
    None,
    Ready(Box<Scene>),
    /// Not tried again until the next window.
    Failed,
}

type Shared = Arc<Mutex<Renderer>>;

fn lock(renderer: &Shared) -> MutexGuard<'_, Renderer> {
    renderer.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Renderer {
    /// # Safety
    /// `gl` must be current.
    unsafe fn paint(
        &mut self,
        gl: &glow::Context,
        info: &PaintCallbackInfo,
        onto: Option<glow::Framebuffer>,
        frame: &Frame,
    ) {
        if matches!(self, Self::Failed) {
            return;
        }
        // Another context's objects went with it.
        let kept = match std::mem::take(self) {
            Self::Ready(scene) if scene.context == address(gl) => Ok(scene),
            _ => unsafe { Scene::new(gl) }.map(Box::new),
        };
        let painted = kept
            .and_then(|mut scene| unsafe { scene.paint(gl, info, onto, frame) }.map(|()| scene));
        *self = match painted {
            Ok(scene) => Self::Ready(scene),
            Err(e) => {
                nih_error!("3D background: {e}");
                Self::Failed
            }
        };
    }
}

pub struct Bg3d {
    pub visible: bool,
    now: BgView,
    goal: BgView,
    /// Follows the pointer a little.
    lean: [f32; 2],
    pointer: [f32; 2],
    /// Position of the filter's section, 0 to 1, and its strength.
    section: (f32, f32),
    cutoff: Option<f32>,
    /// Seconds, for the slow sway.
    time: f32,
    backing: f32,
    renderer: Shared,
}

impl Bg3d {
    #[must_use]
    pub fn new(visible: bool) -> Self {
        Self {
            visible,
            now: BgView::HOME,
            goal: BgView::HOME,
            lean: [0.0; 2],
            pointer: [0.0; 2],
            section: (0.5, 0.0),
            cutoff: None,
            time: 0.0,
            backing: 1.0,
            renderer: Shared::default(),
        }
    }

    /// Forgets the objects of a context that is gone. For every new window.
    pub fn reset_gl_context(&self) {
        *lock(&self.renderer) = Renderer::None;
    }

    #[must_use]
    pub fn has_gl_resources(&self) -> bool {
        matches!(*lock(&self.renderer), Renderer::Ready(_))
    }

    pub const fn look(&mut self, view: BgView) {
        self.goal = view;
    }

    /// Arrives at once, for still pictures.
    pub const fn jump(&mut self, view: BgView) {
        (self.now, self.goal) = (view, view);
    }

    /// Stands a section through the case where the filter is, 0 to 1.
    pub const fn cutoff(&mut self, at: Option<f32>) {
        self.cutoff = at;
    }

    fn view(&self) -> BgView {
        // Close views sway less.
        let sway = 2.5 * (self.now.distance - 0.5).max(0.2);
        BgView {
            yaw: self.now.yaw + self.lean[0] + sway * (self.time * 0.25).sin(),
            pitch: self.now.pitch + self.lean[1],
            ..self.now
        }
    }

    fn moving(&self) -> bool {
        let lean = [self.pointer[0] * 2.0, self.pointer[1]];
        let leaning = self
            .lean
            .iter()
            .zip(lean)
            .any(|(a, b)| (a - b).abs() > 0.02);
        leaning || self.now != self.goal
    }
}

impl zerosize_ui::Backdrop for Bg3d {
    fn prepare(&mut self, ctx: &egui::Context) {
        let native = ctx.input(|i| i.viewport().native_pixels_per_point);
        let backing = native.unwrap_or_else(|| ctx.pixels_per_point() / ctx.zoom_factor());
        self.backing = backing.clamp(1.0, 4.0);
        if ctx.input(|i| i.pointer.hover_pos()).is_none() {
            self.pointer = [0.0; 2];
        }
    }

    fn step(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, 0.05);
        self.time += dt;
        let k = 1.0 - (-dt * 4.0).exp();
        self.now = self.now.towards(self.goal, k);
        let lean = [self.pointer[0] * 2.0, self.pointer[1]];
        for (now, to) in self.lean.iter_mut().zip(lean) {
            *now += (to - *now) * k;
        }
        let (at, shown) = &mut self.section;
        *at += (self.cutoff.unwrap_or(*at) - *at) * k;
        *shown += (f32::from(self.cutoff.is_some()) - *shown) * k;
    }

    fn set_pointer(&mut self, x: f32, y: f32) {
        self.pointer = [x, y].map(|v| v.clamp(-1.0, 1.0));
    }

    fn repaint_after(&self) -> Option<Duration> {
        let wait = if self.moving() { 16 } else { 33 };
        self.visible.then(|| Duration::from_millis(wait))
    }

    fn shape(&mut self, rect: Rect, skin: &Skin) -> Option<Shape> {
        let renderer = Arc::clone(&self.renderer);
        let callback = if self.visible {
            let rgb = |c: Color32| [c.r(), c.g(), c.b()].map(|x| f32::from(x) / 255.0);
            let frame = Frame {
                view: self.view(),
                section: ((self.section.0 - 0.5) * 0.98, self.section.1),
                ground: rgb(skin.ground),
                ink: rgb(skin.ink),
                accent: rgb(skin.accent),
                backing: self.backing,
            };
            CallbackFn::new(move |info, painter| {
                // SAFETY: egui paints with its context current.
                unsafe {
                    let onto = painter.intermediate_fbo();
                    lock(&renderer).paint(painter.gl(), &info, onto, &frame);
                }
            })
        } else if self.has_gl_resources() {
            CallbackFn::new(move |_, painter| {
                let gl = painter.gl();
                if let Renderer::Ready(scene) = std::mem::take(&mut *lock(&renderer))
                    && scene.context == address(gl)
                {
                    // SAFETY: egui paints with its context current.
                    unsafe { scene.delete(gl) };
                }
            })
        } else {
            return None;
        };
        Some(Shape::Callback(PaintCallback {
            rect,
            callback: Arc::new(callback),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn the_brackets_hold_controls() {
        let glb = Model::read(MODEL).expect("closed model");
        for view in [
            BgView::WAVE,
            BgView::FILTER,
            BgView::ENVELOPE,
            BgView::MODULATION,
            BgView::MIX,
            BgView::EFFECTS,
            BgView::ARP,
            BgView::ANALYZER,
            BgView::SETUP,
        ] {
            let (center, size, _) = view.brackets;
            // Each control is a closed solid: it has to be all in or all out.
            let inside = |i: u32| {
                let p = glb.points[i as usize];
                (0..3).all(|k| (p[k] - center[k]).abs() <= size[k] / 2.0)
            };
            let own = |part: &Part| matches!(part, Part::Controls | Part::Detail);
            let (mut held, mut cut) = (0, 0);
            for (_, f) in glb.faces.iter().filter(|(part, _)| own(part)) {
                match f.iter().filter(|&&i| inside(i)).count() {
                    0 => {}
                    3 => held += 1,
                    _ => cut += 1,
                }
            }
            assert!(held > 0 && cut == 0, "{view:?}: {held} in, {cut} cut");
        }
    }

    #[test]
    fn the_target_is_in_the_middle_of_the_page() {
        for view in [BgView::HOME, BgView::WAVE, BgView::ANALYZER, BgView::ROM] {
            let m = view.matrix(4.0 / 3.0);
            let d = sub(view.target, view.eye().0);
            let clip = |row: usize| (0..3).map(|k| m[4 * k + row] * d[k]).sum::<f32>();
            assert!(clip(0).abs() < 1e-4 && clip(1).abs() < 1e-4);
            assert!((clip(3) - view.distance).abs() < 1e-4);
            let depth = (clip(2) + m[14]) / clip(3);
            assert!((-1.0..1.0).contains(&depth), "{depth}");
        }
    }

    #[test]
    fn the_camera_arrives() {
        use zerosize_ui::Backdrop as _;
        let mut bg = Bg3d::new(true);
        bg.look(BgView::FILTER);
        assert!(bg.moving());
        for _ in 0..400 {
            bg.step(0.016);
        }
        assert_eq!(bg.now, BgView::FILTER);
        assert!(!bg.moving());
    }
}
