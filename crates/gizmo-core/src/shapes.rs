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
    /// Each partial with a sign of its own. The real waves are sums of sines
    /// with signs too, not with free phases.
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
                Phase::Random => {
                    let set = if grain.blend { 0 } else { at as usize };
                    usize::from(hash(first + set, n + 4096) < 0.5) * len / 2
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
    Shape { loudness: 0.16, tilt: 0.88, even: -60.0, between: 2.1, slope: 12.0, humps: &[Hump { height: &[38.2], width: 0.669, centre: &[-2.0, -2.07, -2.02, -2.03, -2.1, -1.93, -1.95, -2.02, -2.14, -2.03, -2.05, -2.08, -2.05, -2.07, -2.0, -1.91, -1.97] }, Hump { height: &[-9.9], width: 1.08, centre: &[-0.74, -0.12, 1.79, 0.7, 0.07, 2.48, -1.41, 2.26, 0.15, 1.39, -22.89, -1.78, -20.6, 0.07, -0.19, 1.25, 2.0] }, Hump { height: &[26.5, 28.8, 8.0, 25.5, 25.0], width: 0.062, centre: &[0.454, 0.594, 0.54, 0.461, 0.541] }, Hump { height: &[25.6, 28.9, 24.1, 17.7, 8.4], width: 0.052, centre: &[0.608, 0.584, 0.494, 0.71, 0.698] }, Hump { height: &[28.3, 27.8, 14.1, 22.2, 16.3], width: 0.043, centre: &[0.613, 0.561, 0.835, 0.551, 0.7] }, Hump { height: &[4.7, 5.0, 4.3, 6.0, 6.1], width: 0.084, centre: &[0.393, 0.357, 0.431, 0.584, 0.55] }, Hump { height: &[11.0, 11.7, 5.8, 11.0, 18.6], width: 0.071, centre: &[1.499, 1.499, 1.445, 1.426, 1.405] }, Hump { height: &[-6.9, 1.0, 3.1, 4.5, -14.9], width: 0.03, centre: &[1.868, 1.993, 1.919, 1.952, 2.014] }, Hump { height: &[11.2, 9.5, 10.2, 5.4, 6.8], width: 0.033, centre: &[0.918, 0.935, 0.817, 0.944, 0.867] }, Hump { height: &[-41.1, -23.8, -22.6, -25.3, -23.5], width: 0.871, centre: &[2.21, 2.67, 2.68, 3.04, 2.54] }], cut: &[1.83, 0.56, 0.53, 0.77, -0.88, -0.18, 3.26, 2.68, 0.56, 3.17, 3.31, 2.9, 3.19, 3.1, 3.13, 3.84, -0.49], level: &[-37.2, -31.7, -33.2, -31.0, -29.8, -36.0, -35.2, -33.4, -30.7, -33.5, -33.8, -32.8, -33.7, -33.2, -35.2, -36.9, -34.8], grain: Grain { depth: 4.88, places: 1, blend: false, apart: false, seed: 508 }, phase: Phase::Random, beat: None, sweep: None },
    // 5: CHIME-X
    Shape { loudness: 0.43, tilt: 0.79, even: 6.7, between: -29.1, slope: 12.0, humps: &[Hump { height: &[20.7], width: 0.296, centre: &[-0.04, 0.04, 0.1, 0.47, 0.56, 1.07, 1.3, 1.37, 1.61, 1.53, 1.73, 1.84, 1.58, 1.65, 1.63, 1.53, 1.42] }, Hump { height: &[20.0], width: 0.05, centre: &[-0.407, -1.927, 1.232, -0.163, 1.374, -1.101, -0.006, 0.762, 1.344, 1.594, 1.514, 0.562, 1.535, 2.659, 2.599, 2.554, 2.592] }, Hump { height: &[-53.1, -11.8, -16.0, -3.5, 1.4], width: 0.437, centre: &[3.99, 3.89, 3.94, 3.58, 4.84] }, Hump { height: &[-0.5, 23.6, 18.1, 39.5, 39.2], width: 0.17, centre: &[1.26, 1.45, 2.08, 1.49, 1.73] }, Hump { height: &[5.6, 8.0, -35.6, -3.1, 23.5], width: 0.06, centre: &[1.183, 0.996, 0.266, 3.83, 3.923] }, Hump { height: &[24.9, 24.0, 2.8, 20.9, 28.4], width: 0.039, centre: &[2.932, 2.867, 2.767, 2.756, 2.559] }, Hump { height: &[-54.4, -15.9, -2.3, 5.4, 9.1], width: 0.148, centre: &[4.99, 5.09, 5.04, 5.11, 5.16] }, Hump { height: &[16.0, -32.0, 6.5, -2.8, -17.0], width: 0.03, centre: &[3.062, 2.943, 4.183, 4.144, 2.407] }, Hump { height: &[-49.9, 2.4, -8.4, 27.9, 20.4], width: 0.05, centre: &[3.55, 3.635, 3.386, 3.331, 3.386] }], cut: &[-2.81, -1.26, 1.12, 0.18, 1.14, 0.85, 0.61, 2.17, 1.03, 0.83, 1.34, 6.09, 10.77, 13.57, 13.5, 15.67, 14.96], level: &[-17.0, -15.8, -20.3, -15.6, -23.5, -30.6, -26.7, -27.4, -34.2, -37.6, -30.7, -37.8, -44.8, -44.6, -40.1, -42.1, -44.8], grain: Grain { depth: 0.6, places: 16, blend: true, apart: false, seed: 89 }, phase: Phase::Random, beat: None, sweep: None },
    // 6: MIRROR-X
    Shape { loudness: 0.23, tilt: 0.04, even: 5.2, between: -0.5, slope: 12.0, humps: &[Hump { height: &[-23.7], width: 0.341, centre: &[4.14, 4.32, 3.66, 4.38, 2.96, 3.31, 3.82, 2.09, 2.64, 4.4, 2.81, 2.81, 3.58, 4.17, 4.27, 4.19, 4.46] }, Hump { height: &[-0.6], width: 0.05, centre: &[3.116, 1.881, 2.236, 3.374, 2.513, 2.647, 2.43, 1.811, 1.99, 3.408, 2.812, 2.041, 2.022, 2.106, 2.072, 1.43, 2.356] }, Hump { height: &[-12.7, -37.3, 24.7, -55.9, -26.0], width: 0.297, centre: &[1.92, 1.96, 2.13, 2.82, 2.42] }, Hump { height: &[6.8, 10.0, 10.1, -20.0, -5.9], width: 0.03, centre: &[2.456, 1.139, 1.548, 2.185, 2.195] }, Hump { height: &[2.1, 27.0, -18.9, -13.7, -5.5], width: 0.03, centre: &[-0.001, -0.004, 0.112, 0.225, 0.332] }, Hump { height: &[2.9, 6.0, -9.7, -15.2, 14.6], width: 0.03, centre: &[2.368, 2.596, 2.688, 2.792, 2.792] }, Hump { height: &[-15.1, 7.5, -11.3, -10.2, 28.3], width: 0.03, centre: &[1.33, 1.874, 2.121, 2.542, 2.554] }, Hump { height: &[-5.8, 3.5, -1.2, -4.2, 22.0], width: 0.03, centre: &[2.423, 2.483, 2.83, 2.756, 2.881] }, Hump { height: &[-4.6, 22.0, 1.9, -12.0, 30.0], width: 0.07, centre: &[-0.3, -0.036, 1.364, 0.205, 0.699] }], cut: &[-0.32, 3.41, 4.18, 3.7, -0.2, 1.46, 4.29, 3.88, 7.6, 1.98, -1.02, 0.04, 0.43, 0.2, -3.82, -2.2, -3.17], level: &[-15.9, -28.0, -34.8, -40.7, -14.0, -20.3, -39.4, -37.3, -51.7, -40.9, -2.0, -15.9, -18.6, -24.1, -36.9, -22.2, -45.1], grain: Grain { depth: 5.73, places: 16, blend: true, apart: false, seed: 537 }, phase: Phase::Random, beat: None, sweep: None },
    // 7: SPARKLERS
    Shape { loudness: 0.38, tilt: -1.0, even: -0.1, between: -3.7, slope: 1.76, humps: &[Hump { height: &[-5.1], width: 0.295, centre: &[3.39, 4.03, 2.69, 4.38, -0.06, -0.17, 3.81, 3.39, -7.06] }, Hump { height: &[8.0], width: 0.053, centre: &[1.335, 0.62, 1.7, -2.081, 1.078, 1.083, 2.381, 0.302, 0.624] }, Hump { height: &[26.4, 17.5, -61.4, -2.5, -20.8], width: 0.037, centre: &[0.959, 1.301, 1.472, 2.679, 2.597] }, Hump { height: &[3.2, 30.8, -4.2, -40.0, -39.1], width: 0.033, centre: &[2.234, 2.067, 2.234, 1.599, 4.303] }, Hump { height: &[38.0, -45.9, -33.6, -16.8, -18.4], width: 0.061, centre: &[1.052, 0.369, 0.378, 0.566, -0.205] }, Hump { height: &[-18.5, -19.9, -75.5, -8.1, -53.0], width: 0.378, centre: &[4.5, 4.16, 4.19, 4.53, 4.31] }, Hump { height: &[-17.4, -18.7, -32.9, 0.7, -13.6], width: 0.03, centre: &[1.207, 1.413, 3.138, 0.987, 0.955] }, Hump { height: &[1.7, -43.0, -46.1, 8.8, 6.9], width: 0.031, centre: &[4.096, 0.631, 3.881, 2.536, 1.47] }, Hump { height: &[-1.4, 1.0, -20.1, 20.4, 9.4], width: 0.03, centre: &[-0.807, -1.113, -1.06, -1.026, -0.942] }, Hump { height: &[-40.1, -8.7, -31.5, -30.1, -26.6], width: 0.05, centre: &[4.57, 4.909, 4.873, 4.878, 4.124] }, Hump { height: &[-37.5, 3.0, -25.3, -28.3, -12.3], width: 0.061, centre: &[2.588, 3.703, 3.237, 3.153, 2.746] }], cut: &[-1.5, -1.69, -4.57, -1.13, -3.97, -3.68, -1.47, -1.26, -6.87], level: &[-15.8, -15.5, -8.1, -15.8, 10.0, 5.4, -14.3, -13.2, 21.2], grain: Grain { depth: 1.88, places: 9, blend: true, apart: false, seed: 226 }, phase: Phase::Spread, beat: None, sweep: None },
    // 8: TUBULAR-X
    Shape { loudness: 0.29, tilt: -0.75, even: 9.1, between: -3.8, slope: 12.0, humps: &[Hump { height: &[5.4], width: 0.388, centre: &[5.09, 4.79, 4.99, 5.01, 4.99, 4.83, 4.88, 5.17] }, Hump { height: &[25.0], width: 0.05, centre: &[2.415, 3.325, 1.403, 1.991, 1.993, 2.009, 1.252, 1.885] }, Hump { height: &[14.4, 32.4, 33.7, 32.3, 39.7], width: 0.075, centre: &[2.001, 1.957, 2.043, 1.578, 1.639] }, Hump { height: &[0.3, -4.2, 8.5, 36.9, 39.3], width: 0.039, centre: &[1.309, 1.467, 1.612, 1.581, 1.591] }, Hump { height: &[9.3, 23.6, 14.5, 40.0, 39.2], width: 0.042, centre: &[1.63, 1.638, 1.578, 1.551, 1.606] }, Hump { height: &[23.1, 25.5, 35.0, 15.8, 20.3], width: 0.164, centre: &[3.33, 3.26, 3.01, 3.06, 2.99] }, Hump { height: &[33.9, 25.4, 39.8, 23.7, 39.9], width: 0.03, centre: &[2.685, 1.887, 2.279, 3.155, 1.911] }, Hump { height: &[21.4, 35.3, 40.0, 29.6, -6.2], width: 0.03, centre: &[3.373, 2.527, 2.482, 2.581, 4.272] }, Hump { height: &[28.8, 7.4, 1.2, 40.0, 40.0], width: 0.034, centre: &[1.481, 1.751, 1.417, 1.588, 1.59] }, Hump { height: &[28.0, 14.9, 19.7, 21.7, 19.9], width: 0.138, centre: &[4.32, 4.36, 4.42, 4.57, 4.66] }], cut: &[3.15, 3.04, 3.26, 2.58, 2.74, 3.15, 2.79, 3.09], level: &[-46.5, -47.0, -44.1, -44.3, -44.3, -44.4, -48.1, -42.9], grain: Grain { depth: 0.86, places: 4, blend: true, apart: false, seed: 12 }, phase: Phase::Random, beat: None, sweep: None },
    // 9: BELL XWAVE 3
    Shape { loudness: 0.42, tilt: 1.23, even: -12.7, between: -7.8, slope: 7.01, humps: &[Hump { height: &[-28.7], width: 0.325, centre: &[4.46, 4.43, 4.49, 4.46, 4.3, 4.49, 4.09, 4.27, 4.49, 4.68, 4.71, 4.56, 3.28, 4.59, 0.96, 2.66, 1.67] }, Hump { height: &[-4.3], width: 0.062, centre: &[1.667, 1.907, 1.715, 1.786, 1.888, 2.001, 2.024, 2.053, 2.319, 2.377, 1.009, 3.372, 3.373, 3.315, 3.334, 3.298, 3.58] }, Hump { height: &[-56.7, -23.4, 2.8, 40.0, 24.2], width: 0.075, centre: &[4.463, 2.449, 1.941, 1.831, 1.928] }, Hump { height: &[-34.1, -24.2, -48.6, -14.4, -0.2], width: 0.183, centre: &[2.4, 2.9, 3.16, 4.11, 4.24] }, Hump { height: &[-1.2, -16.6, 6.4, -19.6, 20.0], width: 0.062, centre: &[3.572, 3.52, 3.237, 3.442, 3.548] }, Hump { height: &[7.8, 8.8, 12.4, 3.7, -1.7], width: 0.031, centre: &[0.947, 1.169, 1.034, 0.933, 0.738] }, Hump { height: &[4.3, -16.2, 5.1, -8.6, -20.3], width: 0.03, centre: &[0.957, 1.172, 1.021, 0.936, 0.301] }, Hump { height: &[-29.6, -22.9, -21.9, -13.3, 14.1], width: 0.03, centre: &[3.428, 2.612, 3.697, 3.323, 3.309] }, Hump { height: &[-68.8, -17.9, -18.6, -42.7, -31.1], width: 0.15, centre: &[4.39, 4.31, 4.0, 2.92, 3.04] }, Hump { height: &[-60.0, -20.4, -6.3, -31.6, -11.6], width: 0.052, centre: &[4.461, 4.077, 4.224, 3.982, 3.209] }, Hump { height: &[-17.6, -22.9, -19.9, -24.1, -7.5], width: 0.071, centre: &[3.515, 3.064, 3.535, 3.552, 3.609] }], cut: &[0.43, 1.22, 0.14, -0.12, 0.19, 0.58, 2.04, 1.74, 1.16, 1.81, 1.92, 1.85, 1.58, 1.51, -0.08, 0.26, 0.96], level: &[-2.4, -4.1, 0.1, 2.4, -5.7, -3.2, -2.0, -1.2, -5.8, -6.9, -4.0, -0.7, -0.6, -4.6, -6.6, -10.2, -14.7], grain: Grain { depth: 0.54, places: 8, blend: true, apart: false, seed: 778 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 10: BELL XWAVE 4
    Shape { loudness: 0.43, tilt: -0.82, even: 20.0, between: 14.1, slope: 12.0, humps: &[Hump { height: &[15.3], width: 0.05, centre: &[1.002, 0.937, -0.577, 0.907, 1.034, 1.08, 1.026, 1.057, 1.036, 0.869, 2.383, -2.16, -2.495, -2.432, 0.783, -0.816, 1.975] }, Hump { height: &[25.0], width: 0.076, centre: &[1.805, 1.8, 1.83, 1.925, 1.982, 2.036, 1.926, 2.472, 2.504, 2.495, 2.503, 2.498, 2.491, 2.517, 1.739, 1.774, 1.599] }, Hump { height: &[12.4, 28.0, 24.0, 40.0, 40.0], width: 0.03, centre: &[1.942, 2.038, 1.849, 1.792, 1.822] }, Hump { height: &[27.4, 26.9, 5.8, 34.4, 24.6], width: 0.046, centre: &[2.891, 2.635, 3.326, 3.427, 3.373] }, Hump { height: &[25.5, 20.8, 27.0, 20.3, -10.8], width: 0.121, centre: &[2.37, 2.67, 2.45, 2.47, 2.29] }, Hump { height: &[29.1, 36.6, 33.3, 40.0, 38.6], width: 0.08, centre: &[0.953, 1.062, 1.053, 1.036, 0.942] }, Hump { height: &[15.2, 21.8, 14.3, 11.6, -2.6], width: 0.047, centre: &[3.603, 3.629, 3.679, 3.668, 3.724] }], cut: &[3.24, 3.23, 3.24, 3.19, 3.24, 3.3, 3.34, 3.28, 3.15, 3.06, 3.04, 3.02, 3.05, 3.02, 2.82, -0.5, -6.02], level: &[-54.5, -56.2, -57.7, -60.1, -60.6, -58.5, -58.7, -57.6, -57.8, -57.6, -58.6, -60.1, -63.4, -64.2, -63.7, -61.8, -57.2], grain: Grain { depth: 0.46, places: 4, blend: false, apart: false, seed: 667 }, phase: Phase::Spread, beat: None, sweep: None },
    // 11: MULTI BELL
    Shape { loudness: 0.38, tilt: 1.1, even: -13.4, between: -34.9, slope: 4.84, humps: &[Hump { height: &[-14.1], width: 0.174, centre: &[3.82, 3.81, 3.77, 3.71, 3.33, 3.55, 3.58, 3.57, 3.49, 3.52, 3.55, 3.54, 3.56, 3.49, 3.35, 3.11, 3.1] }, Hump { height: &[-18.8], width: 0.305, centre: &[-0.13, 1.63, 1.56, 1.71, 0.09, -0.13, 4.47, 4.4, 4.42, 4.41, 4.27, 4.27, 4.22, 4.18, 4.11, 3.69, 3.76] }, Hump { height: &[-46.7, -25.7, -6.6, -6.7, -1.3], width: 0.061, centre: &[4.947, 4.883, 4.894, 4.92, 4.926] }, Hump { height: &[8.8, 6.8, -9.8, -30.7, -6.9], width: 0.086, centre: &[3.278, 3.229, 3.143, 2.941, 3.02] }, Hump { height: &[28.0, -11.2, 1.8, -0.5, 5.7], width: 0.196, centre: &[1.92, 1.94, 0.88, 1.17, 0.92] }, Hump { height: &[-41.0, -17.9, -21.5, -7.5, 11.8], width: 0.059, centre: &[2.995, 2.892, 2.828, 2.966, 2.997] }, Hump { height: &[-6.4, -24.2, -10.0, -17.3, -11.0], width: 0.119, centre: &[4.45, 4.36, 4.13, 4.33, 4.42] }, Hump { height: &[-10.6, -19.2, -22.3, -8.8, 6.0], width: 0.073, centre: &[2.577, 2.632, 2.699, 2.836, 2.944] }, Hump { height: &[-0.7, -1.6, -8.6, -8.4, -6.1], width: 0.067, centre: &[2.577, 2.499, 2.289, 2.245, 2.329] }, Hump { height: &[-26.2, -28.7, -7.9, -15.9, -6.2], width: 0.064, centre: &[3.992, 3.854, 3.717, 3.74, 3.662] }, Hump { height: &[-15.4, -3.1, -15.9, -2.2, 17.2], width: 0.045, centre: &[2.959, 2.934, 2.868, 2.991, 2.991] }], cut: &[0.74, 1.95, 2.06, 2.07, 1.98, 0.52, 1.33, 1.91, 2.41, 4.08, 5.13, 4.61, 2.23, 1.92, 1.74, 1.95, 1.65], level: &[-10.9, -9.2, -10.2, -10.6, -12.2, -11.5, -10.6, -9.1, -9.4, -9.2, -9.4, -9.3, -7.3, -7.8, -8.0, -8.5, -7.4], grain: Grain { depth: 1.2, places: 4, blend: true, apart: false, seed: 30 }, phase: Phase::Random, beat: None, sweep: None },
    // 12: REZ LOOPS-2
    Shape { loudness: 0.57, tilt: 1.0, even: 0.0, between: 0.0, slope: 1.0, humps: &[Hump { height: &[0.0], width: 1.0, centre: &[0.0] }], cut: &[0.0], level: &[0.0], grain: Grain { depth: 0.0, places: 1, blend: false, apart: false, seed: 0 }, phase: Phase::Aligned, beat: None, sweep: Some(Sweep { top: &[4.98, 4.83, 4.22, 4.02, 3.68, 2.74, 1.7], low: &[-1.33, -1.09, -2.16, -2.96, -3.0], at: &[-0.2, -0.19, -0.24, -0.08, 0.35], fall: &[0.29, 0.27, 0.27, 0.28, 0.23], cross: &[0.38, 0.24, 0.46, 0.35, 0.6], back: &[6.12, 2.89, 2.13, -0.83, 1.51], up: 0.1, second: -0.01, lift: 0.35, rise: 0.12 }) },
    // 13: FAT SQUAREZ
    Shape { loudness: 0.43, tilt: 0.8, even: -60.0, between: 20.0, slope: 12.0, humps: &[Hump { height: &[11.5], width: 0.157, centre: &[1.07, 0.51, 0.98, 1.58, 1.88, 1.96, 2.24, 2.39, 2.65, 2.87, 3.13, 3.39, 3.59, 3.81, 4.09, 4.24, 4.55] }, Hump { height: &[22.1, 13.4, 4.0, -9.4, -17.3], width: 0.626, centre: &[0.58, 1.44, 2.26, 3.42, 4.28] }, Hump { height: &[28.4, 18.2, 6.6, -1.3, -12.9], width: 0.036, centre: &[-0.999, -0.998, -1.0, -0.965, -2.094] }, Hump { height: &[6.9, 13.2, -3.2, -7.9, 19.0], width: 0.03, centre: &[0.608, 0.566, 0.574, 0.545, 0.305] }], cut: &[-2.76, 1.07, 1.47, 1.42, 1.45, 2.33, 1.94, 2.74, 3.0, 3.12, 3.39, 3.39, 3.68, 3.75, 4.14, 4.44, 5.97], level: &[-49.9, -48.3, -46.9, -46.2, -45.6, -43.9, -42.9, -42.5, -42.6, -42.1, -42.2, -42.6, -43.1, -43.2, -44.1, -46.4, -49.4], grain: Grain { depth: 0.07, places: 32, blend: true, apart: false, seed: 876 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 14: SAW REZ SWEEP
    Shape { loudness: 0.31, tilt: 0.62, even: -0.1, between: -1.5, slope: 7.76, humps: &[Hump { height: &[-7.9], width: 0.105, centre: &[-2.21, 0.15, 0.49, 4.36, 3.64, 3.45, 3.23, 3.05, 2.86, 2.73, 2.66, 2.39, 2.41, 2.39, 2.36, 2.39, 2.23] }, Hump { height: &[-13.2], width: 0.236, centre: &[5.88, 5.69, 4.58, 4.08, 3.77, 3.4, 3.11, 2.94, 2.58, 2.39, 2.42, 0.33, 0.31, -0.16, -0.04, 0.05, -0.4] }, Hump { height: &[2.7, -5.7, -13.1, -9.7, -10.7], width: 0.036, centre: &[-0.005, 0.035, 0.093, 0.284, -0.017] }, Hump { height: &[-50.5, -44.3, -38.3, -45.1, -44.3], width: 0.691, centre: &[6.08, 5.04, 3.51, 3.58, 3.49] }, Hump { height: &[-12.0, -37.1, -7.1, -0.7, -1.7], width: 0.145, centre: &[2.43, 3.43, 2.9, 2.55, 2.55] }, Hump { height: &[11.9, -19.1, -18.4, -19.8, -15.2], width: 0.202, centre: &[1.28, 1.21, 1.72, 1.96, 1.87] }, Hump { height: &[-19.3, -21.3, -14.9, -12.2, -20.0], width: 0.03, centre: &[2.049, 2.271, 2.139, 2.432, 2.362] }, Hump { height: &[-28.4, -32.3, -32.9, -31.0, -36.8], width: 0.049, centre: &[1.882, 3.316, 3.252, 3.251, 3.091] }, Hump { height: &[-41.0, -34.7, -40.2, -41.7, -45.9], width: 0.333, centre: &[4.84, 4.06, 3.46, 3.59, 3.33] }], cut: &[5.81, 5.14, 5.15, 4.46, 3.94, 3.63, 3.46, 3.18, 3.12, 2.99, 2.96, 2.89, 2.93, 2.94, 2.89, 2.78, 2.77], level: &[-13.1, -12.3, -10.5, -9.0, -7.9, -7.0, -6.8, -6.4, -6.3, -6.4, -6.4, -6.4, -6.2, -6.8, -7.2, -7.0, -7.4], grain: Grain { depth: 0.15, places: 8, blend: false, apart: false, seed: 366 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 15: TRANS BOY
    Shape { loudness: 0.27, tilt: 0.31, even: -0.2, between: -1.5, slope: 10.67, humps: &[Hump { height: &[5.3], width: 0.2, centre: &[0.22, 1.61, 2.73, 3.61, 4.33] }, Hump { height: &[0.5], width: 0.137, centre: &[1.29, 1.52, 2.39, 3.64, 4.3] }], cut: &[1.11, 1.67, 2.01, 2.64, 3.28, 3.33, 2.94, 4.48, 4.38], level: &[-4.3, -11.4, -14.4, -16.7, -18.9, -22.3, -24.5, -27.1, -28.3], grain: Grain { depth: 0.61, places: 8, blend: true, apart: false, seed: 676 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 16: QUITE ODD
    Shape { loudness: 0.24, tilt: 0.97, even: -60.0, between: -59.6, slope: 12.0, humps: &[Hump { height: &[-14.7], width: 0.169, centre: &[6.09, 6.03, 6.07, 6.09, 5.87, 5.45, 5.1, 4.77, 4.57, 4.24, 4.3, 3.93, 3.53, 3.78, 3.48, 3.43, 3.25] }, Hump { height: &[-26.8], width: 0.999, centre: &[5.81, 6.46, 6.12, 6.09, 6.13, 4.75, 4.71, 4.27, 3.72, 4.19, 3.26, 3.5, 3.53, 3.15, 3.43, 3.19, 3.04] }, Hump { height: &[4.5, 2.31, -52.6, -34.8, -18.0], width: 0.03, centre: &[2.345, 2.288, 1.627, 4.411, 3.61] }, Hump { height: &[-4.1, -11.0, -40.4, -9.1, 1.4], width: 0.037, centre: &[3.149, 3.191, 3.617, 3.303, 3.555] }, Hump { height: &[-48.1, 3.5, -4.2, -12.2, -16.6], width: 0.041, centre: &[0.601, 1.512, 1.69, 1.558, 1.638] }, Hump { height: &[1.0, -0.4, -5.8, -11.5, 8.3], width: 0.03, centre: &[0.012, -0.02, -0.051, 0.186, -0.197] }, Hump { height: &[-20.3, -23.4, -44.2, -41.8, -64.3], width: 0.758, centre: &[4.98, 4.3, 4.66, 3.77, 3.18] }, Hump { height: &[-24.3, -50.9, -42.7, -12.2, -14.6], width: 0.161, centre: &[2.91, 3.02, 5.23, 3.36, 2.52] }, Hump { height: &[-23.7, -25.1, -23.6, -14.8, -34.8], width: 0.145, centre: &[2.86, 2.76, 2.78, 2.24, 3.66] }, Hump { height: &[-22.1, -11.7, -10.7, -1.5, -17.8], width: 0.03, centre: &[4.576, 2.863, 4.269, 3.784, 3.586] }, Hump { height: &[-12.6, -10.8, -14.8, -22.8, 1.1], width: 0.06, centre: &[-1.402, 0.007, 0.364, 0.25, -0.073] }], cut: &[5.73, 5.81, 5.8, 5.78, 5.8, 6.03, 5.07, 2.54, 4.54, 4.68, 3.89, 4.12, 4.03, 3.93, 3.01, 2.87, 4.15], level: &[-9.7, -10.9, -10.3, -9.1, -7.8, -8.1, -6.1, -1.7, -5.2, -8.8, -5.0, -6.1, -5.2, -4.7, -6.6, -4.5, -4.3], grain: Grain { depth: 0.22, places: 32, blend: true, apart: false, seed: 569 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 17: STEPS REZ
    Shape { loudness: 0.22, tilt: 0.59, even: -0.3, between: 18.8, slope: 3.83, humps: &[Hump { height: &[-5.0], width: 0.185, centre: &[5.73, 5.19, 4.96, 4.6, 4.22, 3.93, 3.8, 3.67, 3.54, 3.56, 3.3] }, Hump { height: &[-26.0], width: 0.211, centre: &[6.1, 5.79, 5.45, 4.14, 5.31, 3.94, 1.23, 1.62, 1.54, 1.64, 1.54] }], cut: &[5.38, 4.68, 5.02, 4.82, 4.26, 4.15, 3.94, 3.76, 3.75, 3.55, 2.84], level: &[-10.9, -8.7, -9.0, -8.5, -7.4, -6.6, -6.1, -5.6, -5.3, -5.2, -4.5], grain: Grain { depth: 0.64, places: 1, blend: true, apart: false, seed: 274 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 18: REZ SWEEP
    Shape { loudness: 0.52, tilt: 1.19, even: -1.4, between: 9.8, slope: 12.0, humps: &[Hump { height: &[-30.7], width: 1.293, centre: &[2.38, 3.55, 3.2, 3.03, 2.89] }, Hump { height: &[-41.9], width: 0.729, centre: &[6.27, 4.87, 3.37, 2.26, 2.13] }], cut: &[6.01, 7.39, 6.19, 4.27, 3.25, 3.44, 3.35, 3.44, 3.27], level: &[-1.8, -2.5, -2.6, -2.1, -1.6, -1.7, -1.9, -1.6, -1.8], grain: Grain { depth: 0.1, places: 1, blend: true, apart: false, seed: 970 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 19: TINE XWAVE
    Shape { loudness: 0.33, tilt: -0.61, even: 2.8, between: -4.0, slope: 3.76, humps: &[Hump { height: &[10.1], width: 1.208, centre: &[1.38, -1.18, -0.06, -9.14, 0.47] }, Hump { height: &[0.6], width: 0.05, centre: &[6.409, 9.912, 4.169, 8.384, 0.781] }], cut: &[1.06, 4.05, 4.45, 5.96, 2.15, 1.62, 5.79, 0.79, -0.91], level: &[1.2, 7.1, 16.4, 4.4, -17.6, 27.6, 9.2, 7.8, 26.4], grain: Grain { depth: 0.43, places: 1, blend: false, apart: false, seed: 415 }, phase: Phase::Spread, beat: None, sweep: None },
    // 20: REZ POP ATAKS
    Shape { loudness: 0.57, tilt: 1.0, even: 0.0, between: 0.0, slope: 1.0, humps: &[Hump { height: &[0.0], width: 1.0, centre: &[0.0] }], cut: &[0.0], level: &[0.0], grain: Grain { depth: 0.0, places: 1, blend: false, apart: false, seed: 0 }, phase: Phase::Aligned, beat: None, sweep: Some(Sweep { top: &[4.98, 4.83, 4.22, 4.02, 3.68, 2.74, 1.7], low: &[-1.33, -1.09, -2.16, -2.96, -3.0], at: &[-0.2, -0.19, -0.24, -0.08, 0.35], fall: &[0.29, 0.27, 0.27, 0.28, 0.23], cross: &[0.38, 0.24, 0.46, 0.35, 0.6], back: &[6.12, 2.89, 2.13, -0.83, 1.51], up: 0.1, second: -0.01, lift: 0.35, rise: 0.12 }) },
    // 21: VOWELS
    Shape { loudness: 0.21, tilt: 0.28, even: 3.8, between: -6.5, slope: 5.97, humps: &[Hump { height: &[-15.6], width: 1.1, centre: &[3.83, 3.7, 3.52, 3.31, 2.96, 2.97, 2.61, 2.42, 1.82, 2.22, 1.39, 1.8, 2.18, 3.15, 3.27, 3.21, 2.75] }, Hump { height: &[6.9, -9.2, -5.8, -5.7, -6.0], width: 0.33, centre: &[2.09, 2.03, 1.56, 0.89, 1.01] }, Hump { height: &[-33.8, -23.2, -28.8, -32.6, -14.4], width: 0.316, centre: &[3.56, 4.38, 4.49, 4.29, 4.12] }, Hump { height: &[-3.2, 3.6, -26.6, -1.9, -12.4], width: 0.117, centre: &[1.6, 1.46, 1.72, 1.71, 1.64] }, Hump { height: &[-30.3, -35.6, -52.6, -44.7, -36.8], width: 0.08, centre: &[5.558, 5.711, 5.822, 5.701, 5.927] }, Hump { height: &[6.1, -15.2, -34.5, 1.7, 8.4], width: 0.09, centre: &[-1.037, -0.532, -0.695, -0.991, -1.001] }, Hump { height: &[-17.1, -1.8, -3.9, -37.8, -31.0], width: 0.03, centre: &[3.021, 2.142, 2.273, 2.397, 1.843] }, Hump { height: &[-8.0, -24.5, -32.8, -36.8, -17.1], width: 0.168, centre: &[3.19, 3.76, 3.84, 3.77, 3.09] }, Hump { height: &[-19.5, -24.5, -29.5, -32.0, -14.0], width: 0.102, centre: &[4.49, 4.48, 4.3, 4.4, 4.46] }, Hump { height: &[-1.8, 12.7, -8.5, -6.3, -19.0], width: 0.032, centre: &[0.546, 0.624, 0.573, 1.789, -0.089] }], cut: &[2.21, 1.4, 1.46, 1.11, 1.28, 0.92, 1.06, 0.93, 1.02, 0.75, 0.46, 0.57, 0.28, 0.39, 0.01, 0.21, 1.23], level: &[-15.2, -12.2, -12.2, -11.2, -11.7, -10.8, -7.1, -8.2, -7.7, -10.5, -5.2, -7.5, -9.9, -13.2, -18.5, -14.6, -18.3], grain: Grain { depth: 0.03, places: 8, blend: false, apart: false, seed: 866 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 22: SYLLABLES
    Shape { loudness: 0.21, tilt: 0.04, even: 6.6, between: 3.0, slope: 5.71, humps: &[Hump { height: &[-19.2], width: 1.497, centre: &[4.97, 4.08, 2.56, 3.12, -0.13] }, Hump { height: &[-18.8], width: 1.142, centre: &[1.91, 6.35, 5.11, 4.9, 2.75] }], cut: &[3.57, 0.13, 1.21, 0.75, 0.91, -0.5, 2.59, 0.73, 0.91], level: &[-20.9, -14.0, -11.1, -11.7, -9.4, -11.5, -19.0, -9.6, -10.2], grain: Grain { depth: 0.46, places: 119, blend: true, apart: false, seed: 693 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 23: VODER-X
    Shape { loudness: 0.42, tilt: 0.14, even: -1.3, between: -47.7, slope: 2.62, humps: &[Hump { height: &[12.2], width: 0.383, centre: &[0.31, -0.14, 1.7, 1.21, 1.19] }, Hump { height: &[-7.5], width: 0.275, centre: &[1.18, 3.3, 3.21, 2.05, 2.06] }], cut: &[1.07, 0.97, 0.96, 1.2, 2.66, 2.61, 1.0, 0.86, 2.1], level: &[-9.0, -19.0, -15.0, -15.3, -20.8, -22.6, -15.6, -17.0, -24.3], grain: Grain { depth: 0.18, places: 16, blend: false, apart: false, seed: 68 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 24: TRANSWAVE AA
    Shape { loudness: 0.23, tilt: 0.28, even: -3.4, between: 1.2, slope: 4.93, humps: &[Hump { height: &[-16.2], width: 0.267, centre: &[3.22, 4.29, 3.44, 5.03, 4.25] }], cut: &[0.7, 2.59, 4.0, 1.0, 1.26, 2.99, 2.22, 1.15, 1.89], level: &[10.9, 15.9, -7.9, 11.0, -5.4, 1.6, 24.4, 30.5, 13.1], grain: Grain { depth: 1.24, places: 1, blend: true, apart: false, seed: 8 }, phase: Phase::Spread, beat: None, sweep: None },
    // 25: TRANSWAVE AH
    Shape { loudness: 0.23, tilt: 0.41, even: -60.0, between: -2.3, slope: 12.0, humps: &[Hump { height: &[-36.9], width: 1.437, centre: &[0.26, 4.83, 3.04, 5.17, 3.73] }, Hump { height: &[-3.0], width: 0.107, centre: &[5.07, -0.14, 2.19, 5.2, -1.39] }], cut: &[1.45, 0.88, 1.8, 3.83, 2.13, 2.22, 2.1, 1.01, 2.07], level: &[12.4, 8.3, 12.3, -11.5, -2.9, 13.2, 16.4, 7.2, 8.7], grain: Grain { depth: 2.2, places: 1, blend: true, apart: false, seed: 871 }, phase: Phase::Spread, beat: None, sweep: None },
    // 26: TRANSWAVE EE
    Shape { loudness: 0.27, tilt: -0.19, even: -56.7, between: -6.3, slope: 12.0, humps: &[Hump { height: &[-22.0], width: 0.156, centre: &[5.11, 7.42, 3.24, 2.37, 4.33] }], cut: &[4.27, 4.0, 4.56, 6.06, 0.24, 4.28, 7.69, 4.2, 5.71], level: &[18.4, 45.5, 4.4, 19.7, 10.7, 29.7, 4.4, 12.8, 24.6], grain: Grain { depth: 5.31, places: 1, blend: true, apart: false, seed: 948 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 27: TRANSWAVE OO
    Shape { loudness: 0.24, tilt: -1.0, even: -60.0, between: 12.3, slope: 3.13, humps: &[Hump { height: &[-18.7], width: 0.252, centre: &[0.36, 4.4, 1.87, 3.22, 3.05] }, Hump { height: &[-7.3], width: 0.175, centre: &[-1.74, 3.87, 1.01, 3.89, 2.06] }], cut: &[-0.37, -1.55, 2.5, -2.89, -0.23, 0.76, -1.52, 0.79, -1.91], level: &[-46.4, -43.7, -11.2, -60.6, -9.2, -49.0, -33.8, -29.5, -21.3], grain: Grain { depth: 1.2, places: 1, blend: true, apart: false, seed: 455 }, phase: Phase::Spread, beat: None, sweep: None },
    // 28: HARMONIX
    Shape { loudness: 0.43, tilt: 3.5, even: 0.4, between: 20.0, slope: 4.34, humps: &[Hump { height: &[1.2], width: 0.14, centre: &[3.89, 1.89, 3.06, 1.97, 2.61, 1.49, 2.48, 0.35, 2.95, 1.02] }, Hump { height: &[-31.5, -34.5, -37.4, -47.7, -38.0], width: 1.765, centre: &[3.68, 2.64, 2.63, 3.05, 1.09] }, Hump { height: &[-10.5, -15.7, -14.2, -13.8, -16.5], width: 0.03, centre: &[3.935, 3.807, 3.674, 3.521, 3.359] }, Hump { height: &[-21.1, -39.6, -31.2, -30.4, -30.7], width: 0.03, centre: &[3.813, 3.297, 3.946, 3.52, 3.365] }, Hump { height: &[-52.0, -37.1, -35.5, -49.2, -35.9], width: 0.03, centre: &[5.374, 5.375, 5.003, 5.144, 3.278] }, Hump { height: &[-28.9, -26.7, -19.9, -28.0, -18.3], width: 0.03, centre: &[3.934, 3.806, 3.674, 3.518, 3.37] }, Hump { height: &[-32.9, -32.0, -9.0, -51.8, -7.0], width: 0.048, centre: &[1.549, 1.513, 1.723, 1.818, 1.232] }, Hump { height: &[-51.2, -33.6, -44.1, -43.5, -31.8], width: 0.03, centre: &[5.219, 5.073, 4.752, 4.555, 1.776] }, Hump { height: &[-72.9, -27.1, -32.3, -20.1, -14.5], width: 0.03, centre: &[6.034, 4.613, 3.179, 3.375, 3.197] }], cut: &[14.46, 0.98, -0.2, 0.43, 0.06, 0.52, -0.05, -0.35, 0.22, -0.18], level: &[-12.9, -4.2, -4.8, -3.1, -5.4, -4.0, -4.6, 3.6, -11.0, 9.3], grain: Grain { depth: 0.14, places: 1, blend: true, apart: false, seed: 819 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 29: BASS REZ 2
    Shape { loudness: 0.2, tilt: 0.03, even: 0.3, between: 0.4, slope: 8.36, humps: &[Hump { height: &[-23.7], width: 1.344, centre: &[2.85, 2.96, 2.71, 2.66, 2.57, 2.5, 2.5, 2.4, 2.44, 2.28, 2.28, 2.08, 2.14, 2.19, 2.07, 1.87, 1.87, 1.69, 1.69] }, Hump { height: &[-46.4, -27.9, -27.3, -15.2, -25.9], width: 0.282, centre: &[3.52, 2.06, 2.55, 2.16, 2.02] }, Hump { height: &[9.9, 4.2, 2.1, 2.6, 0.9], width: 1.518, centre: &[-0.69, -0.7, -0.28, -0.56, -0.33] }, Hump { height: &[-7.6, -14.7, -5.3, 3.6, -1.2], width: 0.301, centre: &[1.01, 2.44, 1.77, 1.59, 1.45] }, Hump { height: &[-46.8, -2.6, 0.8, -16.7, 8.3], width: 0.033, centre: &[0.228, 0.513, 0.797, 0.616, 0.286] }, Hump { height: &[-32.0, -1.2, -2.3, -14.6, -34.6], width: 0.163, centre: &[3.48, 2.64, 2.02, 1.92, 1.96] }, Hump { height: &[1.7, -8.1, -56.2, -41.3, -42.4], width: 0.152, centre: &[3.5, 2.63, 2.69, 2.99, 2.82] }, Hump { height: &[-4.9, -13.5, 8.7, -10.9, -5.4], width: 0.03, centre: &[0.783, 1.46, 0.822, 1.043, 0.572] }, Hump { height: &[-10.6, -8.3, -5.4, -8.2, -22.8], width: 0.158, centre: &[-1.13, -0.91, -0.98, -1.04, -0.99] }], cut: &[3.7, 3.33, 3.47, 3.13, 2.95, 2.78, 2.59, 2.51, 2.41, 2.31, 2.16, 2.02, 1.95, 1.81, 1.5, 1.54, 1.51, 1.58, 1.52], level: &[-18.9, -18.9, -18.0, -17.5, -16.5, -16.9, -16.3, -16.3, -16.8, -16.7, -16.8, -16.5, -17.0, -17.3, -17.1, -16.6, -16.8, -16.7, -16.8], grain: Grain { depth: 0.05, places: 9, blend: true, apart: false, seed: 240 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 30: CYBORG
    Shape { loudness: 0.27, tilt: -0.08, even: 4.5, between: 3.9, slope: 2.57, humps: &[Hump { height: &[14.4], width: 0.187, centre: &[-4.79, -6.32, -0.35, 0.13, -0.79, 2.31, 2.31, 1.62, 2.59, 2.69, 2.78, 2.76, 3.15, 3.24, 3.38, 3.44, 3.51] }, Hump { height: &[-4.7], width: 0.05, centre: &[2.301, 3.388, 2.924, 3.583, 3.659, 3.616, 3.567, 3.241, 3.245, 3.248, 2.096, 5.244, 2.574, 6.08, 3.977, 5.67, 6.642] }, Hump { height: &[-1.7, -10.1, 30.2, 18.3, 23.3], width: 0.123, centre: &[2.08, 1.87, 1.32, 1.77, 2.15] }, Hump { height: &[-33.0, 8.4, -6.3, 8.4, -9.6], width: 0.49, centre: &[3.57, 2.92, 3.46, 3.11, 3.42] }, Hump { height: &[1.6, 40.0, 6.0, 17.4, -24.4], width: 0.234, centre: &[-0.27, 0.49, 1.32, 1.78, 1.01] }, Hump { height: &[10.7, 6.9, 4.9, -9.2, -2.5], width: 0.03, centre: &[-0.99, -0.916, -1.084, -2.46, -1.121] }, Hump { height: &[-17.4, 16.5, 17.8, -56.0, 24.3], width: 0.333, centre: &[2.03, 1.49, 2.51, 2.38, 1.88] }, Hump { height: &[-7.2, -1.3, 4.2, 16.2, -17.0], width: 0.035, centre: &[3.927, 3.958, 3.935, 3.879, 3.917] }, Hump { height: &[-6.9, 1.4, -28.9, 10.7, 3.8], width: 0.03, centre: &[1.03, 0.973, 0.603, 1.365, 1.273] }, Hump { height: &[-33.3, -8.7, -1.8, 11.0, 5.7], width: 0.033, centre: &[2.558, 2.729, 2.24, 2.617, 2.548] }], cut: &[-1.22, -0.52, 0.35, 0.88, -3.36, 1.53, -1.69, 1.25, 3.58, -1.45, 1.45, 1.49, 3.1, 2.69, -1.43, 4.19, 2.68], level: &[-10.8, -14.0, -19.7, -26.8, -29.5, -34.6, -33.7, -31.4, -39.1, -28.2, -32.5, -33.4, -37.1, -36.3, -31.5, -37.5, -42.7], grain: Grain { depth: 0.98, places: 8, blend: true, apart: false, seed: 864 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 31: TRANS E.PIANO
    Shape { loudness: 0.56, tilt: 1.05, even: -3.5, between: 18.3, slope: 12.0, humps: &[Hump { height: &[-36.6], width: 1.415, centre: &[2.96, 3.02, 3.06, 4.15, 3.92] }, Hump { height: &[3.2], width: 0.116, centre: &[0.17, 0.2, 0.71, 0.95, 1.2] }], cut: &[2.52, 2.28, 2.44, 2.62, 2.34, 2.59, 2.73, 2.74, 2.77], level: &[-2.8, -5.4, -4.3, -6.0, -3.3, -6.7, -8.4, -8.7, -4.1], grain: Grain { depth: 0.29, places: 8, blend: true, apart: false, seed: 312 }, phase: Phase::Spread, beat: None, sweep: None },
    // 32: FRANKENWAVE
    Shape { loudness: 0.43, tilt: 0.7, even: -1.5, between: -38.4, slope: 12.0, humps: &[Hump { height: &[-1.3], width: 0.074, centre: &[1.04, 2.369, 0.321, 1.353, 0.339, 2.553, 2.703, 3.189, 1.531, 3.561, 2.792, 3.027, 3.142, -1.004, 2.605, -0.089, 3.322, 1.245, 2.469] }, Hump { height: &[-13.2], width: 0.172, centre: &[3.95, 3.77, 3.95, 4.49, 4.85, 4.99, 5.68, 5.73, 6.12, 5.81, 6.81, 3.55, 5.02, 6.09, 11.74, 7.46, 4.98, 16.87, 8.14] }, Hump { height: &[-74.9, -76.0, -10.6, -31.6, -24.9], width: 0.243, centre: &[5.05, 5.25, 6.5, 6.38, 6.67] }, Hump { height: &[-7.6, -54.9, 1.4, 4.5, 2.4], width: 0.102, centre: &[3.15, 2.91, 2.62, 3.36, 3.58] }, Hump { height: &[-30.5, -17.1, -54.5, -5.0, -6.6], width: 0.066, centre: &[4.318, 4.254, 3.74, 4.289, 4.58] }, Hump { height: &[-2.3, 13.4, 4.9, -23.6, -7.2], width: 0.189, centre: &[0.47, 1.51, 2.44, 1.5, 3.37] }, Hump { height: &[-51.4, -36.9, -27.5, -50.6, -20.8], width: 0.527, centre: &[4.79, 5.87, 4.97, 4.9, 5.46] }, Hump { height: &[8.3, 5.8, 10.5, -10.2, 16.8], width: 0.908, centre: &[0.54, -0.25, -0.2, 1.5, -0.96] }, Hump { height: &[-13.5, 8.8, -34.9, -54.6, 12.7], width: 0.039, centre: &[2.794, 2.254, 0.923, 3.562, 2.658] }, Hump { height: &[-16.2, -5.8, -5.0, 12.5, -1.1], width: 1.34, centre: &[2.67, 0.58, 0.42, -0.36, 0.47] }], cut: &[3.4, 3.82, 4.22, 4.9, 5.24, 5.51, 6.23, 5.6, 13.09, 5.39, 6.17, 7.65, 5.75, 5.41, 7.04, 6.11, 5.17, 7.23, 1.75], level: &[-13.9, -12.9, -14.4, -13.8, -13.8, -15.4, -14.3, -15.7, -15.7, -17.9, -17.5, -16.2, -16.2, -17.1, -17.2, -15.4, -17.0, -15.4, -20.1], grain: Grain { depth: 0.31, places: 9, blend: false, apart: false, seed: 175 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 33: TRANZGRUV 04
    Shape { loudness: 0.06, tilt: -1.0, even: -1.5, between: -1.4, slope: 3.95, humps: &[Hump { height: &[1.3], width: 1.927, centre: &[1.96, 0.27, 5.09, -0.95, -2.53, -0.58, 2.21, 2.45, -0.18, -0.14, -1.3, -4.89, -10.05, 0.13, 2.03, 7.42, 7.31] }, Hump { height: &[13.7], width: 0.05, centre: &[8.962, 8.986, 5.319, 0.247, 0.672, 2.799, 1.35, 3.568, 0.186, 2.621, 0.55, 2.617, 2.875, 1.737, 2.565, 2.598, 3.533] }, Hump { height: &[-34.4, 28.4, -85.0, 17.6, -54.0], width: 0.238, centre: &[2.04, 3.46, 6.49, 1.31, 2.28] }, Hump { height: &[-39.6, 4.0, -87.1, 20.1, -20.0], width: 0.432, centre: &[6.79, 1.3, -1.16, -1.58, 3.15] }], cut: &[-19.27, -6.09, 2.26, -0.61, -3.03, 0.7, 1.91, -4.89, -12.68, -13.29, 5.05, 2.08, 0.83, 0.03, 1.8, 1.98, 2.91], level: &[-28.8, -33.2, -28.4, -21.9, -14.1, -28.0, -30.9, -34.4, -25.1, -26.6, -21.5, -28.2, -17.3, -21.1, -35.3, -31.9, -23.4], grain: Grain { depth: 1.36, places: 129, blend: false, apart: false, seed: 761 }, phase: Phase::Random, beat: Some(Beat { hits: 0b00110011010100010111001101010101, decay: 1.31, floor: -20.2, bright: 0.82 }), sweep: None },
    // 34: LIGHT YEARS
    Shape { loudness: 0.31, tilt: -1.0, even: 13.0, between: 13.0, slope: 11.97, humps: &[Hump { height: &[-1.3], width: 0.134, centre: &[2.81, 2.87, 2.83, 2.86, 2.71, 2.79, 2.99, 2.95, 2.93, 2.83, 3.5, 3.31, 2.74, 2.39, 2.5, 2.54, 2.39] }, Hump { height: &[-17.2], width: 0.183, centre: &[3.53, 3.85, 3.84, 3.79, 3.73, 3.83, 3.92, 3.54, 3.72, 3.33, 3.39, 3.29, 3.41, 1.76, 3.67, 3.75, 3.67] }, Hump { height: &[8.3, 21.3, 39.6, 22.6, 29.0], width: 0.128, centre: &[-1.12, -0.23, 0.14, 0.02, -0.03] }, Hump { height: &[40.0, 30.9, 37.3, 9.8, -51.0], width: 0.21, centre: &[-1.7, -1.19, -0.02, -0.27, 0.3] }, Hump { height: &[21.5, 13.0, 14.4, 35.4, -7.0], width: 0.039, centre: &[2.123, 2.07, 2.282, 2.085, 1.967] }, Hump { height: &[27.5, 15.8, 27.1, 21.1, -70.3], width: 0.081, centre: &[1.717, 1.406, 1.454, 1.272, 1.102] }, Hump { height: &[6.2, -41.5, 12.8, 18.6, -38.8], width: 0.064, centre: &[2.733, 2.908, 2.671, 2.559, 3.087] }, Hump { height: &[-14.1, -13.8, -1.3, 21.2, -35.5], width: 0.071, centre: &[3.625, 3.389, 3.841, 3.752, 3.649] }, Hump { height: &[-33.2, -12.5, 10.1, -38.5, -9.0], width: 0.103, centre: &[3.67, 3.2, 3.2, 3.46, 3.45] }, Hump { height: &[-20.1, 22.2, 17.4, -3.1, -2.5], width: 0.03, centre: &[1.859, 1.623, 1.537, 1.384, 1.389] }, Hump { height: &[-8.8, 19.1, 25.6, 9.5, 6.7], width: 0.031, centre: &[1.86, 1.52, 1.669, 1.665, 1.655] }], cut: &[1.18, 1.04, 1.08, 0.82, 0.76, 0.7, 0.37, 0.43, -1.39, -6.62, 2.53, 2.61, 2.77, -10.53, -7.05, -4.61, -1.66], level: &[-42.2, -34.1, -33.6, -27.9, -35.6, -34.7, -39.3, -38.9, -43.5, -37.7, -61.0, -57.0, -60.9, -41.7, -37.3, -35.4, -32.9], grain: Grain { depth: 0.86, places: 16, blend: true, apart: false, seed: 759 }, phase: Phase::Spread, beat: None, sweep: None },
    // 35: TRANZGRUV 05
    Shape { loudness: 0.04, tilt: -1.0, even: 2.6, between: -0.9, slope: 2.27, humps: &[Hump { height: &[-12.7], width: 0.395, centre: &[2.86, 2.84, 3.08, 2.98, 2.77, 3.0, 2.92, 3.16, 2.73, 3.35, 2.97, 3.62, 3.53, -5.57, -10.69, -17.41, -22.9] }, Hump { height: &[-10.2], width: 1.453, centre: &[3.27, 9.4, 2.2, 27.18, 10.13, 17.44, 4.92, 5.68, 4.41, 8.61, 3.88, 3.93, 2.57, 1.24, 7.74, 1.78, 5.9] }, Hump { height: &[32.4, 27.3, -34.5, 15.3, 27.6], width: 0.03, centre: &[-0.97, 0.455, -1.458, 0.224, -0.641] }], cut: &[-3.75, 1.01, 6.08, 2.32, 2.03, 0.33, -3.25, -1.33, -1.41, 0.49, -5.74, -4.57, -1.22, -1.86, 2.38, 27.85, 24.53], level: &[-0.7, -29.0, -36.3, -34.8, -21.3, -5.0, -1.1, 3.9, -14.3, -10.4, 6.0, 0.9, 2.9, -8.0, -32.3, -28.7, -35.1], grain: Grain { depth: 2.17, places: 129, blend: true, apart: false, seed: 490 }, phase: Phase::Spread, beat: Some(Beat { hits: 0b00010011000100010001000101010010, decay: 2.36, floor: -24.9, bright: 0.26 }), sweep: None },
    // 36: RAT BREATH X
    Shape { loudness: 0.23, tilt: 0.85, even: -26.6, between: 5.6, slope: 4.49, humps: &[Hump { height: &[17.6], width: 0.115, centre: &[3.33, 6.03, -0.93, 2.25, -2.4] }, Hump { height: &[-10.4], width: 0.05, centre: &[-0.607, 6.418, 3.689, 12.316, 5.82] }], cut: &[4.3, 3.64, 1.24, 3.89, 3.63, 4.98, -2.42, 3.24, 1.45], level: &[26.8, 79.7, 37.7, 68.0, -21.8, 18.6, 47.7, 127.5, 105.2], grain: Grain { depth: 0.71, places: 1, blend: true, apart: false, seed: 246 }, phase: Phase::Spread, beat: None, sweep: None },
    // 37: PULSEWAVEMOD
    Shape { loudness: 0.4, tilt: 0.93, even: 1.5, between: 0.4, slope: 12.0, humps: &[Hump { height: &[0.0], width: 0.465, centre: &[-1.31, 0.4, -0.57, 0.76, 1.82] }, Hump { height: &[-20.3], width: 0.05, centre: &[4.221, 4.301, 5.12, 5.212, 5.233] }], cut: &[5.3, 5.45, 5.44, 5.49, 5.43, 5.59, 5.62, 5.64, 5.78], level: &[-9.7, -9.8, -10.4, -10.8, -10.1, -11.4, -11.7, -12.5, -14.1], grain: Grain { depth: 0.5, places: 8, blend: true, apart: false, seed: 689 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 38: SAMPLE & HOLD
    Shape { loudness: 0.43, tilt: 1.09, even: -0.2, between: -18.5, slope: 12.0, humps: &[Hump { height: &[-20.5], width: 0.153, centre: &[1.4, 5.66, 5.91, 5.25, 3.24, 4.82, 6.02, 1.91, 5.88] }, Hump { height: &[-20.6], width: 0.092, centre: &[6.204, 5.659, 5.019, 5.256, 3.183, 3.496, 3.627, 3.174, 3.003] }], cut: &[5.98, 5.29, 5.33, 4.62, 8.11, 3.96, 5.55, 7.12, 1.18], level: &[-5.9, -1.7, -5.9, -1.6, -3.6, -0.9, -4.1, -2.4, -1.4], grain: Grain { depth: 0.42, places: 9, blend: false, apart: false, seed: 201 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 39: GREEN TRANCE
    Shape { loudness: 0.28, tilt: 0.51, even: 4.9, between: 4.0, slope: 12.0, humps: &[Hump { height: &[-13.3], width: 1.071, centre: &[1.63, 2.95, 3.07, 1.96, 2.93] }, Hump { height: &[-10.5], width: 0.119, centre: &[4.79, 4.3, 4.01, 3.66, 3.54] }], cut: &[1.43, 2.87, 2.95, 1.74, 0.95, 0.58, -0.14, 0.7, 0.63], level: &[-17.7, -15.9, -15.3, -11.8, -10.6, -18.1, -14.7, -12.7, -13.9], grain: Grain { depth: 0.45, places: 2, blend: false, apart: false, seed: 6 }, phase: Phase::Spread, beat: None, sweep: None },
    // 40: YELLOW TRANCE
    Shape { loudness: 0.34, tilt: -0.89, even: -31.1, between: -11.3, slope: 5.75, humps: &[Hump { height: &[9.7], width: 0.05, centre: &[2.002, 1.969, 1.968, 1.974, 2.038, 2.604, 2.462, 2.41, 2.444, 2.398, 2.452, 2.364, 2.605, 1.071, 3.367, 2.656, 2.871] }, Hump { height: &[-1.6], width: 0.05, centre: &[2.868, 2.89, 2.867, 2.426, 2.298, 2.752, 3.8, 3.669, 3.709, 3.689, 3.75, 3.807, 3.826, 3.823, 3.844, 3.835, 3.833] }, Hump { height: &[32.9, 10.8, 29.8, 35.2, 36.4], width: 0.122, centre: &[0.14, 0.88, 0.92, 0.94, 0.92] }, Hump { height: &[-7.8, 8.8, 17.6, 24.9, 40.0], width: 0.153, centre: &[2.4, 2.51, 2.51, 2.51, 2.55] }, Hump { height: &[40.0, 40.0, 13.3, 36.2, 22.0], width: 0.087, centre: &[0.198, 0.294, 0.232, 0.309, 0.377] }, Hump { height: &[-24.6, 16.5, 23.7, 24.1, 15.3], width: 0.052, centre: &[2.861, 2.961, 2.967, 2.926, 2.803] }, Hump { height: &[-14.6, -6.3, 0.0, 6.8, 16.7], width: 0.261, centre: &[3.86, 3.86, 3.92, 3.94, 4.02] }, Hump { height: &[-25.2, -9.7, -4.0, 40.0, 40.0], width: 0.043, centre: &[3.014, 2.081, 2.095, 2.011, 2.106] }, Hump { height: &[-25.1, -4.3, -13.7, 19.0, 33.8], width: 0.03, centre: &[2.352, 2.098, 1.945, 2.026, 1.848] }, Hump { height: &[-8.9, -0.1, -25.9, 19.3, 6.6], width: 0.03, centre: &[0.214, 1.234, 1.488, 1.534, 0.965] }, Hump { height: &[-17.5, -23.4, -13.8, -0.7, 19.3], width: 0.041, centre: &[1.739, 6.78, 2.058, 1.862, 2.178] }], cut: &[0.76, 0.98, 1.14, 1.19, 1.03, 1.08, -0.63, -10.39, -1.4, -0.63, -3.5, 0.02, -1.9, 1.47, 1.42, 1.6, -0.92], level: &[-6.1, -9.5, -10.8, -12.6, -14.6, -15.0, -17.1, -20.0, -21.2, -22.0, -22.8, -24.4, -25.9, -28.7, -30.8, -35.8, -41.0], grain: Grain { depth: 4.94, places: 1, blend: true, apart: false, seed: 191 }, phase: Phase::Spread, beat: None, sweep: None },
    // 41: COLOR WHEEL
    Shape { loudness: 0.33, tilt: 0.36, even: 4.6, between: -18.3, slope: 4.93, humps: &[Hump { height: &[30.4], width: 0.377, centre: &[1.74, 1.62, 1.56, 1.51, 1.44, 1.42, 1.32, 1.26, 1.03, 0.64, 0.59, 0.52, 0.54, 0.62, 0.53, 0.34, 0.23] }, Hump { height: &[-0.1], width: 1.109, centre: &[5.17, 5.05, 5.01, 5.13, 5.35, 5.48, 5.45, 5.8, 5.61, 6.4, 7.53, 7.03, 7.21, 7.09, 7.19, 7.56, 7.98] }, Hump { height: &[27.6, 28.3, 25.7, 16.3, 20.8], width: 0.164, centre: &[2.87, 2.71, 2.73, 2.78, 2.8] }, Hump { height: &[34.0, 28.6, 21.4, 34.9, 10.0], width: 0.172, centre: &[0.72, 0.44, 1.55, 1.26, 1.49] }, Hump { height: &[38.4, -0.3, -12.5, 31.0, 36.8], width: 0.064, centre: &[0.809, 1.057, -0.671, 1.417, 1.282] }, Hump { height: &[15.6, 13.2, 9.2, 3.8, 2.6], width: 0.072, centre: &[3.435, 3.388, 3.281, 3.306, 3.152] }, Hump { height: &[3.8, 7.9, 4.4, 8.1, 3.3], width: 0.077, centre: &[3.449, 3.278, 3.314, 3.107, 3.425] }, Hump { height: &[29.9, 38.7, 33.4, 14.2, 19.4], width: 0.043, centre: &[0.279, 0.28, 0.353, 0.4, 1.086] }, Hump { height: &[6.0, 9.8, 3.8, -4.8, -1.5], width: 0.086, centre: &[4.184, 4.243, 4.199, 4.298, 4.256] }, Hump { height: &[31.3, 31.5, 23.5, 40.0, 31.8], width: 0.153, centre: &[0.84, 0.9, 0.51, 0.31, 0.59] }, Hump { height: &[31.9, 28.5, 11.3, 25.7, 23.4], width: 0.081, centre: &[0.958, 0.878, 1.328, 0.204, 0.546] }], cut: &[11.87, 14.32, 11.23, 5.7, 5.28, 5.68, 10.61, 5.51, 3.59, 4.92, 6.3, 5.36, 6.48, 6.4, 5.31, 6.6, 9.16], level: &[-43.3, -41.7, -38.3, -37.7, -36.7, -36.9, -38.1, -36.9, -35.7, -33.1, -30.6, -31.2, -33.6, -33.4, -31.9, -32.1, -31.7], grain: Grain { depth: 0.52, places: 1, blend: true, apart: false, seed: 125 }, phase: Phase::Spread, beat: None, sweep: None },
    // 43: TRAN-REZ BASS
    Shape { loudness: 0.47, tilt: -0.86, even: 0.4, between: 0.6, slope: 7.95, humps: &[Hump { height: &[8.8], width: 1.127, centre: &[-1.77, -1.14, -0.79, -0.95, -1.36] }], cut: &[0.17, 0.39, 0.56, 0.76, 0.97, 1.22, 1.43, 1.64, 1.84], level: &[-8.6, -11.3, -13.5, -15.1, -16.7, -18.1, -19.3, -20.4, -21.8], grain: Grain { depth: 0.01, places: 16, blend: true, apart: false, seed: 894 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 44: ANA BS XWAVE
    Shape { loudness: 0.19, tilt: -1.0, even: 20.0, between: 11.7, slope: 2.82, humps: &[Hump { height: &[-13.5], width: 0.302, centre: &[6.08, 2.9, 2.42, 6.36, 1.35] }, Hump { height: &[-5.9], width: 0.062, centre: &[1.022, -1.76, 1.759, 0.728, 0.339] }], cut: &[3.47, 4.04, 4.31, -0.17, -0.32, 0.22, 3.63, 1.12, 1.0], level: &[-54.6, -23.1, -26.8, -28.3, -11.1, -33.3, -16.1, -38.1, 14.6], grain: Grain { depth: 0.56, places: 1, blend: true, apart: false, seed: 746 }, phase: Phase::Spread, beat: None, sweep: None },
    // 45: TRANZGRUV 09
    Shape { loudness: 0.14, tilt: 0.04, even: 0.4, between: -0.1, slope: 7.28, humps: &[Hump { height: &[12.4], width: 0.227, centre: &[3.39, 1.92, 2.06, 2.26, 2.19] }, Hump { height: &[16.5], width: 0.11, centre: &[2.41, 1.82, -0.47, 2.21, -0.25] }], cut: &[4.59, 4.57, 4.09, 4.67, 4.31, 4.48, 4.48, 4.31, 4.44], level: &[-24.0, -21.0, -27.6, -22.6, -29.4, -20.8, -23.2, -28.0, -23.9], grain: Grain { depth: 1.11, places: 32, blend: false, apart: false, seed: 92 }, phase: Phase::Aligned, beat: Some(Beat { hits: 0b01100111110011100010001000010110, decay: 0.63, floor: -15.3, bright: -0.15 }), sweep: None },
    // 46: TRANZGRUV 10
    Shape { loudness: 0.09, tilt: 0.75, even: -5.2, between: -7.2, slope: 1.0, humps: &[Hump { height: &[-21.7], width: 1.134, centre: &[4.6, 4.65, 4.3, 4.72, 4.23] }, Hump { height: &[-21.7], width: 0.064, centre: &[3.356, 5.263, 4.906, 3.83, 7.254] }], cut: &[1.96, 1.09, 0.28, 4.13, -0.73, 5.41, 6.65, -0.48, 13.51], level: &[2.5, -7.5, -3.1, -11.9, -6.4, -15.4, -10.7, -2.8, -23.5], grain: Grain { depth: 1.94, places: 119, blend: true, apart: false, seed: 452 }, phase: Phase::Aligned, beat: Some(Beat { hits: 0b10000010000000110000001100000000, decay: 0.37, floor: -13.0, bright: 0.07 }), sweep: None },
    // 47: STEPS
    Shape { loudness: 0.42, tilt: 1.06, even: -13.7, between: -60.0, slope: 11.08, humps: &[Hump { height: &[-24.4], width: 0.558, centre: &[2.77, 3.34, 3.53, 4.03, 5.42, 4.74, 4.06, 3.91, 4.67, 5.2, 4.25, 3.81, 3.33, 2.83] }, Hump { height: &[10.5], width: 0.082, centre: &[0.585, 2.392, -0.038, 2.239, 0.104, -0.262, 1.76, 1.073, 0.901, 1.133, 1.033, 0.892, 1.205, -1.313] }, Hump { height: &[-47.0, -22.9, -33.6, -41.6, -65.8], width: 0.562, centre: &[2.42, 3.1, 2.47, 3.66, 1.42] }, Hump { height: &[-26.3, -0.2, -8.9, -2.2, -7.9], width: 0.045, centre: &[1.915, 1.429, 1.929, 2.048, 2.033] }, Hump { height: &[-6.5, -2.9, 4.6, 9.1, -15.2], width: 0.041, centre: &[2.399, 2.369, 2.52, 2.66, 2.543] }, Hump { height: &[0.1, -32.9, -2.0, -1.2, -6.3], width: 0.041, centre: &[3.493, 2.86, 3.502, 4.175, 3.514] }, Hump { height: &[-66.7, -42.3, -24.6, -42.7, -64.3], width: 0.158, centre: &[5.05, 5.46, 5.45, 5.43, 5.23] }, Hump { height: &[-24.1, -28.4, -9.2, -3.2, -15.8], width: 0.03, centre: &[1.396, 1.198, 2.028, 1.977, 1.978] }, Hump { height: &[-23.6, -15.8, -16.1, -11.9, -6.0], width: 0.043, centre: &[3.007, 2.672, 2.991, 2.949, 3.003] }, Hump { height: &[-42.9, -13.3, -35.6, -26.5, -42.8], width: 0.116, centre: &[3.39, 4.64, 2.78, 4.11, 4.43] }], cut: &[0.22, -0.51, 0.5, -1.47, 4.16, 5.7, 0.31, 0.42, -0.06, 2.21, -0.81, 0.2, 0.53, 1.68], level: &[7.9, 10.3, 2.6, 2.9, -6.7, -11.2, 0.1, -0.7, -6.4, -6.9, 0.9, 0.9, 2.31, 3.7], grain: Grain { depth: 0.4, places: 7, blend: false, apart: false, seed: 518 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 48: CLAVINEX
    Shape { loudness: 0.27, tilt: 0.52, even: -1.6, between: -60.0, slope: 12.0, humps: &[Hump { height: &[-11.1], width: 0.949, centre: &[4.01, 4.55, 4.81, 3.54, 4.16, 4.37, 4.14, 3.69, 3.81, 3.98, 3.66, 3.44, 4.08, 3.44, 4.05, 3.84, 3.83, 3.81] }, Hump { height: &[-9.9], width: 0.072, centre: &[5.457, 3.094, 1.29, 5.474, 5.228, 5.276, 5.777, 4.957, 7.092, 2.455, 4.251, 3.354, 4.154, 5.353, 3.215, 3.147, 2.18, 2.951] }], cut: &[0.16, 5.73, 3.65, 1.33, 2.37, 4.57, 6.0, 2.85, 2.85, 2.6, 5.49, 3.3, 2.49, 2.88, 2.03, 2.89, 2.53, 1.75], level: &[-2.9, -18.5, -12.6, -6.6, -9.4, -15.3, -18.5, -9.3, -7.4, -7.9, -15.9, -8.4, -9.4, -8.0, -8.0, -9.1, -8.6, -0.6], grain: Grain { depth: 0.29, places: 9, blend: false, apart: false, seed: 297 }, phase: Phase::Random, beat: None, sweep: None },
    // 49: TRANZGRUV 02
    Shape { loudness: 0.15, tilt: 0.79, even: 5.2, between: -0.5, slope: 1.37, humps: &[Hump { height: &[-36.9], width: 1.605, centre: &[4.0, 3.41, 4.22, 3.85, 3.65] }, Hump { height: &[-24.2], width: 0.248, centre: &[5.48, 3.13, 1.94, 0.73, 1.0] }], cut: &[2.96, 4.44, -1.19, -0.54, -0.05, -2.08, -0.87, -3.2, -2.06], level: &[-17.1, -25.2, -14.9, -15.7, -16.6, -8.1, -10.8, -1.5, -11.8], grain: Grain { depth: 0.33, places: 4, blend: false, apart: false, seed: 984 }, phase: Phase::Aligned, beat: Some(Beat { hits: 0b11010101000111001001010101000111, decay: 0.29, floor: -7.5, bright: -0.21 }), sweep: None },
    // 50: U B RANDOM
    Shape { loudness: 0.33, tilt: -0.03, even: 19.3, between: 13.3, slope: 4.96, humps: &[Hump { height: &[-43.3], width: 0.161, centre: &[3.05, 3.21, 3.29, 3.24, 3.21, 3.17, 3.26, 3.36, 3.61, 3.64, 2.62, 7.23, 7.5, 7.73, 3.64, 3.67, 0.94] }, Hump { height: &[-32.9], width: 0.126, centre: &[2.48, 2.53, 2.42, 2.46, 2.45, 2.47, 2.46, 2.54, 2.59, 2.62, 2.83, 3.66, 3.47, 2.07, -1.94, 3.61, 3.6] }, Hump { height: &[14.6, -28.4, -9.6, 39.3, 37.2], width: 0.046, centre: &[1.749, 1.728, 1.882, 2.003, 1.547] }, Hump { height: &[0.3, 34.3, 17.1, 39.6, -15.8], width: 0.102, centre: &[0.35, 0.35, 0.22, 0.01, 1.09] }, Hump { height: &[-6.7, -55.6, -56.1, 8.9, 1.2], width: 0.067, centre: &[3.69, 3.763, 3.839, 3.903, 3.947] }, Hump { height: &[33.8, -89.9, -39.5, 39.4, 25.5], width: 0.078, centre: &[1.249, 1.093, 1.548, 1.364, 1.729] }, Hump { height: &[-9.8, -71.9, -46.4, 19.0, -90.0], width: 0.424, centre: &[3.04, 1.25, 2.82, 2.92, 2.28] }, Hump { height: &[37.1, 40.0, -57.1, -2.5, 39.0], width: 0.04, centre: &[0.467, 0.313, 0.627, 0.1, 0.031] }, Hump { height: &[-9.5, -71.9, -20.7, -7.9, -37.3], width: 0.046, centre: &[3.462, 2.961, 2.841, 2.818, 4.668] }], cut: &[0.89, 0.18, -0.87, -1.3, -1.47, -1.62, -1.8, -1.83, -3.07, -8.47, -9.61, -1.01, 4.06, 2.82, 2.61, 2.39, 2.61], level: &[-32.5, -20.2, -3.0, -3.1, -5.2, -2.1, -3.9, -5.8, -3.4, -10.1, -26.1, -40.9, -62.2, -40.2, -39.9, -35.3, -41.9], grain: Grain { depth: 2.07, places: 8, blend: true, apart: false, seed: 181 }, phase: Phase::Spread, beat: None, sweep: None },
    // 51: STEP UP
    Shape { loudness: 0.46, tilt: 2.38, even: 4.8, between: -35.8, slope: 12.0, humps: &[Hump { height: &[-5.3], width: 0.136, centre: &[0.78, 0.8, 1.01, 1.48, 1.62, 1.88, 1.96, 2.12, 2.2, 2.46, 2.52, 2.67, 2.74, 2.83, 2.9, 2.93, 2.91] }, Hump { height: &[-17.9], width: 0.05, centre: &[-1.247, 0.794, 2.439, 1.07, -2.008, 10.012, 2.589, 1.834, 2.284, 2.631, 3.907, 1.826, 1.602, 2.531, 2.846, 2.288, 0.854] }, Hump { height: &[-16.6, 12.8, -23.3, -5.3, -1.7], width: 0.033, centre: &[0.298, -1.077, 0.111, -0.048, -0.027] }, Hump { height: &[-68.9, -49.2, -40.2, -40.7, -38.4], width: 1.033, centre: &[2.03, 2.43, 2.54, 2.75, 3.05] }, Hump { height: &[-46.5, -1.7, -19.8, -35.3, -36.6], width: 0.067, centre: &[0.797, 1.487, 1.831, 1.427, 1.628] }, Hump { height: &[-34.0, -18.4, -1.4, -27.1, -23.4], width: 0.034, centre: &[2.485, 2.418, 2.325, 2.282, 2.301] }, Hump { height: &[-32.8, -14.6, -32.3, -5.7, -9.7], width: 0.045, centre: &[2.899, 2.894, 2.916, 2.806, 3.03] }], cut: &[0.97, 1.09, 1.68, 1.74, -0.05, 0.22, 0.74, -0.06, 0.65, 0.02, 0.79, 0.7, 0.61, 0.07, 0.06, 0.99, 0.19], level: &[-0.5, -3.9, -4.6, -1.0, 0.1, -3.6, -5.4, -3.6, -6.0, -5.5, -6.0, -7.5, -6.2, -5.0, -5.4, -8.2, -8.1], grain: Grain { depth: 0.12, places: 8, blend: false, apart: false, seed: 591 }, phase: Phase::Spread, beat: None, sweep: None },
    // 52: REZ SQUARE
    Shape { loudness: 0.33, tilt: 0.46, even: -17.1, between: -45.8, slope: 4.81, humps: &[Hump { height: &[-1.5], width: 0.17, centre: &[5.36, 3.29, 2.24, 1.53, 1.36] }], cut: &[4.64, 4.14, 3.67, 2.96, 2.59, 2.11, 1.89, 1.85, 1.64], level: &[-11.4, -9.3, -7.6, -5.9, -5.0, -2.3, -5.6, -3.9, -1.7], grain: Grain { depth: 0.01, places: 128, blend: false, apart: false, seed: 409 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 53: GET EVEN
    Shape { loudness: 0.2, tilt: 2.52, even: 20.0, between: 13.7, slope: 11.59, humps: &[Hump { height: &[-33.8], width: 1.933, centre: &[3.08, 3.36, 2.23, 1.66, 1.08] }], cut: &[0.8, 0.76, 0.76, 0.41, 1.05, 0.93, 0.85, 0.81, 0.65], level: &[-6.9, -7.1, -6.3, -6.3, -6.5, -5.4, -5.0, -3.7, -3.0], grain: Grain { depth: 0.77, places: 32, blend: true, apart: false, seed: 63 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 54: POLYMOD SWEEP
    Shape { loudness: 0.23, tilt: 0.65, even: -1.2, between: -2.3, slope: 1.81, humps: &[Hump { height: &[-19.3], width: 0.672, centre: &[5.75, 5.39, 4.22, 3.59, 3.18] }, Hump { height: &[-21.3], width: 0.088, centre: &[8.098, 6.797, 3.189, 4.096, -10.587] }], cut: &[4.58, 3.78, 3.07, 2.6, 1.78, 1.6, 1.79, 1.39, 1.93], level: &[-8.2, -7.9, -6.3, -4.0, -2.4, -2.3, -2.6, -1.9, -3.3], grain: Grain { depth: 0.65, places: 16, blend: true, apart: false, seed: 802 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 55: ANALOG PAD X
    Shape { loudness: 0.56, tilt: 1.01, even: -1.6, between: -30.3, slope: 10.24, humps: &[Hump { height: &[-17.4], width: 1.298, centre: &[1.27, 1.32, 1.27, 1.58, 1.85] }], cut: &[0.73, -0.06, 0.81, 0.85, 1.36, 1.54, 0.62, 3.07, 1.61], level: &[-3.1, -0.3, -1.1, -3.9, -1.4, -5.1, -1.0, -8.8, -8.3], grain: Grain { depth: 0.38, places: 8, blend: true, apart: false, seed: 410 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 56: ORGAN XWAVE
    Shape { loudness: 0.49, tilt: -1.0, even: -7.8, between: 14.4, slope: 12.0, humps: &[Hump { height: &[-7.3], width: 0.16, centre: &[1.62, 1.33, 1.43, 1.67, 0.96] }], cut: &[0.46, 0.37, 0.37, 0.66, 0.87, 1.34, 1.38, 1.43, 1.45], level: &[-1.6, -1.5, -0.2, -1.3, -5.3, -11.3, -10.6, -8.6, -8.2], grain: Grain { depth: 0.05, places: 8, blend: false, apart: false, seed: 556 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 57: TRI SWEEP
    Shape { loudness: 0.51, tilt: 0.79, even: -41.4, between: -45.6, slope: 3.05, humps: &[Hump { height: &[-17.0], width: 1.043, centre: &[1.55, 2.33, 2.77, 2.87, 2.81] }, Hump { height: &[-9.9], width: 0.254, centre: &[-0.19, 0.82, 1.31, 1.58, 1.67] }], cut: &[0.23, 0.59, 1.21, 1.71, 2.29, 2.86, 3.27, 3.61, 3.67], level: &[-2.9, -2.0, -3.7, -5.2, -6.9, -8.3, -9.1, -9.7, -8.5], grain: Grain { depth: 0.11, places: 1, blend: false, apart: false, seed: 316 }, phase: Phase::Random, beat: None, sweep: None },
    // 58: BRAINIAC
    Shape { loudness: 0.27, tilt: 0.0, even: 17.9, between: -4.2, slope: 12.0, humps: &[Hump { height: &[25.0], width: 0.05, centre: &[1.458, 2.286, -0.62, 1.961, 1.622, 1.296, 2.343, 1.602, 3.437, 2.038, 0.091, 1.864, 2.048, 1.474, 1.684, 1.265, 3.188, 1.231] }, Hump { height: &[17.8], width: 0.39, centre: &[3.75, 1.43, 2.95, 0.85, 4.87, 5.04, 3.26, 5.77, 3.75, 2.63, 5.06, 4.75, 1.8, 4.28, 3.08, 4.47, 4.96, 4.25] }, Hump { height: &[19.0, 30.0, 19.3, 21.4, 31.3], width: 0.04, centre: &[2.726, 2.748, 2.736, 2.812, 2.816] }, Hump { height: &[-7.5, -73.7, 16.4, 17.8, 17.6], width: 0.221, centre: &[3.75, -0.96, 2.36, 1.64, 2.78] }, Hump { height: &[24.8, 35.7, 39.1, 19.8, 24.8], width: 0.059, centre: &[1.422, 1.657, 1.472, 1.863, 1.419] }], cut: &[2.62, 4.16, 10.06, -3.54, -0.92, 2.93, 0.82, -1.08, 4.85, 6.43, 3.49, 3.8, 5.59, 2.68, 5.16, 2.49, 8.3, 0.58], level: &[-30.6, -36.9, -35.6, -32.6, -33.9, -33.2, -40.0, -33.2, -47.9, -38.4, -29.1, -30.8, -36.7, -34.3, -33.8, -37.3, -33.8, -32.7], grain: Grain { depth: 3.81, places: 18, blend: false, apart: false, seed: 610 }, phase: Phase::Random, beat: None, sweep: None },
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
