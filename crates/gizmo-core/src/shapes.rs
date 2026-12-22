//! Character of the generated waves.
//!
//! Each wave is a small patch for one additive generator: how bright and loud it
//! is along its frames, where it resonates, how irregular its partials are and
//! how often they change, whether it beats a rhythm or sweeps a tone. The settings were
//! searched until the generated wave had the character of the instrument's; no
//! sample and no list of partials of the original is recorded here.

use std::f32::consts::TAU;

/// Partials that stand out at random.
struct Grain {
    /// 0 leaves the partials even; the more, the fewer stand out.
    depth: f32,
    /// How many different sets of partials the wave goes through.
    places: usize,
    /// Whether one set turns into the next or jumps.
    blend: bool,
    /// Whether every partial changes at a time of its own.
    apart: bool,
    seed: usize,
}

/// A resonance.
struct Hump {
    /// In dB, along the wave.
    height: &'static [f32],
    /// In octaves.
    width: f32,
    /// Its place along the wave, in octaves above the fundamental.
    centre: &'static [f32],
}

/// A rhythm on a grid of 32 steps along the wave.
struct Beat {
    hits: u32,
    /// How fast a hit dies away, per step.
    decay: f32,
    /// Level between the hits, in dB.
    floor: f32,
    /// How much brighter a hit is, in octaves.
    bright: f32,
}

/// One tone that falls within every frame, as a resonance swept by an envelope.
/// It replaces the partials. At the end it turns back up while the next fall
/// fades in, so the frame loops without a seam. Pitches are in octaves above the
/// fundamental and times in parts of the frame, each along the wave.
struct Sweep {
    /// Where the fall begins.
    top: &'static [f32],
    /// Where it would end.
    low: &'static [f32],
    /// When it begins.
    at: &'static [f32],
    /// Time constant of the fall.
    fall: &'static [f32],
    /// How long the next fall fades in.
    cross: &'static [f32],
    /// How high the tone gets back up.
    back: &'static [f32],
    /// Time constant of the way back.
    up: f32,
    /// Level of the second harmonic.
    second: f32,
    /// How far below its top the tone starts, and how long it takes to get there.
    lift: f32,
    rise: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    /// An even loudness within the period.
    Spread,
    /// One pulse per period.
    Aligned,
    Random,
}

pub struct Shape {
    /// RMS level in the ROM, relative to full scale.
    pub loudness: f32,
    /// Exponent by which partials fall with frequency.
    tilt: f32,
    /// Level of the even harmonics, in dB.
    even: f32,
    /// Level of partials between the harmonics, in dB.
    between: f32,
    /// Steepness of the low-pass.
    slope: f32,
    humps: &'static [Hump],
    /// Low-pass corner along the wave, in octaves above the fundamental.
    cut: &'static [f32],
    /// Loudness along the wave, in dB.
    level: &'static [f32],
    grain: Grain,
    phase: Phase,
    beat: Option<Beat>,
    sweep: Option<Sweep>,
}

/// Stable pseudo-random value in 0..1 for a pair of integers.
fn hash(a: usize, b: usize) -> f32 {
    let mut n = (a as u32).wrapping_mul(0x9E37_79B9) ^ (b as u32).wrapping_mul(0x85EB_CA6B) | 1;
    for _ in 0..3 {
        n ^= n << 13;
        n ^= n >> 17;
        n ^= n << 5;
    }
    n as f32 / 4_294_967_296.0
}

fn along(points: &[f32], u: f32) -> f32 {
    let x = u.clamp(0.0, 1.0) * (points.len() - 1) as f32;
    let i = x as usize;
    let next = points[(i + 1).min(points.len() - 1)];
    points[i] + (next - points[i]) * (x - i as f32)
}

fn gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// What one frame of a zone holds.
pub struct Frame {
    /// Periods of the tone.
    pub cycles: f32,
    pub len: usize,
    /// The highest partial, counted in periods of the frame.
    pub highest: usize,
    /// Octaves by which a voice was sampled higher than in the zone that the
    /// shape describes. Its resonances lie that much lower above the tone.
    pub higher: f32,
    /// Whether the frame is a burst between silences, which begins and ends at
    /// zero.
    pub burst: bool,
}

/// Loudness in dB and brightness in octaves at one place of the wave.
struct Place {
    level: f32,
    cut: f32,
    bright: f32,
}

/// A resonance at one place of the wave.
struct Resonance {
    gain: f32,
    width: f32,
    centre: f32,
}

impl Shape {
    /// Shape of a panel wave, for all but the plain ones and the drums.
    pub fn of(wave: usize) -> Option<&'static Self> {
        let index = match wave {
            4..=41 => wave - 4,
            43..=58 => wave - 5,
            _ => return None,
        };
        SHAPES.get(index)
    }

    fn place(&self, u: f32) -> Place {
        let mut p = Place {
            level: along(self.level, u),
            cut: along(self.cut, u),
            bright: 0.0,
        };
        if let Some(beat) = &self.beat {
            let step = u * 32.0;
            let last = (0..32).rfind(|&b| beat.hits >> b & 1 == 1 && b as f32 <= step);
            let hit = last.map_or(0.0, |b| (-beat.decay * (step - b as f32)).exp());
            p.level += beat.floor * (1.0 - hit);
            p.cut += beat.bright * hit;
            p.bright = beat.bright * hit;
        }
        p
    }

    /// Strength of a partial `octave` above the fundamental.
    fn body(&self, octave: f32, place: &Place, humps: &[Resonance]) -> f32 {
        let fall = (2.0 * self.slope * (octave - place.cut))
            .clamp(-60.0, 60.0)
            .exp2();
        let hump = |h: &Resonance| h.gain * (-((octave - h.centre) / h.width).powi(2)).exp();
        (-self.tilt * octave).exp2() / (1.0 + fall).sqrt() + humps.iter().map(hump).sum::<f32>()
    }

    /// The frame `u` (0..1) of the way through the wave.
    pub fn frame(&self, u: f32, frame: &Frame) -> Vec<f32> {
        let &Frame { cycles, len, .. } = frame;
        if let Some(sweep) = &self.sweep {
            return sweep.frame(u, cycles, len);
        }
        let place = self.place(u);
        let hump = |h: &Hump| Resonance {
            gain: gain(along(h.height, u)),
            width: h.width,
            centre: along(h.centre, u) + place.bright,
        };
        let humps: Vec<_> = self.humps.iter().map(hump).collect();
        let (level, even, between) = (gain(place.level), gain(self.even), gain(self.between));
        let grain = &self.grain;
        let at = u * grain.places as f32;
        let first = grain.seed * 256;
        let spread = (2.0 * grain.depth + 1.0).sqrt();
        let stands = |set, n| spread * hash(first + set, n).powf(grain.depth);
        let sine: Vec<f32> = (0..len)
            .map(|i| (TAU * i as f32 / len as f32).sin())
            .collect();
        let mut out = vec![0.0; len];
        for n in 1..=frame.highest {
            let h = n as f32 / cycles;
            let kind = if (h - h.round()).abs() >= 0.02 {
                between
            } else if h.round() as u32 & 1 == 0 {
                even
            } else {
                1.0
            };
            let mut a = level * kind * self.body(h.log2() + frame.higher, &place, &humps);
            if grain.depth > 0.0 {
                let own = if grain.apart {
                    hash(first + 255, n + 8192)
                } else {
                    0.0
                };
                let (set, t) = ((at + own) as usize, (at + own).fract());
                let now = stands(set, n);
                let next = if grain.blend { stands(set + 1, n) } else { now };
                a *= now + (next - now) * t;
            }
            if a < 1e-5 {
                continue;
            }
            let mut p = match self.phase {
                Phase::Spread => ((n * n / 3) & 1) * len / 2,
                Phase::Aligned => 0,
                Phase::Random if frame.burst => {
                    if hash(first, n + 4096) < 0.5 {
                        len / 2
                    } else {
                        0
                    }
                }
                Phase::Random => {
                    let set = if grain.blend { 0 } else { at as usize };
                    (hash(first + set, n + 4096) * len as f32) as usize % len
                }
            };
            for x in &mut out {
                *x += a * sine[p];
                p += n;
                if p >= len {
                    p -= len;
                }
            }
        }
        out
    }
}

impl Sweep {
    fn frame(&self, u: f32, cycles: f32, len: usize) -> Vec<f32> {
        let [top, low, at, fall, cross, back] = [
            self.top, self.low, self.at, self.fall, self.cross, self.back,
        ]
        .map(|points| along(points, u));
        let (top, low, back) = (top.exp2(), low.exp2(), back.exp2());
        // Twice the frame: the second half goes on below the next fall.
        let mut turn = 0.0;
        let tone: Vec<f32> = (0..2 * len)
            .map(|i| {
                let s = i as f32 / len as f32;
                let fallen = (-(s - self.rise).max(0.0) / fall).exp();
                let begun = (-self.lift * (1.0 - s / self.rise).max(0.0)).exp2();
                let returned = ((s - 1.0 - cross).min(0.0) / self.up).exp();
                let pitch = (low + (top - low) * fallen) * begun + back * returned;
                turn = (turn + pitch * cycles / len as f32).fract();
                (TAU * turn).sin() + self.second * (2.0 * TAU * turn).sin()
            })
            .collect();
        let start = (at * len as f32).round() as isize;
        (0..len as isize)
            .map(|i| {
                let i = (i - start).rem_euclid(len as isize) as usize;
                let new = (i as f32 / len as f32 / cross).min(1.0);
                new * tone[i] + (1.0 - new) * tone[i + len]
            })
            .collect()
    }
}

#[rustfmt::skip]
const SHAPES: [Shape; 54] = [
    // 4: LONG GONG 2
    Shape { loudness: 0.16, tilt: 0.25, even: -1.7, between: 1.1, slope: 12.0, humps: &[Hump { height: &[19.8], width: 1.32, centre: &[-0.71, -0.74, -1.24, -0.96, -1.62] }, Hump { height: &[-6.3], width: 2.22, centre: &[0.72, -0.41, 1.3, -4.91, 1.4] }], cut: &[0.9, 0.8, -0.34, 3.99, 0.27, 3.98, 2.42, 2.61, 1.3], level: &[-39.3, -35.5, -34.5, -39.6, -31.5, -39.2, -36.3, -36.6, -34.8], grain: Grain { depth: 4.2, places: 1, blend: false, apart: false, seed: 508 }, phase: Phase::Spread, beat: None, sweep: None },
    // 5: CHIME-X
    Shape { loudness: 0.43, tilt: 0.43, even: 5.0, between: -20.1, slope: 1.0, humps: &[Hump { height: &[25.0], width: 0.28, centre: &[-0.11, 0.85, 1.69, 1.66, 1.48] }, Hump { height: &[13.9], width: 0.08, centre: &[-1.89, 0.97, 1.05, 2.85, 2.55] }], cut: &[-3.34, -0.6, 4.31, 3.71, 4.98, 4.72, 11.24, 23.25, 16.82], level: &[-21.1, -14.6, -30.0, -31.7, -34.1, -31.6, -38.0, -33.0, -32.0], grain: Grain { depth: 0.78, places: 16, blend: true, apart: false, seed: 89 }, phase: Phase::Random, beat: None, sweep: None },
    // 6: MIRROR-X
    Shape { loudness: 0.23, tilt: 0.48, even: -1.4, between: -7.6, slope: 12.0, humps: &[Hump { height: &[-27.8], width: 0.7, centre: &[4.07, 2.96, 3.82, 2.63, 5.57] }, Hump { height: &[-2.1], width: 0.06, centre: &[2.66, 2.34, 1.99, 1.92, 3.05] }], cut: &[0.23, 4.9, 0.13, 4.12, 4.3, -1.04, 0.44, 0.37, 3.19], level: &[-10.6, -36.3, -1.0, -24.3, -41.3, -3.8, -12.0, -29.1, -24.1], grain: Grain { depth: 9.04, places: 16, blend: true, apart: false, seed: 537 }, phase: Phase::Spread, beat: None, sweep: None },
    // 7: SPARKLERS
    Shape { loudness: 0.38, tilt: -1.0, even: -0.1, between: 3.7, slope: 1.87, humps: &[Hump { height: &[-0.8], width: 0.27, centre: &[3.09, 4.04, 3.02, 4.54, -0.91, 0.0, 3.74, 3.22, -4.04] }, Hump { height: &[9.9], width: 0.05, centre: &[1.1, 0.88, 2.2, -3.2, 1.04, 1.05, 2.66, 1.93, -1.54] }], cut: &[0.97, -2.23, 1.75, -0.22, -2.12, -2.19, -0.53, 0.13, -3.86], level: &[-24.9, -11.1, -38.5, -20.9, -2.4, -0.5, -17.5, -20.1, 6.1], grain: Grain { depth: 2.61, places: 9, blend: true, apart: false, seed: 226 }, phase: Phase::Spread, beat: None, sweep: None },
    // 8: TUBULAR-X
    Shape { loudness: 0.29, tilt: -1.0, even: 19.6, between: 6.0, slope: 12.0, humps: &[Hump { height: &[7.1], width: 0.45, centre: &[4.56, 4.6, 4.71, 4.69, 4.75, 4.5, 4.64, 4.73] }, Hump { height: &[25.0], width: 0.09, centre: &[1.75, 3.41, 1.33, 2.02, 1.94, 1.95, 1.82, 2.01] }], cut: &[3.35, 3.25, 3.19, 3.17, 3.15, 3.27, 2.89, 3.33], level: &[-50.7, -51.3, -45.8, -45.3, -45.2, -47.2, -50.3, -45.8], grain: Grain { depth: 2.59, places: 4, blend: true, apart: false, seed: 12 }, phase: Phase::Random, beat: None, sweep: None },
    // 9: BELL XWAVE 3
    Shape { loudness: 0.42, tilt: 1.22, even: -4.0, between: -11.4, slope: 12.0, humps: &[Hump { height: &[-22.3], width: 0.54, centre: &[3.65, 4.08, 3.87, 3.78, 4.38] }, Hump { height: &[-5.1], width: 0.12, centre: &[1.83, 1.81, 2.32, 3.41, 3.4] }], cut: &[2.07, 0.55, -0.11, 1.75, 1.47, 2.18, 2.11, 2.16, 2.28], level: &[-4.9, -3.0, -6.6, -3.1, -2.4, -4.5, -5.6, -7.6, -10.4], grain: Grain { depth: 1.01, places: 8, blend: true, apart: false, seed: 778 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 10: BELL XWAVE 4
    Shape { loudness: 0.43, tilt: -0.47, even: 20.0, between: 13.0, slope: 12.0, humps: &[Hump { height: &[25.0], width: 0.07, centre: &[0.94, 0.97, 0.99, 1.01, 0.99] }, Hump { height: &[21.6], width: 0.16, centre: &[1.71, 1.94, 2.53, 2.43, 1.7] }], cut: &[3.33, 3.49, 3.6, 3.56, 3.3, 3.09, 3.16, 3.21, -4.58], level: &[-46.2, -51.0, -54.3, -52.6, -53.5, -51.3, -52.7, -56.2, -45.8], grain: Grain { depth: 0.38, places: 4, blend: false, apart: false, seed: 667 }, phase: Phase::Spread, beat: None, sweep: None },
    // 11: MULTI BELL
    Shape { loudness: 0.38, tilt: 0.89, even: -10.8, between: -36.3, slope: 12.0, humps: &[Hump { height: &[-5.5], width: 0.16, centre: &[3.22, 3.18, 3.55, 3.78, 2.7] }, Hump { height: &[-20.3], width: 0.47, centre: &[1.82, 1.37, 4.53, 4.47, 4.57] }], cut: &[4.6, 4.57, 3.78, 4.82, 5.04, 5.09, 4.93, 4.31, 4.36], level: &[-3.9, -7.1, -10.7, -10.0, -6.5, -6.1, -7.1, -4.9, -3.2], grain: Grain { depth: 1.29, places: 4, blend: true, apart: false, seed: 30 }, phase: Phase::Spread, beat: None, sweep: None },
    // 12: REZ LOOPS-2
    Shape { loudness: 0.58, tilt: 1.0, even: 0.0, between: 0.0, slope: 1.0, humps: &[Hump { height: &[0.0], width: 1.0, centre: &[0.0] }], cut: &[0.0], level: &[0.0], grain: Grain { depth: 0.0, places: 1, blend: false, apart: false, seed: 0 }, phase: Phase::Aligned, beat: None, sweep: Some(Sweep { top: &[4.98, 4.83, 4.22, 4.02, 3.68, 2.74, 1.7], low: &[-1.33, -1.09, -2.16, -2.96, -3.0], at: &[-0.2, -0.19, -0.24, -0.08, 0.35], fall: &[0.29, 0.27, 0.27, 0.28, 0.23], cross: &[0.38, 0.24, 0.46, 0.35, 0.6], back: &[6.12, 2.89, 2.13, -0.83, 1.51], up: 0.1, second: -0.01, lift: 0.35, rise: 0.12 }) },
    // 13: FAT SQUAREZ
    Shape { loudness: 0.43, tilt: 0.88, even: -60.0, between: 20.0, slope: 8.48, humps: &[Hump { height: &[6.3], width: 0.25, centre: &[-0.31, 1.65, 2.56, 3.59, 4.45] }], cut: &[1.29, 1.82, 2.27, 2.79, 3.31, 3.82, 4.54, 4.48, 7.14], level: &[-26.8, -30.3, -32.2, -33.5, -35.9, -37.7, -40.9, -42.1, -46.6], grain: Grain { depth: 0.11, places: 32, blend: true, apart: false, seed: 876 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 14: SAW REZ SWEEP
    Shape { loudness: 0.33, tilt: 0.61, even: 0.0, between: -32.2, slope: 5.36, humps: &[Hump { height: &[-3.3], width: 0.17, centre: &[-0.29, 3.69, 2.81, 2.48, 2.5] }, Hump { height: &[-22.8], width: 0.72, centre: &[6.01, 3.31, 2.93, 0.48, -0.51] }], cut: &[5.39, 4.86, 4.11, 2.93, 2.97, 2.9, 2.91, 2.81, 2.63], level: &[-11.5, -10.0, -9.1, -7.0, -6.3, -5.7, -6.0, -5.8, -6.8], grain: Grain { depth: 0.15, places: 8, blend: false, apart: false, seed: 366 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 15: TRANS BOY
    Shape { loudness: 0.27, tilt: 0.31, even: -0.2, between: -1.5, slope: 10.67, humps: &[Hump { height: &[5.3], width: 0.2, centre: &[0.22, 1.61, 2.73, 3.61, 4.33] }, Hump { height: &[0.5], width: 0.14, centre: &[1.29, 1.52, 2.39, 3.64, 4.3] }], cut: &[1.11, 1.67, 2.01, 2.64, 3.28, 3.33, 2.94, 4.48, 4.38], level: &[-4.3, -11.4, -14.4, -16.7, -18.9, -22.3, -24.5, -27.1, -28.3], grain: Grain { depth: 0.61, places: 8, blend: true, apart: false, seed: 676 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 16: QUITE ODD
    Shape { loudness: 0.35, tilt: 0.84, even: -50.6, between: 14.9, slope: 6.16, humps: &[Hump { height: &[-16.5], width: 0.24, centre: &[5.61, 5.91, 4.43, 3.67, 3.34] }, Hump { height: &[-29.7], width: 0.5, centre: &[6.43, 6.31, 4.12, 3.5, 3.19] }], cut: &[5.24, 5.1, 5.67, 3.91, 4.76, 4.5, 4.05, 3.84, 3.49], level: &[-5.2, -6.1, -6.4, -2.8, -5.7, -6.6, -4.7, -5.3, -2.9], grain: Grain { depth: 0.47, places: 32, blend: true, apart: false, seed: 569 }, phase: Phase::Random, beat: None, sweep: None },
    // 17: STEPS REZ
    Shape { loudness: 0.22, tilt: 0.59, even: -0.3, between: 18.8, slope: 3.83, humps: &[Hump { height: &[-5.0], width: 0.18, centre: &[5.73, 5.19, 4.96, 4.6, 4.22, 3.93, 3.8, 3.67, 3.54, 3.56, 3.3] }, Hump { height: &[-26.0], width: 0.21, centre: &[6.1, 5.79, 5.45, 4.14, 5.31, 3.94, 1.23, 1.62, 1.54, 1.64, 1.54] }], cut: &[5.38, 4.68, 5.02, 4.82, 4.26, 4.15, 3.94, 3.76, 3.75, 3.55, 2.84], level: &[-10.9, -8.7, -9.0, -8.5, -7.4, -6.6, -6.1, -5.6, -5.3, -5.2, -4.5], grain: Grain { depth: 0.64, places: 1, blend: true, apart: false, seed: 274 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 18: REZ SWEEP
    Shape { loudness: 0.53, tilt: 1.19, even: -1.4, between: 9.8, slope: 12.0, humps: &[Hump { height: &[-30.7], width: 1.29, centre: &[2.38, 3.55, 3.2, 3.03, 2.89] }, Hump { height: &[-41.9], width: 0.73, centre: &[6.27, 4.87, 3.37, 2.26, 2.13] }], cut: &[6.01, 7.39, 6.19, 4.27, 3.25, 3.44, 3.35, 3.44, 3.27], level: &[-1.8, -2.5, -2.6, -2.1, -1.6, -1.7, -1.9, -1.6, -1.8], grain: Grain { depth: 0.1, places: 1, blend: true, apart: false, seed: 970 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 19: TINE XWAVE
    Shape { loudness: 0.33, tilt: -0.61, even: 2.8, between: -4.0, slope: 3.76, humps: &[Hump { height: &[10.1], width: 1.21, centre: &[1.38, -1.18, -0.06, -9.14, 0.47] }, Hump { height: &[0.6], width: 0.05, centre: &[6.41, 9.91, 4.17, 8.38, 0.78] }], cut: &[1.06, 4.05, 4.45, 5.96, 2.15, 1.62, 5.79, 0.79, -0.91], level: &[-3.2, 2.6, 11.9, -0.1, -22.1, 23.1, 4.8, 3.3, 22.0], grain: Grain { depth: 0.43, places: 1, blend: false, apart: false, seed: 415 }, phase: Phase::Spread, beat: None, sweep: None },
    // 20: REZ POP ATAKS
    Shape { loudness: 0.58, tilt: 1.0, even: 0.0, between: 0.0, slope: 1.0, humps: &[Hump { height: &[0.0], width: 1.0, centre: &[0.0] }], cut: &[0.0], level: &[0.0], grain: Grain { depth: 0.0, places: 1, blend: false, apart: false, seed: 0 }, phase: Phase::Aligned, beat: None, sweep: Some(Sweep { top: &[4.98, 4.83, 4.22, 4.02, 3.68, 2.74, 1.7], low: &[-1.33, -1.09, -2.16, -2.96, -3.0], at: &[-0.2, -0.19, -0.24, -0.08, 0.35], fall: &[0.29, 0.27, 0.27, 0.28, 0.23], cross: &[0.38, 0.24, 0.46, 0.35, 0.6], back: &[6.12, 2.89, 2.13, -0.83, 1.51], up: 0.1, second: -0.01, lift: 0.35, rise: 0.12 }) },
    // 21: VOWELS
    Shape { loudness: 0.29, tilt: -0.61, even: 3.3, between: 1.2, slope: 4.04, humps: &[Hump { height: &[-19.3], width: 1.09, centre: &[3.15, 2.89, 2.44, 2.42, 3.12] }], cut: &[1.43, 0.65, -0.04, 0.95, 0.67, 0.56, 0.03, -0.58, 0.34], level: &[-12.1, -7.9, -5.4, -8.4, -11.6, -12.9, -7.8, -11.4, -14.1], grain: Grain { depth: 0.25, places: 32, blend: true, apart: false, seed: 445 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 22: SYLLABLES
    Shape { loudness: 0.23, tilt: 0.04, even: 6.6, between: 3.0, slope: 5.71, humps: &[Hump { height: &[-19.2], width: 1.5, centre: &[4.97, 4.08, 2.56, 3.12, -0.13] }, Hump { height: &[-18.8], width: 1.14, centre: &[1.91, 6.35, 5.11, 4.9, 2.75] }], cut: &[3.57, 0.13, 1.21, 0.75, 0.91, -0.5, 2.59, 0.73, 0.91], level: &[-20.9, -14.0, -11.1, -11.7, -9.4, -11.5, -19.0, -9.6, -10.2], grain: Grain { depth: 0.46, places: 119, blend: true, apart: false, seed: 693 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 23: VODER-X
    Shape { loudness: 0.42, tilt: 0.14, even: -1.3, between: -47.7, slope: 2.62, humps: &[Hump { height: &[12.2], width: 0.38, centre: &[0.31, -0.14, 1.7, 1.21, 1.19] }, Hump { height: &[-7.5], width: 0.27, centre: &[1.18, 3.3, 3.21, 2.05, 2.06] }], cut: &[1.07, 0.97, 0.96, 1.2, 2.66, 2.61, 1.0, 0.86, 2.1], level: &[-9.0, -19.0, -15.0, -15.3, -20.8, -22.6, -15.6, -17.0, -24.3], grain: Grain { depth: 0.18, places: 16, blend: false, apart: false, seed: 68 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 24: TRANSWAVE AA
    Shape { loudness: 0.23, tilt: 0.28, even: -3.4, between: 1.2, slope: 4.93, humps: &[Hump { height: &[-16.2], width: 0.27, centre: &[3.22, 4.29, 3.44, 5.03, 4.25] }], cut: &[0.7, 2.59, 4.0, 1.0, 1.26, 2.99, 2.22, 1.15, 1.89], level: &[3.4, 8.4, -15.4, 3.6, -12.9, -5.9, 16.9, 23.1, 5.7], grain: Grain { depth: 1.24, places: 1, blend: true, apart: false, seed: 8 }, phase: Phase::Spread, beat: None, sweep: None },
    // 25: TRANSWAVE AH
    Shape { loudness: 0.23, tilt: 0.41, even: -60.0, between: -2.3, slope: 12.0, humps: &[Hump { height: &[-36.9], width: 1.44, centre: &[0.26, 4.83, 3.04, 5.17, 3.73] }, Hump { height: &[-3.0], width: 0.11, centre: &[5.07, -0.14, 2.19, 5.2, -1.39] }], cut: &[1.45, 0.88, 1.8, 3.83, 2.13, 2.22, 2.1, 1.01, 2.07], level: &[5.0, 0.9, 4.9, -18.8, -10.2, 5.8, 9.0, -0.2, 1.3], grain: Grain { depth: 2.2, places: 1, blend: true, apart: false, seed: 871 }, phase: Phase::Spread, beat: None, sweep: None },
    // 26: TRANSWAVE EE
    Shape { loudness: 0.27, tilt: -0.19, even: -56.7, between: -6.3, slope: 12.0, humps: &[Hump { height: &[-22.0], width: 0.16, centre: &[5.11, 7.42, 3.24, 2.37, 4.33] }], cut: &[4.27, 4.0, 4.56, 6.06, 0.24, 4.28, 7.69, 4.2, 5.71], level: &[9.0, 36.1, -4.9, 10.3, 1.4, 20.3, -4.9, 3.5, 15.3], grain: Grain { depth: 5.31, places: 1, blend: true, apart: false, seed: 948 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 27: TRANSWAVE OO
    Shape { loudness: 0.24, tilt: -1.0, even: -60.0, between: 12.3, slope: 3.13, humps: &[Hump { height: &[-18.7], width: 0.25, centre: &[0.36, 4.4, 1.87, 3.22, 3.05] }, Hump { height: &[-7.3], width: 0.18, centre: &[-1.74, 3.87, 1.01, 3.89, 2.06] }], cut: &[-0.37, -1.55, 2.5, -2.89, -0.23, 0.76, -1.52, 0.79, -1.91], level: &[-52.9, -50.2, -17.7, -67.1, -15.7, -55.5, -40.3, -36.0, -27.8], grain: Grain { depth: 1.2, places: 1, blend: true, apart: false, seed: 455 }, phase: Phase::Spread, beat: None, sweep: None },
    // 28: HARMONIX
    Shape { loudness: 0.43, tilt: 3.11, even: 0.0, between: 10.6, slope: 11.99, humps: &[Hump { height: &[-2.0], width: 0.21, centre: &[3.93, 1.88, 3.03, 2.07, 2.38, 1.55, 2.55, 0.33, 3.02, 1.08] }], cut: &[5.85, 1.25, -0.25, 1.06, 0.04, -0.02, 1.38, -0.55, 0.53, -0.27], level: &[-16.4, 0.6, -6.9, -2.5, -6.2, -2.2, -7.8, 3.0, -10.2, 3.3], grain: Grain { depth: 0.48, places: 10, blend: true, apart: false, seed: 609 }, phase: Phase::Random, beat: None, sweep: None },
    // 29: BASS REZ 2
    Shape { loudness: 0.2, tilt: 0.29, even: 0.1, between: -0.1, slope: 12.0, humps: &[Hump { height: &[-32.1], width: 1.12, centre: &[3.3, 3.67, 2.92, 3.15, 3.23, 2.77, 2.98, 3.02, 2.9, 2.63, 2.46, 2.59, 2.73, 2.7, 2.36, 2.42, 2.41, 2.43, 1.99] }], cut: &[4.01, 3.06, 3.78, 3.11, 3.02, 2.91, 2.77, 2.61, 2.5, 2.38, 2.27, 2.15, 2.05, 1.92, 1.94, 1.97, 1.8, 1.8, 1.91], level: &[-11.8, -10.2, -10.5, -10.1, -9.8, -10.1, -10.2, -9.7, -8.9, -8.7, -9.1, -9.7, -9.7, -9.1, -9.4, -9.7, -10.3, -9.3, -12.3], grain: Grain { depth: 0.13, places: 9, blend: true, apart: false, seed: 240 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 30: CYBORG
    Shape { loudness: 0.29, tilt: -1.0, even: 3.5, between: 1.5, slope: 3.66, humps: &[Hump { height: &[12.6], width: 0.23, centre: &[-2.24, 1.59, 2.52, 3.15, 3.68] }, Hump { height: &[-13.9], width: 0.12, centre: &[2.95, 3.98, 3.56, 3.91, 11.0] }], cut: &[-0.52, 0.34, 1.38, 1.19, 1.76, 1.62, 1.72, 2.1, 1.94], level: &[-0.3, -11.3, -24.0, -24.8, -27.6, -29.9, -32.6, -35.9, -39.6], grain: Grain { depth: 1.94, places: 8, blend: true, apart: false, seed: 864 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 31: TRANS E.PIANO
    Shape { loudness: 0.56, tilt: 1.05, even: -3.5, between: 18.3, slope: 12.0, humps: &[Hump { height: &[-36.6], width: 1.42, centre: &[2.96, 3.02, 3.06, 4.15, 3.92] }, Hump { height: &[3.2], width: 0.12, centre: &[0.17, 0.2, 0.71, 0.95, 1.2] }], cut: &[2.52, 2.28, 2.44, 2.62, 2.34, 2.59, 2.73, 2.74, 2.77], level: &[-2.8, -5.4, -4.3, -6.0, -3.3, -6.7, -8.4, -8.7, -4.1], grain: Grain { depth: 0.29, places: 8, blend: true, apart: false, seed: 312 }, phase: Phase::Spread, beat: None, sweep: None },
    // 32: FRANKENWAVE
    Shape { loudness: 0.41, tilt: 1.09, even: -1.3, between: -58.4, slope: 5.79, humps: &[Hump { height: &[-5.5], width: 0.1, centre: &[1.56, 0.71, 1.24, 0.66, 1.64, 1.47, 2.04, 1.98, 2.22, 3.49, 2.71, 3.04, 3.27, 1.27, 1.45, 0.71, -0.25, -0.09, 0.23] }, Hump { height: &[-25.5], width: 0.31, centre: &[3.33, 3.6, 3.67, 4.36, 4.78, 4.93, 5.59, 5.8, 6.01, 5.88, 7.04, 4.84, 5.04, 6.08, 7.32, 6.77, 5.23, 8.23, 9.63] }], cut: &[4.08, 4.02, 4.7, 4.96, 5.24, 5.56, 5.86, 6.3, 13.99, 4.03, 6.31, 8.56, 5.95, 4.73, 6.83, 6.09, 4.37, 8.15, 3.87], level: &[-1.3, -2.5, -4.1, -3.9, -2.4, -3.7, -3.5, -4.1, -4.2, -5.6, -5.7, -5.8, -5.1, -4.4, -3.5, -3.7, -3.8, -2.8, -8.9], grain: Grain { depth: 0.42, places: 9, blend: false, apart: false, seed: 175 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 33: TRANZGRUV 04
    Shape { loudness: 0.08, tilt: -1.0, even: -60.0, between: 0.4, slope: 3.05, humps: &[Hump { height: &[-1.7], width: 2.5, centre: &[1.6, -1.22, 0.01, -3.29, 9.91] }, Hump { height: &[9.3], width: 0.05, centre: &[3.97, 0.67, 1.42, 2.97, 1.78] }], cut: &[-16.89, 3.71, -6.44, 3.19, -8.51, 2.85, 1.27, 0.83, 2.97], level: &[-25.4, -33.0, -12.1, -36.0, -23.2, -23.7, -19.8, -27.1, -28.7], grain: Grain { depth: 0.85, places: 129, blend: false, apart: false, seed: 761 }, phase: Phase::Random, beat: Some(Beat { hits: 0b00110011010100010111001101010001, decay: 1.28, floor: -21.7, bright: 0.83 }), sweep: None },
    // 34: LIGHT YEARS
    Shape { loudness: 0.31, tilt: 0.15, even: -7.7, between: -5.4, slope: 3.16, humps: &[Hump { height: &[-12.5], width: 0.2, centre: &[2.62, 3.16, 2.93, 2.69, 2.48] }, Hump { height: &[-17.1], width: 0.12, centre: &[3.66, 3.75, 3.81, 3.95, 3.35] }], cut: &[2.63, 2.25, 0.04, 1.58, -0.9, 2.9, 3.45, -0.58, -0.15], level: &[-18.5, -14.9, -1.1, -7.5, 1.8, -24.4, -33.2, -4.4, -4.7], grain: Grain { depth: 1.18, places: 16, blend: true, apart: false, seed: 759 }, phase: Phase::Spread, beat: None, sweep: None },
    // 35: TRANZGRUV 05
    Shape { loudness: 0.05, tilt: -0.69, even: 5.9, between: 4.4, slope: 2.25, humps: &[Hump { height: &[-10.3], width: 0.76, centre: &[3.07, 3.1, 2.98, 3.29, -19.25] }, Hump { height: &[-15.2], width: 0.79, centre: &[2.01, 5.56, 5.5, 2.85, 3.0] }], cut: &[-2.26, 3.42, 2.14, -2.03, -0.72, -1.97, -1.52, 3.57, 24.01], level: &[-15.7, -37.1, -22.9, -6.9, -18.0, -4.3, 0.6, -37.3, -30.4], grain: Grain { depth: 2.95, places: 129, blend: true, apart: false, seed: 490 }, phase: Phase::Spread, beat: Some(Beat { hits: 0b00110011001100010001000101010010, decay: 1.74, floor: -26.1, bright: 0.25 }), sweep: None },
    // 36: RAT BREATH X
    Shape { loudness: 0.23, tilt: 0.91, even: -14.4, between: 0.1, slope: 8.01, humps: &[Hump { height: &[14.9], width: 0.14, centre: &[3.43, 4.89, -0.9, -0.47, -1.37] }, Hump { height: &[-3.8], width: 0.05, centre: &[5.96, 4.8, 3.44, 5.76, 3.1] }], cut: &[2.95, 3.86, 3.17, 3.4, 3.57, 5.5, 1.46, 3.28, 2.49], level: &[56.3, 54.2, 32.7, 39.4, -26.7, 19.0, 33.2, 49.3, 42.1], grain: Grain { depth: 0.58, places: 1, blend: false, apart: false, seed: 962 }, phase: Phase::Spread, beat: None, sweep: None },
    // 37: PULSEWAVEMOD
    Shape { loudness: 0.41, tilt: 0.93, even: 1.5, between: 0.4, slope: 12.0, humps: &[Hump { height: &[0.0], width: 0.46, centre: &[-1.31, 0.4, -0.57, 0.76, 1.82] }, Hump { height: &[-20.3], width: 0.05, centre: &[4.22, 4.3, 5.12, 5.21, 5.23] }], cut: &[5.3, 5.45, 5.44, 5.49, 5.43, 5.59, 5.62, 5.64, 5.78], level: &[-9.7, -9.8, -10.4, -10.8, -10.1, -11.4, -11.7, -12.5, -14.1], grain: Grain { depth: 0.5, places: 8, blend: true, apart: false, seed: 689 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 38: SAMPLE & HOLD
    Shape { loudness: 0.43, tilt: 1.09, even: -0.2, between: -18.5, slope: 12.0, humps: &[Hump { height: &[-20.5], width: 0.15, centre: &[1.4, 5.66, 5.91, 5.25, 3.24, 4.82, 6.02, 1.91, 5.88] }, Hump { height: &[-20.6], width: 0.09, centre: &[6.2, 5.66, 5.02, 5.26, 3.18, 3.5, 3.63, 3.17, 3.0] }], cut: &[5.98, 5.29, 5.33, 4.62, 8.11, 3.96, 5.55, 7.12, 1.18], level: &[-5.9, -1.7, -5.9, -1.6, -3.6, -0.9, -4.1, -2.4, -1.4], grain: Grain { depth: 0.42, places: 9, blend: false, apart: false, seed: 201 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 39: GREEN TRANCE
    Shape { loudness: 0.29, tilt: 0.51, even: 4.9, between: 4.0, slope: 12.0, humps: &[Hump { height: &[-13.3], width: 1.07, centre: &[1.63, 2.95, 3.07, 1.96, 2.93] }, Hump { height: &[-10.5], width: 0.12, centre: &[4.79, 4.3, 4.01, 3.66, 3.54] }], cut: &[1.43, 2.87, 2.95, 1.74, 0.95, 0.58, -0.14, 0.7, 0.63], level: &[-17.7, -15.9, -15.3, -11.8, -10.6, -18.1, -14.7, -12.7, -13.9], grain: Grain { depth: 0.45, places: 2, blend: false, apart: false, seed: 6 }, phase: Phase::Spread, beat: None, sweep: None },
    // 40: YELLOW TRANCE
    Shape { loudness: 0.34, tilt: -1.0, even: 4.9, between: -5.0, slope: 2.57, humps: &[Hump { height: &[7.8], width: 0.08, centre: &[2.02, 1.88, 2.62, 2.41, 2.41] }, Hump { height: &[-1.2], width: 0.22, centre: &[2.94, 2.95, 3.8, 3.91, 4.16] }], cut: &[0.49, 0.53, 0.81, 1.72, 1.27, 0.9, 1.17, 1.73, 2.48], level: &[-15.6, -13.8, -15.9, -28.6, -25.8, -20.9, -20.6, -26.7, -37.0], grain: Grain { depth: 5.37, places: 1, blend: true, apart: false, seed: 671 }, phase: Phase::Random, beat: None, sweep: None },
    // 41: COLOR WHEEL
    Shape { loudness: 0.33, tilt: 0.3, even: 1.4, between: -19.1, slope: 1.83, humps: &[Hump { height: &[22.5], width: 0.52, centre: &[1.14, 1.2, 1.15, 0.45, 0.56] }, Hump { height: &[-15.8], width: 0.63, centre: &[5.09, 5.01, 5.22, 5.35, 5.9] }], cut: &[15.05, 10.36, 4.68, 9.93, 4.63, 3.12, 4.4, 4.32, 4.51], level: &[-28.4, -25.8, -24.7, -27.4, -26.3, -19.5, -24.7, -24.9, -23.7], grain: Grain { depth: 0.49, places: 8, blend: true, apart: false, seed: 664 }, phase: Phase::Spread, beat: None, sweep: None },
    // 43: TRAN-REZ BASS
    Shape { loudness: 0.47, tilt: -0.86, even: 0.4, between: 0.6, slope: 7.95, humps: &[Hump { height: &[8.8], width: 1.13, centre: &[-1.77, -1.14, -0.79, -0.95, -1.36] }], cut: &[0.17, 0.39, 0.56, 0.76, 0.97, 1.22, 1.43, 1.64, 1.84], level: &[-8.6, -11.3, -13.5, -15.1, -16.7, -18.1, -19.3, -20.4, -21.8], grain: Grain { depth: 0.01, places: 16, blend: true, apart: false, seed: 894 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 44: ANA BS XWAVE
    Shape { loudness: 0.19, tilt: -1.0, even: 20.0, between: 11.7, slope: 2.82, humps: &[Hump { height: &[-13.5], width: 0.3, centre: &[6.08, 2.9, 2.42, 6.36, 1.35] }, Hump { height: &[-5.9], width: 0.06, centre: &[1.02, -1.76, 1.76, 0.73, 0.34] }], cut: &[3.47, 4.04, 4.31, -0.17, -0.32, 0.22, 3.63, 1.12, 1.0], level: &[-60.4, -28.8, -32.6, -34.1, -16.9, -39.0, -21.8, -43.9, 8.8], grain: Grain { depth: 0.56, places: 1, blend: true, apart: false, seed: 746 }, phase: Phase::Spread, beat: None, sweep: None },
    // 45: TRANZGRUV 09
    Shape { loudness: 0.15, tilt: 0.04, even: 0.4, between: -0.1, slope: 7.28, humps: &[Hump { height: &[12.4], width: 0.23, centre: &[3.39, 1.92, 2.06, 2.26, 2.19] }, Hump { height: &[16.5], width: 0.11, centre: &[2.41, 1.82, -0.47, 2.21, -0.25] }], cut: &[4.59, 4.57, 4.09, 4.67, 4.31, 4.48, 4.48, 4.31, 4.44], level: &[-24.0, -21.0, -27.6, -22.6, -29.4, -20.8, -23.2, -28.0, -23.9], grain: Grain { depth: 1.11, places: 32, blend: false, apart: false, seed: 92 }, phase: Phase::Aligned, beat: Some(Beat { hits: 0b01100111110011100010001000010110, decay: 0.63, floor: -15.3, bright: -0.15 }), sweep: None },
    // 46: TRANZGRUV 10
    Shape { loudness: 0.1, tilt: 0.75, even: -5.2, between: -7.2, slope: 1.0, humps: &[Hump { height: &[-21.7], width: 1.13, centre: &[4.6, 4.65, 4.3, 4.72, 4.23] }, Hump { height: &[-21.7], width: 0.06, centre: &[3.36, 5.26, 4.91, 3.83, 7.25] }], cut: &[1.96, 1.09, 0.28, 4.13, -0.73, 5.41, 6.65, -0.48, 13.51], level: &[2.5, -7.5, -3.1, -11.9, -6.4, -15.4, -10.7, -2.8, -23.5], grain: Grain { depth: 1.94, places: 119, blend: true, apart: false, seed: 452 }, phase: Phase::Aligned, beat: Some(Beat { hits: 0b10000010000000110000001100000000, decay: 0.37, floor: -13.0, bright: 0.07 }), sweep: None },
    // 47: STEPS
    Shape { loudness: 0.43, tilt: 0.78, even: -14.3, between: -58.0, slope: 11.56, humps: &[Hump { height: &[-20.5], width: 0.87, centre: &[3.42, 2.73, 3.46, 3.17, 5.35, 3.35, 4.0, 3.72, 4.71, 4.91, 3.89, 3.52, 2.96, 2.67] }, Hump { height: &[7.9], width: 0.15, centre: &[0.53, 2.25, -0.09, 2.37, -0.02, -0.49, 1.88, 1.1, 0.97, 1.02, 0.99, 0.96, 1.18, -1.42] }], cut: &[0.52, -0.46, 0.46, -1.26, 3.2, 5.46, 0.6, 0.31, 1.14, 2.44, -0.56, 0.34, 0.42, 1.62], level: &[-2.6, 8.7, 1.4, 5.7, -6.4, -12.1, -2.9, -2.3, -7.0, -7.0, -2.0, -1.6, 2.5, 2.1], grain: Grain { depth: 0.4, places: 7, blend: false, apart: false, seed: 518 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 48: CLAVINEX
    Shape { loudness: 0.27, tilt: 0.52, even: -1.6, between: -60.0, slope: 12.0, humps: &[Hump { height: &[-11.1], width: 0.95, centre: &[4.01, 4.55, 4.81, 3.54, 4.16, 4.37, 4.14, 3.69, 3.81, 3.98, 3.66, 3.44, 4.08, 3.44, 4.05, 3.84, 3.83, 3.81] }, Hump { height: &[-9.9], width: 0.07, centre: &[5.46, 3.09, 1.29, 5.47, 5.23, 5.28, 5.78, 4.96, 7.09, 2.45, 4.25, 3.35, 4.15, 5.35, 3.21, 3.15, 2.18, 2.95] }], cut: &[0.16, 5.73, 3.65, 1.33, 2.37, 4.57, 6.0, 2.85, 2.85, 2.6, 5.49, 3.3, 2.49, 2.88, 2.03, 2.89, 2.53, 1.75], level: &[-2.9, -18.5, -12.6, -6.6, -9.4, -15.3, -18.5, -9.3, -7.4, -7.9, -15.9, -8.4, -9.4, -8.0, -8.0, -9.1, -8.6, -0.6], grain: Grain { depth: 0.29, places: 9, blend: false, apart: false, seed: 297 }, phase: Phase::Random, beat: None, sweep: None },
    // 49: TRANZGRUV 02
    Shape { loudness: 0.15, tilt: 0.79, even: 5.2, between: -0.5, slope: 1.37, humps: &[Hump { height: &[-36.9], width: 1.61, centre: &[4.0, 3.41, 4.22, 3.85, 3.65] }, Hump { height: &[-24.2], width: 0.25, centre: &[5.48, 3.13, 1.94, 0.73, 1.0] }], cut: &[2.96, 4.44, -1.19, -0.54, -0.05, -2.08, -0.87, -3.2, -2.06], level: &[-17.1, -25.2, -14.9, -15.7, -16.6, -8.1, -10.8, -1.5, -11.8], grain: Grain { depth: 0.33, places: 4, blend: false, apart: false, seed: 984 }, phase: Phase::Aligned, beat: Some(Beat { hits: 0b11010101000111001001010101000111, decay: 0.29, floor: -7.5, bright: -0.21 }), sweep: None },
    // 50: U B RANDOM
    Shape { loudness: 0.33, tilt: 0.7, even: 7.5, between: 4.2, slope: 3.47, humps: &[Hump { height: &[-24.8], width: 0.83, centre: &[3.19, 2.6, 2.22, 3.18, -0.33] }, Hump { height: &[-7.9], width: 0.06, centre: &[2.6, 2.43, 2.7, 3.08, -0.08] }], cut: &[1.88, 0.02, 0.53, -1.18, -2.26, -0.45, 3.7, 2.92, 2.85], level: &[-18.7, -11.3, -11.6, -13.2, -9.3, -10.6, -25.8, -20.1, -15.8], grain: Grain { depth: 2.29, places: 8, blend: true, apart: false, seed: 181 }, phase: Phase::Spread, beat: None, sweep: None },
    // 51: STEP UP
    Shape { loudness: 0.46, tilt: 2.74, even: 1.3, between: -60.0, slope: 12.0, humps: &[Hump { height: &[-2.9], width: 0.19, centre: &[0.6, 1.63, 2.27, 2.77, 2.95] }, Hump { height: &[-25.2], width: 0.1, centre: &[1.16, -0.16, 3.62, 2.14, 2.41] }], cut: &[0.86, 3.36, 0.05, 0.86, -0.1, 0.81, 0.85, -0.27, 2.82], level: &[-3.2, -2.5, -1.5, -3.9, -4.1, -6.3, -6.9, -6.1, -8.4], grain: Grain { depth: 0.17, places: 8, blend: false, apart: false, seed: 591 }, phase: Phase::Spread, beat: None, sweep: None },
    // 52: REZ SQUARE
    Shape { loudness: 0.33, tilt: 0.46, even: -17.1, between: -45.8, slope: 4.81, humps: &[Hump { height: &[-1.5], width: 0.17, centre: &[5.36, 3.29, 2.24, 1.53, 1.36] }], cut: &[4.64, 4.14, 3.67, 2.96, 2.59, 2.11, 1.89, 1.85, 1.64], level: &[-11.4, -9.3, -7.6, -5.9, -5.0, -2.3, -5.6, -3.9, -1.7], grain: Grain { depth: 0.01, places: 128, blend: false, apart: false, seed: 409 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 53: GET EVEN
    Shape { loudness: 0.39, tilt: 2.52, even: 20.0, between: 13.7, slope: 11.59, humps: &[Hump { height: &[-33.8], width: 1.93, centre: &[3.08, 3.36, 2.23, 1.66, 1.08] }], cut: &[0.8, 0.76, 0.76, 0.41, 1.05, 0.93, 0.85, 0.81, 0.65], level: &[-6.9, -7.1, -6.3, -6.3, -6.5, -5.4, -5.0, -3.7, -3.0], grain: Grain { depth: 0.77, places: 32, blend: true, apart: false, seed: 63 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 54: POLYMOD SWEEP
    Shape { loudness: 0.25, tilt: 0.65, even: -1.2, between: -2.3, slope: 1.81, humps: &[Hump { height: &[-19.3], width: 0.67, centre: &[5.75, 5.39, 4.22, 3.59, 3.18] }, Hump { height: &[-21.3], width: 0.09, centre: &[8.1, 6.8, 3.19, 4.1, -10.59] }], cut: &[4.58, 3.78, 3.07, 2.6, 1.78, 1.6, 1.79, 1.39, 1.93], level: &[-8.2, -7.9, -6.3, -4.0, -2.4, -2.3, -2.6, -1.9, -3.3], grain: Grain { depth: 0.65, places: 16, blend: true, apart: false, seed: 802 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 55: ANALOG PAD X
    Shape { loudness: 0.57, tilt: 1.01, even: -1.6, between: -30.3, slope: 10.24, humps: &[Hump { height: &[-17.4], width: 1.3, centre: &[1.27, 1.32, 1.27, 1.58, 1.85] }], cut: &[0.73, -0.06, 0.81, 0.85, 1.36, 1.54, 0.62, 3.07, 1.61], level: &[-3.1, -0.3, -1.1, -3.9, -1.4, -5.1, -1.0, -8.8, -8.3], grain: Grain { depth: 0.38, places: 8, blend: true, apart: false, seed: 410 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 56: ORGAN XWAVE
    Shape { loudness: 0.49, tilt: -1.0, even: -7.8, between: 14.4, slope: 12.0, humps: &[Hump { height: &[-7.3], width: 0.16, centre: &[1.62, 1.33, 1.43, 1.67, 0.96] }], cut: &[0.46, 0.37, 0.37, 0.66, 0.87, 1.34, 1.38, 1.43, 1.45], level: &[-1.6, -1.5, -0.2, -1.3, -5.3, -11.3, -10.6, -8.6, -8.2], grain: Grain { depth: 0.05, places: 8, blend: false, apart: false, seed: 556 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 57: TRI SWEEP
    Shape { loudness: 0.51, tilt: 0.79, even: -41.4, between: -45.6, slope: 3.05, humps: &[Hump { height: &[-17.0], width: 1.04, centre: &[1.55, 2.33, 2.77, 2.87, 2.81] }, Hump { height: &[-9.9], width: 0.25, centre: &[-0.19, 0.82, 1.31, 1.58, 1.67] }], cut: &[0.23, 0.59, 1.21, 1.71, 2.29, 2.86, 3.27, 3.61, 3.67], level: &[-2.9, -2.0, -3.7, -5.2, -6.9, -8.3, -9.1, -9.7, -8.5], grain: Grain { depth: 0.11, places: 1, blend: false, apart: false, seed: 316 }, phase: Phase::Random, beat: None, sweep: None },
    // 58: BRAINIAC
    Shape { loudness: 0.27, tilt: 0.1, even: 16.1, between: -4.3, slope: 12.0, humps: &[Hump { height: &[25.0], width: 0.05, centre: &[1.49, 2.29, -0.62, 1.97, 1.61, 0.93, 1.56, 1.66, 3.44, 2.22, 1.39, 1.67, 1.99, 1.48, 1.66, 1.89, 3.46, 1.7] }, Hump { height: &[12.5], width: 0.48, centre: &[2.77, 2.14, 2.49, 1.25, 4.83, 5.49, 3.27, 4.95, 4.72, 2.39, 5.16, 4.78, 1.42, 4.27, 3.01, 4.31, 5.67, 4.5] }], cut: &[4.3, 3.61, 5.35, 2.5, 1.77, 6.33, 3.15, 1.42, 5.18, 7.42, 3.39, 3.88, 5.03, 3.73, 4.89, 2.43, 8.83, 3.2], level: &[-25.3, -29.2, -27.3, -25.8, -27.1, -28.0, -31.7, -27.5, -45.6, -29.6, -24.0, -26.2, -27.1, -33.3, -27.4, -32.9, -23.0, -21.0], grain: Grain { depth: 7.28, places: 18, blend: false, apart: false, seed: 610 }, phase: Phase::Spread, beat: None, sweep: None },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(cycles: f32, len: usize) -> Frame {
        Frame {
            cycles,
            len,
            highest: len * 2 / 5,
            higher: 0.0,
            burst: false,
        }
    }

    #[test]
    fn a_voice_keeps_its_resonance_at_other_pitches() {
        let vowels = Shape::of(21).unwrap();
        let mut high = frame(1.0, 200);
        high.higher = 1.0;
        let place = vowels.place(0.5);
        let low = vowels.body(2.0, &place, &[]);
        assert!((vowels.body(1.0 + high.higher, &place, &[]) - low).abs() < 1e-6);
        assert!(vowels.frame(0.5, &high) != vowels.frame(0.5, &frame(1.0, 200)));
    }

    #[test]
    fn every_shape_makes_a_sound_that_loops() {
        for shape in &SHAPES {
            for u in [0.01, 0.5, 0.99] {
                let x = shape.frame(u, &frame(2.0, 200));
                let power = x.iter().map(|x| x * x).sum::<f32>();
                assert!(power.is_finite() && power > 0.0);
            }
        }
        assert!(Shape::of(3).is_none() && Shape::of(42).is_none() && Shape::of(59).is_none());
    }

    #[test]
    fn a_sweep_steps_down_from_frame_to_frame() {
        let sweep = Shape::of(12).and_then(|s| s.sweep.as_ref()).unwrap();
        let crossings = |u| {
            let x = sweep.frame(u, 21.0, 3520);
            let step = x
                .windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0, f32::max);
            assert!((x[0] - x[3519]).abs() <= 1.1 * step, "loops at {u}");
            x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count()
        };
        let counts = [0.05, 0.3, 0.6, 0.95].map(crossings);
        assert!(counts.is_sorted_by(|a, b| a > b), "{counts:?}");
    }

    #[test]
    fn a_grain_jumps_or_blends() {
        let shape = |blend| Shape {
            loudness: 0.2,
            tilt: 1.0,
            even: 0.0,
            between: -60.0,
            slope: 1.0,
            humps: &[],
            cut: &[5.0],
            level: &[0.0],
            grain: Grain {
                depth: 2.0,
                places: 2,
                blend,
                apart: false,
                seed: 1,
            },
            phase: Phase::Aligned,
            beat: None,
            sweep: None,
        };
        let same = |s: &Shape| s.frame(0.1, &frame(1.0, 100)) == s.frame(0.4, &frame(1.0, 100));
        assert!(same(&shape(false)) && !same(&shape(true)));
    }
}
