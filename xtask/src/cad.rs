//! The Fizmo as solids: 1029 x 343 x 127 mm, 61 keys, two wheels, a panel with
//! 34 buttons, 23 knobs and a four-character display, and the five FIZMO knobs
//! above the keyboard. The overall size and the counts are published; where
//! each control sits is an approximation.
//!
//! One list of solids gives the GLB that the plugin draws, a Sculta script and
//! a drawing, so the three cannot disagree. Every solid is checked to be
//! closed before anything is written.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::{fs, io, path::Path};

type V = [f32; 3];

#[derive(Clone, Copy)]
enum Shape {
    /// Width, depth, height.
    Block(f32, f32, f32),
    /// Radius and height, standing up.
    Rod(f32, f32),
    /// Radius and width, lying along X.
    Wheel(f32, f32),
}

/// A solid with its centre in the frame of its part.
type Solid = (Shape, V);

struct Part {
    name: &'static str,
    color: V,
    /// Tilt about X in degrees, then the origin of the part's frame.
    frame: (f32, V),
    solids: Vec<Solid>,
}

const SEGMENTS: usize = 16;
const WIDTH: f32 = 1029.0;
const DEPTH: f32 = 343.0;
const FRONT: f32 = -DEPTH / 2.0;
/// Panel, sloping up towards the back.
const TILT: f32 = 12.0;
const PANEL: (f32, V) = (TILT, [0.0, 72.0, 102.0]);
const FLAT: (f32, V) = (0.0, [0.0; 3]);
const KEY: f32 = 23.5;
const KEYS_LEFT: f32 = -374.0;

fn parts() -> Vec<Part> {
    let dark = [0.05, 0.05, 0.07];
    let part = |name, color, frame, solids| Part {
        name,
        color,
        frame,
        solids,
    };
    let white = (0..36).map(|i| {
        let x = KEYS_LEFT + KEY * (i as f32 + 0.5);
        (
            Shape::Block(KEY - 1.2, 142.0, 18.0),
            [x, FRONT + 77.0, 62.0],
        )
    });
    let black = (0..35).filter(|i| ![2, 6].contains(&(i % 7))).map(|i| {
        let x = KEYS_LEFT + KEY * (i as f32 + 1.0);
        (Shape::Block(12.0, 92.0, 12.0), [x, FRONT + 101.0, 78.0])
    });
    let knob = |u: f32, v: f32| (Shape::Rod(9.0, 16.0), [u, v, 8.0]);
    let button = |u: f32, v: f32| (Shape::Block(15.0, 8.0, 5.0), [u, v, 2.5]);
    let grid = |u0: f32, du: f32, n: usize, v: f32| (0..n).map(move |i| (u0 + du * i as f32, v));

    // 5 + 18 knobs in all: the big five, then the rows of the panel.
    let knobs = grid(-300.0, 46.0, 9, 34.0).chain(grid(108.0, 46.0, 9, 34.0));
    let buttons = grid(-300.0, 38.0, 11, 2.0)
        .chain(grid(108.0, 38.0, 11, 2.0))
        .chain(grid(-300.0, 34.0, 6, 66.0))
        .chain(grid(290.0, 34.0, 6, 66.0));
    let rear = DEPTH / 2.0;
    vec![
        part(
            "base",
            [0.10, 0.08, 0.14],
            FLAT,
            vec![
                (Shape::Block(WIDTH, DEPTH, 46.0), [0.0, 0.0, 29.0]),
                (
                    Shape::Block(WIDTH - 4.0, 34.0, 73.0),
                    [0.0, rear - 19.0, 87.5],
                ),
            ],
        ),
        part(
            "cheeks",
            [0.16, 0.10, 0.28],
            FLAT,
            vec![
                (
                    Shape::Block(136.0, 156.0, 24.0),
                    [-446.0, FRONT + 80.0, 64.0],
                ),
                (Shape::Block(38.0, 156.0, 24.0), [494.0, FRONT + 80.0, 64.0]),
            ],
        ),
        part(
            "panel",
            [0.30, 0.16, 0.55],
            PANEL,
            vec![(Shape::Block(WIDTH - 8.0, 184.0, 8.0), [0.0, 0.0, -4.0])],
        ),
        part(
            "fizmo_panel",
            dark,
            PANEL,
            vec![(Shape::Block(420.0, 38.0, 2.0), [0.0, -66.0, 1.0])],
        ),
        part(
            "fizmo_knobs",
            [0.75, 0.75, 0.80],
            PANEL,
            grid(-160.0, 80.0, 5, -66.0)
                .map(|(u, v)| (Shape::Rod(14.0, 20.0), [u, v, 12.0]))
                .collect(),
        ),
        part(
            "knobs",
            dark,
            PANEL,
            knobs.map(|(u, v)| knob(u, v)).collect(),
        ),
        part(
            "buttons",
            [0.45, 0.45, 0.55],
            PANEL,
            buttons.map(|(u, v)| button(u, v)).collect(),
        ),
        part(
            "display",
            [0.30, 0.02, 0.02],
            PANEL,
            vec![
                (Shape::Block(96.0, 34.0, 4.0), [0.0, 62.0, 2.0]),
                (Shape::Block(16.0, 24.0, 1.5), [-33.0, 62.0, 4.7]),
                (Shape::Block(16.0, 24.0, 1.5), [-11.0, 62.0, 4.7]),
                (Shape::Block(16.0, 24.0, 1.5), [11.0, 62.0, 4.7]),
                (Shape::Block(16.0, 24.0, 1.5), [33.0, 62.0, 4.7]),
            ],
        ),
        part("white_keys", [0.92, 0.92, 0.90], FLAT, white.collect()),
        part("black_keys", dark, FLAT, black.collect()),
        part(
            "wheels",
            dark,
            FLAT,
            vec![
                (Shape::Wheel(30.0, 16.0), [-462.0, -60.0, 62.0]),
                (Shape::Wheel(30.0, 16.0), [-426.0, -60.0, 62.0]),
            ],
        ),
        part(
            "sockets",
            [0.70, 0.70, 0.74],
            FLAT,
            (0..9)
                .map(|i| {
                    (
                        Shape::Block(17.0, 6.0, 17.0),
                        [-330.0 + 44.0 * i as f32, rear + 1.0, 62.0],
                    )
                })
                .chain([(Shape::Block(48.0, 6.0, 26.0), [390.0, rear + 1.0, 62.0])])
                .collect(),
        ),
        part(
            "feet",
            dark,
            FLAT,
            [
                (-470.0, -140.0),
                (470.0, -140.0),
                (-470.0, 140.0),
                (470.0, 140.0),
            ]
            .map(|(x, y)| (Shape::Rod(12.0, 6.0), [x, y, 3.0]))
            .to_vec(),
        ),
    ]
}

/// Corners and outward triangles of a solid about its own centre.
fn mesh(shape: Shape) -> (Vec<V>, Vec<[u32; 3]>) {
    let ring = |r: f32, h: f32, place: fn(f32, f32, f32) -> V| {
        let n = SEGMENTS as u32;
        let mut v = vec![place(0.0, 0.0, -h / 2.0), place(0.0, 0.0, h / 2.0)];
        for i in 0..n {
            let (s, c) = (i as f32 / n as f32 * std::f32::consts::TAU).sin_cos();
            v.push(place(r * c, r * s, -h / 2.0));
            v.push(place(r * c, r * s, h / 2.0));
        }
        let faces = (0..n).flat_map(|i| {
            let (a, b) = (2 + 2 * i, 2 + 2 * ((i + 1) % n));
            [
                [0, b, a],
                [1, a + 1, b + 1],
                [a, b, b + 1],
                [a, b + 1, a + 1],
            ]
        });
        (v, faces.collect())
    };
    match shape {
        Shape::Block(w, d, h) => {
            let corner = |i: usize| {
                let pick = |bit: usize, size: f32| {
                    if i >> bit & 1 == 0 {
                        -size / 2.0
                    } else {
                        size / 2.0
                    }
                };
                [pick(0, w), pick(1, d), pick(2, h)]
            };
            let quads = [
                [0, 2, 3, 1],
                [4, 5, 7, 6],
                [0, 1, 5, 4],
                [2, 6, 7, 3],
                [0, 4, 6, 2],
                [1, 3, 7, 5],
            ];
            let faces = quads
                .iter()
                .flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
            ((0..8).map(corner).collect(), faces.collect())
        }
        Shape::Rod(r, h) => ring(r, h, |a, b, c| [a, b, c]),
        Shape::Wheel(r, h) => ring(r, h, |a, b, c| [c, a, b]),
    }
}

/// Every edge must be used once in each direction, and the volume be positive.
fn closed(v: &[V], faces: &[[u32; 3]]) -> bool {
    let mut edges: HashMap<(u32, u32), u32> = HashMap::new();
    for f in faces {
        for i in 0..3 {
            *edges.entry((f[i], f[(i + 1) % 3])).or_default() += 1;
        }
    }
    let volume: f32 = faces
        .iter()
        .map(|f| {
            let [a, b, c] = f.map(|i| v[i as usize]);
            a[0] * (b[1] * c[2] - b[2] * c[1])
                + a[1] * (b[2] * c[0] - b[0] * c[2])
                + a[2] * (b[0] * c[1] - b[1] * c[0])
        })
        .sum();
    volume > 0.0
        && edges
            .iter()
            .all(|(&(a, b), &n)| n == 1 && edges.get(&(b, a)) == Some(&1))
}

fn placed(p: V, at: V, (tilt, origin): (f32, V)) -> V {
    let q = [p[0] + at[0], p[1] + at[1], p[2] + at[2]];
    let (s, c) = tilt.to_radians().sin_cos();
    [
        q[0] + origin[0],
        q[1] * c - q[2] * s + origin[1],
        q[1] * s + q[2] * c + origin[2],
    ]
}

fn glb(parts: &[Part]) -> Vec<u8> {
    let mut bin: Vec<u8> = vec![];
    let (mut views, mut accessors, mut meshes, mut nodes, mut materials) =
        (vec![], vec![], vec![], vec![], vec![]);
    for (n, part) in parts.iter().enumerate() {
        let (mut v, mut faces) = (vec![], vec![]);
        for &(shape, at) in &part.solids {
            let (own, tri) = mesh(shape);
            assert!(closed(&own, &tri), "{} is not closed", part.name);
            let first = v.len() as u32;
            // glTF has Y up and metres.
            v.extend(own.iter().map(|&p| {
                let q = placed(p, at, part.frame);
                [q[0] / 1000.0, q[2] / 1000.0, -q[1] / 1000.0]
            }));
            faces.extend(tri.iter().map(|t| t.map(|i| i + first)));
        }
        let bound = |f: fn(f32, f32) -> f32| {
            let b = v
                .iter()
                .copied()
                .reduce(|a, b| [0, 1, 2].map(|k| f(a[k], b[k])));
            let [x, y, z] = b.expect("every part has solids");
            format!("[{x},{y},{z}]")
        };
        let at = bin.len();
        bin.extend(v.iter().flatten().flat_map(|x| x.to_le_bytes()));
        let mid = bin.len();
        bin.extend(faces.iter().flatten().flat_map(|i| i.to_le_bytes()));
        views.push(format!(
            r#"{{"buffer":0,"byteOffset":{at},"byteLength":{},"target":34962}}"#,
            mid - at
        ));
        views.push(format!(
            r#"{{"buffer":0,"byteOffset":{mid},"byteLength":{},"target":34963}}"#,
            bin.len() - mid
        ));
        accessors.push(format!(
            r#"{{"bufferView":{},"componentType":5126,"count":{},"type":"VEC3","min":{},"max":{}}}"#,
            2 * n, v.len(), bound(f32::min), bound(f32::max)));
        accessors.push(format!(
            r#"{{"bufferView":{},"componentType":5125,"count":{},"type":"SCALAR"}}"#,
            2 * n + 1,
            faces.len() * 3
        ));
        meshes.push(format!(
            r#"{{"name":"{}","primitives":[{{"attributes":{{"POSITION":{}}},"indices":{},"material":{n}}}]}}"#,
            part.name, 2 * n, 2 * n + 1));
        nodes.push(format!(r#"{{"name":"{}","mesh":{n}}}"#, part.name));
        let [r, g, b] = part.color;
        materials.push(format!(
            r#"{{"name":"{}","pbrMetallicRoughness":{{"baseColorFactor":[{r},{g},{b},1],"metallicFactor":0.1,"roughnessFactor":0.5}}}}"#,
            part.name));
    }
    let all: Vec<String> = (0..parts.len()).map(|n| n.to_string()).collect();
    let mut json = format!(
        r#"{{"asset":{{"version":"2.0","generator":"cargo xtask cad"}},"scene":0,"scenes":[{{"nodes":[{}]}}],"nodes":[{}],"meshes":[{}],"materials":[{}],"accessors":[{}],"bufferViews":[{}],"buffers":[{{"byteLength":{}}}]}}"#,
        all.join(","),
        nodes.join(","),
        meshes.join(","),
        materials.join(","),
        accessors.join(","),
        views.join(","),
        bin.len()
    );
    while !json.len().is_multiple_of(4) {
        json.push(' ');
    }
    let word = |n: usize| (n as u32).to_le_bytes();
    [
        b"glTF",
        &word(2)[..],
        &word(28 + json.len() + bin.len()),
        &word(json.len()),
        b"JSON",
        json.as_bytes(),
        &word(bin.len()),
        b"BIN\0",
        &bin,
    ]
    .concat()
}

fn sculta(parts: &[Part]) -> String {
    let mut s = String::from(
        "# Ensoniq Fizmo, 1029 x 343 x 127 mm. Generated by `cargo xtask cad`; edit xtask/src/cad.rs.\n\
         # Overall size and control counts are published figures, control positions are approximate.\n\
         # This script has not been evaluated with Sculta, which is not publicly available.\n\n\
         units(\"mm\")\n\n",
    );
    let (tilt, [x, y, z]) = PANEL;
    let _ = writeln!(
        s,
        "def to_panel(m) = m | rot({tilt:.1}, 0, 0) | move({x:.1}, {y:.1}, {z:.1})\n"
    );
    for p in parts {
        let _ = writeln!(s, "{} = union([", p.name);
        for (shape, [x, y, z]) in &p.solids {
            let at = format!("at=({x:.2}, {y:.2}, {z:.2})");
            let _ = match shape {
                Shape::Block(w, d, h) => writeln!(s, "    box({w:.2}, {d:.2}, {h:.2}, {at}),"),
                Shape::Rod(r, h) => writeln!(s, "    cyl({r:.2}, {h:.2}, segs={SEGMENTS}, {at}),"),
                Shape::Wheel(r, h) => {
                    writeln!(s, "    cyl({r:.2}, {h:.2}, segs={SEGMENTS}, axis=x, {at}),")
                }
            };
        }
        let tilted = if p.frame.0 == 0.0 {
            ""
        } else {
            " | to_panel()"
        };
        let [r, g, b] = p.color;
        let _ = writeln!(
            s,
            "]){tilted} | mat(\"{}\", color=({r:.2}, {g:.2}, {b:.2})) | flat()\n",
            p.name
        );
    }
    s
}

/// Top, front and side view.
fn drawing(parts: &[Part]) -> String {
    let mut s = String::from(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1560 760\" font-family=\"monospace\" font-size=\"14\">\n\
         <rect width=\"1560\" height=\"760\" fill=\"#fff\"/>\n<g fill=\"none\" stroke=\"#223\" stroke-width=\".7\">\n",
    );
    #[allow(clippy::type_complexity)]
    let views: [(f32, f32, fn(V) -> [f32; 2]); 3] = [
        (560.0, 240.0, |p| [p[0], -p[1]]),
        (560.0, 640.0, |p| [p[0], -p[2]]),
        (1330.0, 640.0, |p| [p[1], -p[2]]),
    ];
    for (x0, y0, project) in views {
        for p in parts {
            for &(shape, at) in &p.solids {
                let (v, _) = mesh(shape);
                let mut q: Vec<[f32; 2]> =
                    v.iter().map(|&c| project(placed(c, at, p.frame))).collect();
                let hull = hull(&mut q);
                let points: Vec<String> = hull
                    .iter()
                    .map(|q| format!("{:.1},{:.1}", q[0] + x0, q[1] + y0))
                    .collect();
                let _ = writeln!(s, "<polygon points=\"{}\"/>", points.join(" "));
            }
        }
    }
    s + "</g>\n<g fill=\"#223\" text-anchor=\"middle\">\n\
         <text x=\"560\" y=\"450\">TOP  1029 x 343</text>\n<text x=\"560\" y=\"680\">FRONT  1029 x 127</text>\n\
         <text x=\"1330\" y=\"680\">SIDE  343 x 127</text>\n\
         <text x=\"1330\" y=\"60\">ENSONIQ FIZMO, mm</text>\n<text x=\"1330\" y=\"84\">control positions approximate</text>\n</g>\n</svg>\n"
}

fn hull(q: &mut [[f32; 2]]) -> Vec<[f32; 2]> {
    q.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    let half = |points: &mut dyn Iterator<Item = &[f32; 2]>| {
        let mut h: Vec<[f32; 2]> = vec![];
        for &p in points {
            while let [.., a, b] = h[..]
                && (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]) <= 1e-3
            {
                h.pop();
            }
            h.push(p);
        }
        h.pop();
        h
    };
    let mut lower = half(&mut q.iter());
    lower.extend(half(&mut q.iter().rev()));
    lower
}

pub fn write() -> io::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let parts = parts();
    let all = parts.iter().flat_map(|p| {
        p.solids
            .iter()
            .flat_map(move |&(s, at)| mesh(s).0.into_iter().map(move |v| placed(v, at, p.frame)))
    });
    let (low, high) = all.fold(([f32::MAX; 3], [f32::MIN; 3]), |(l, h), p| {
        (
            [0, 1, 2].map(|k| l[k].min(p[k])),
            [0, 1, 2].map(|k| h[k].max(p[k])),
        )
    });
    fs::write(
        root.join("crates/gizmo-plugin/assets/gizmo_cad.glb"),
        glb(&parts),
    )?;
    fs::write(root.join("cad/gizmo.sculta"), sculta(&parts))?;
    fs::write(root.join("cad/gizmo_blueprint.svg"), drawing(&parts))?;
    let solids: usize = parts.iter().map(|p| p.solids.len()).sum();
    println!(
        "{} parts, {solids} closed solids, {:.0} x {:.0} x {:.0} mm",
        parts.len(),
        high[0] - low[0],
        high[1] - low[1],
        high[2] - low[2]
    );
    Ok(())
}
