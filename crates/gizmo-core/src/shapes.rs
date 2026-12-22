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
    seed: usize,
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
/// It replaces the partials. Pitches are in octaves above the fundamental.
struct Sweep {
    /// Where the fall begins, along the wave.
    top: &'static [f32],
    /// Where it ends, along the wave.
    low: &'static [f32],
    /// When it begins, as a part of the frame, along the wave.
    at: &'static [f32],
    /// How long the way back up takes, as a part of the frame, along the wave.
    rise: &'static [f32],
    curve: f32,
    /// Pulse where the frame loops.
    click: f32,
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
    /// Height in dB and width in octaves of the resonance.
    hump: [f32; 2],
    /// Low-pass corner along the wave, in octaves above the fundamental.
    cut: &'static [f32],
    /// Loudness along the wave, in dB.
    level: &'static [f32],
    /// Place of the resonance along the wave, in octaves above the fundamental.
    centre: &'static [f32],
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

/// Loudness in dB, corner and resonance at one place of the wave.
struct Place {
    level: f32,
    cut: f32,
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
            centre: along(self.centre, u),
        };
        if let Some(beat) = &self.beat {
            let step = u * 32.0;
            let last = (0..32).rfind(|&b| beat.hits >> b & 1 == 1 && b as f32 <= step);
            let hit = last.map_or(0.0, |b| (-beat.decay * (step - b as f32)).exp());
            p.level += beat.floor * (1.0 - hit);
            p.cut += beat.bright * hit;
            p.centre += beat.bright * hit;
        }
        p
    }

    fn body(&self, octave: f32, cut: f32, centre: f32) -> f32 {
        let fall = (2.0 * self.slope * (octave - cut))
            .clamp(-60.0, 60.0)
            .exp2();
        (-self.tilt * octave).exp2() / (1.0 + fall).sqrt()
            + gain(self.hump[0]) * (-((octave - centre) / self.hump[1]).powi(2)).exp()
    }

    /// One frame of `len` samples with `cycles` periods, `u` (0..1) of the way
    /// through the wave.
    pub fn frame(&self, u: f32, cycles: f32, len: usize) -> Vec<f32> {
        if let Some(sweep) = &self.sweep {
            return sweep.frame(u, cycles, len);
        }
        let Place { level, cut, centre } = self.place(u);
        let (level, even, between) = (gain(level), gain(self.even), gain(self.between));
        let grain = &self.grain;
        let at = u * grain.places as f32;
        let set = |n: usize| grain.seed * 256 + at as usize + n;
        let spread = (2.0 * grain.depth + 1.0).sqrt();
        let stands = |set, n| spread * hash(set, n).powf(grain.depth);
        let sine: Vec<f32> = (0..len)
            .map(|i| (TAU * i as f32 / len as f32).sin())
            .collect();
        let mut out = vec![0.0; len];
        for n in 1..=(len as f32 * 0.46) as usize {
            let h = n as f32 / cycles;
            let kind = if (h - h.round()).abs() >= 0.02 {
                between
            } else if h.round() as u32 & 1 == 0 {
                even
            } else {
                1.0
            };
            let mut a = level * kind * self.body(h.log2(), cut, centre);
            if grain.depth > 0.0 {
                let now = stands(set(0), n);
                let t = if grain.blend { at.fract() } else { 0.0 };
                a *= now + (stands(set(1), n) - now) * t;
            }
            if a < 1e-5 {
                continue;
            }
            let mut p = match self.phase {
                Phase::Spread => ((n * n / 3) & 1) * len / 2,
                Phase::Aligned => 0,
                Phase::Random => {
                    let set = if grain.blend {
                        grain.seed * 256
                    } else {
                        set(0)
                    };
                    (hash(set, n + 4096) * len as f32) as usize % len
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
        let (top, low) = (along(self.top, u), along(self.low, u));
        let (at, rise) = (along(self.at, u), along(self.rise, u).max(0.01));
        let mut out: Vec<f32> = (0..len)
            .map(|i| {
                let since = (i as f32 / len as f32 - at).rem_euclid(1.0);
                let down = since.powf(self.curve);
                let up = (1.0 - since) / rise;
                (top - (top - low) * down.min(up)).exp2() * cycles / len as f32
            })
            .collect();
        // Whole periods, so that the tone goes on where the frame loops.
        let turns: f32 = out.iter().sum();
        let fit = turns.round().max(1.0) / turns;
        let mut turn = 0.0;
        for (i, x) in out.iter_mut().enumerate() {
            turn = (turn + *x * fit).fract();
            let edge = i.min(len - i) as f32;
            *x = 0.8 * (TAU * turn).sin() + self.click * (-edge / 3.0).exp();
        }
        out
    }
}

#[rustfmt::skip]
const SHAPES: [Shape; 54] = [
    // 4: LONG GONG 2
    Shape { loudness: 0.34, tilt: 0.21, even: -60.0, between: 3.1, slope: 4.55, hump: [25.0, 1.15], cut: &[1.25, 2.72, 1.87, 3.92, 1.77, 2.46, 3.63, 2.57, 2.6], level: &[-42.8, -43.5, -42.3, -47.6, -38.5, -45.5, -45.7, -43.6, -43.2], centre: &[-0.8, -0.44, -0.95, -0.82, -1.01], grain: Grain { depth: 4.33, places: 1, blend: false, seed: 485 }, phase: Phase::Spread, beat: None, sweep: None },
    // 5: CHIME-X
    Shape { loudness: 0.44, tilt: 0.45, even: 6.5, between: -18.6, slope: 1.11, hump: [23.2, 0.27], cut: &[-3.13, -0.9, 3.06, 2.25, 3.08, 4.88, 3.91, 6.09, 4.23], level: &[-17.8, -11.0, -28.7, -28.4, -31.7, -33.2, -34.4, -34.7, -29.9], centre: &[-0.16, 0.92, 1.73, 1.54, 1.62], grain: Grain { depth: 0.9, places: 16, blend: true, seed: 89 }, phase: Phase::Random, beat: None, sweep: None },
    // 6: MIRROR-X
    Shape { loudness: 0.23, tilt: 0.4, even: 1.0, between: -6.2, slope: 12.0, hump: [-22.4, 0.89], cut: &[0.31, 4.47, 0.15, 3.46, 4.22, -1.02, 0.35, 2.92, 3.01], level: &[-10.5, -38.0, -2.5, -26.0, -45.9, -4.2, -17.9, -40.8, -23.0], centre: &[2.61, 2.39, 3.62, 1.75, 8.47], grain: Grain { depth: 8.43, places: 16, blend: true, seed: 537 }, phase: Phase::Spread, beat: None, sweep: None },
    // 7: SPARKLERS
    Shape { loudness: 0.38, tilt: -1.0, even: 6.7, between: 3.1, slope: 2.19, hump: [-1.3, 0.3], cut: &[2.36, -1.09, 3.19, 0.39, -1.51, -1.85, 0.02, 0.64, -2.86], level: &[-43.3, -18.7, -48.7, -26.9, -3.4, -2.9, -24.2, -22.6, -0.2], centre: &[2.73, 4.22, 3.07, 4.55, -0.92, -0.08, 3.68, 3.61, -4.69], grain: Grain { depth: 1.65, places: 9, blend: true, seed: 187 }, phase: Phase::Spread, beat: None, sweep: None },
    // 8: TUBULAR-X
    Shape { loudness: 0.3, tilt: -1.0, even: 20.0, between: 5.5, slope: 12.0, hump: [4.4, 0.39], cut: &[3.42, 3.21, 3.07, 3.16, 3.15, 3.13, 2.65, 3.21], level: &[-47.0, -47.1, -38.6, -40.2, -40.1, -40.4, -41.3, -39.0], centre: &[5.06, 4.91, 4.43, 4.67, 4.64, 4.49, 4.71, 4.23], grain: Grain { depth: 2.85, places: 4, blend: true, seed: 12 }, phase: Phase::Random, beat: None, sweep: None },
    // 9: BELL XWAVE 3
    Shape { loudness: 0.43, tilt: 1.26, even: -2.7, between: -22.5, slope: 12.0, hump: [-22.1, 0.6], cut: &[1.89, -0.02, -0.17, 2.58, 1.49, 2.03, 2.13, 2.12, 2.24], level: &[-7.7, -2.8, -9.4, -5.9, -3.1, -2.7, -6.3, -6.7, -12.7], centre: &[3.4, 3.81, 3.53, 3.61, 4.09], grain: Grain { depth: 1.08, places: 8, blend: true, seed: 989 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 10: BELL XWAVE 4
    Shape { loudness: 0.43, tilt: -0.61, even: 17.3, between: 8.0, slope: 9.36, hump: [25.0, 0.05], cut: &[3.05, 3.2, 3.43, 3.2, 2.73, 2.75, 2.83, 2.52, 1.23], level: &[-40.2, -42.5, -47.2, -46.2, -43.8, -44.6, -46.2, -47.0, -41.7], centre: &[0.63, 0.94, 0.97, 1.02, 0.99], grain: Grain { depth: 0.27, places: 16, blend: true, seed: 940 }, phase: Phase::Spread, beat: None, sweep: None },
    // 11: MULTI BELL
    Shape { loudness: 0.37, tilt: 0.91, even: -12.5, between: -1.3, slope: 9.23, hump: [-8.4, 0.17], cut: &[4.91, 4.18, 3.75, 4.32, 5.5, 5.5, 5.2, 4.88, 4.77], level: &[-3.8, -7.3, -8.7, -8.5, -6.5, -5.7, -6.4, -4.1, -5.7], centre: &[3.23, 3.15, 3.39, 3.7, 2.72], grain: Grain { depth: 1.85, places: 4, blend: true, seed: 635 }, phase: Phase::Random, beat: None, sweep: None },
    // 12: REZ LOOPS-2
    Shape { loudness: 0.57, tilt: 1.0, even: 0.0, between: 0.0, slope: 1.0, hump: [0.0, 1.0], cut: &[0.0], level: &[0.0], centre: &[0.0], grain: Grain { depth: 0.0, places: 1, blend: false, seed: 0 }, phase: Phase::Aligned, beat: None, sweep: Some(Sweep { top: &[4.89, 4.3, 4.22, 3.12, 3.32, 2.1, 0.93], low: &[1.07, 0.72, -1.02, -1.82, -1.84], at: &[0.31, 0.39, 0.68, 0.83, 1.05], rise: &[0.05, 0.02, 0.02, 0.02, 0.02], curve: 0.99, click: -0.12 }) },
    // 13: FAT SQUAREZ
    Shape { loudness: 0.43, tilt: 0.9, even: -56.4, between: 20.0, slope: 5.0, hump: [5.9, 0.27], cut: &[1.24, 1.61, 2.02, 2.76, 3.39, 3.5, 3.72, 4.56, 5.97], level: &[-29.5, -31.2, -33.5, -36.1, -36.1, -40.3, -42.4, -44.2, -48.6], centre: &[0.59, 1.57, 2.51, 3.6, 4.45], grain: Grain { depth: 0.28, places: 4, blend: false, seed: 626 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 14: SAW REZ SWEEP
    Shape { loudness: 0.34, tilt: 0.58, even: -0.1, between: -6.0, slope: 5.1, hump: [-3.4, 0.18], cut: &[5.6, 4.93, 4.11, 3.36, 3.01, 2.91, 2.77, 2.74, 2.8], level: &[-12.1, -10.0, -9.0, -7.5, -6.0, -5.6, -5.6, -5.6, -7.4], centre: &[-0.39, 3.68, 2.77, 2.54, 2.5], grain: Grain { depth: 0.14, places: 8, blend: false, seed: 366 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 15: TRANS BOY
    Shape { loudness: 0.27, tilt: 0.21, even: 0.0, between: -1.4, slope: 12.0, hump: [7.4, 0.23], cut: &[1.53, 1.77, 2.02, 2.6, 3.37, 3.4, 2.79, 4.33, 4.36], level: &[-8.7, -13.6, -14.0, -19.0, -18.9, -24.2, -25.5, -25.7, -33.4], centre: &[0.09, 1.6, 2.74, 3.64, 4.42], grain: Grain { depth: 0.41, places: 8, blend: true, seed: 412 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 16: QUITE ODD
    Shape { loudness: 0.46, tilt: 0.88, even: -58.2, between: -31.1, slope: 6.57, hump: [-16.8, 0.27], cut: &[4.88, 5.12, 4.39, 4.78, 4.46, 4.14, 3.87, 3.76, 3.56], level: &[-5.8, -5.7, -3.2, -5.0, -5.8, -4.3, -4.0, -3.9, -2.9], centre: &[5.86, 4.89, 4.09, 3.57, 3.52], grain: Grain { depth: 0.56, places: 32, blend: true, seed: 197 }, phase: Phase::Random, beat: None, sweep: None },
    // 17: STEPS REZ
    Shape { loudness: 0.23, tilt: 0.57, even: 0.2, between: -26.3, slope: 5.08, hump: [-4.9, 0.14], cut: &[5.06, 4.92, 5.01, 4.94, 4.53, 4.21, 4.22, 3.84, 3.86, 3.73, 3.3], level: &[-11.0, -10.4, -9.0, -8.0, -7.8, -6.2, -5.7, -4.8, -4.6, -4.7, -4.6], centre: &[5.83, 5.25, 4.94, 4.57, 4.19, 3.92, 3.8, 3.58, 3.47, 3.66, 3.26], grain: Grain { depth: 1.0, places: 1, blend: true, seed: 644 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 18: REZ SWEEP
    Shape { loudness: 0.58, tilt: 1.21, even: -1.8, between: -48.8, slope: 12.0, hump: [-29.0, 1.16], cut: &[5.96, 5.81, 5.61, 4.15, 3.33, 3.33, 3.4, 3.36, 3.27], level: &[-1.4, -2.0, -2.4, -1.6, -1.2, -1.3, -1.4, -1.4, -1.2], centre: &[2.26, 3.6, 3.15, 2.99, 2.91], grain: Grain { depth: 0.0, places: 2, blend: false, seed: 19 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 19: TINE XWAVE
    Shape { loudness: 0.34, tilt: -0.28, even: -1.4, between: -7.8, slope: 3.1, hump: [14.8, 1.52], cut: &[2.25, 4.59, 2.95, 2.5, 2.58, 2.34, 2.95, 2.95, 2.74], level: &[-11.6, -8.7, -13.1, -27.2, -23.4, -5.6, -8.5, -13.5, 0.8], centre: &[1.89, 0.65, 0.33, -3.03, 0.36], grain: Grain { depth: 0.52, places: 1, blend: false, seed: 436 }, phase: Phase::Spread, beat: None, sweep: None },
    // 20: REZ POP ATAKS
    Shape { loudness: 0.57, tilt: 1.0, even: 0.0, between: 0.0, slope: 1.0, hump: [0.0, 1.0], cut: &[0.0], level: &[0.0], centre: &[0.0], grain: Grain { depth: 0.0, places: 1, blend: false, seed: 0 }, phase: Phase::Aligned, beat: None, sweep: Some(Sweep { top: &[4.89, 4.3, 4.22, 3.12, 3.32, 2.1, 0.93], low: &[1.07, 0.72, -1.02, -1.82, -1.84], at: &[0.31, 0.39, 0.68, 0.83, 1.05], rise: &[0.05, 0.02, 0.02, 0.02, 0.02], curve: 0.99, click: -0.12 }) },
    // 21: VOWELS
    Shape { loudness: 0.24, tilt: -0.31, even: 3.2, between: 1.3, slope: 3.51, hump: [-18.9, 1.02], cut: &[1.55, 0.75, -0.15, 1.04, 0.87, 0.89, 0.4, -0.23, 0.06], level: &[-11.5, -7.2, -4.5, -8.3, -14.0, -15.6, -10.7, -12.4, -11.6], centre: &[3.11, 2.9, 2.68, 2.74, 3.1], grain: Grain { depth: 0.28, places: 32, blend: true, seed: 575 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 22: SYLLABLES
    Shape { loudness: 0.27, tilt: -0.12, even: 6.0, between: 2.5, slope: 4.4, hump: [-21.3, 2.39], cut: &[3.12, -0.06, 0.99, 0.69, 0.5, -0.11, 2.49, 0.62, 0.8], level: &[-21.3, -13.8, -11.3, -13.3, -9.5, -14.1, -20.4, -10.9, -8.4], centre: &[4.02, 4.1, 2.3, 4.97, 0.79], grain: Grain { depth: 0.5, places: 119, blend: true, seed: 13 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 23: VODER-X
    Shape { loudness: 0.42, tilt: 0.19, even: -1.6, between: -27.5, slope: 2.24, hump: [10.5, 0.44], cut: &[1.14, 0.47, 1.54, 2.11, 2.97, 2.54, 1.21, 1.14, 0.88], level: &[-10.1, -13.0, -14.5, -16.7, -20.6, -22.9, -14.9, -15.2, -21.0], centre: &[0.33, 0.02, 1.71, 1.24, 1.12], grain: Grain { depth: 0.29, places: 16, blend: false, seed: 378 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 24: TRANSWAVE AA
    Shape { loudness: 0.2, tilt: 0.29, even: -2.3, between: 2.6, slope: 4.65, hump: [-17.0, 0.29], cut: &[1.23, 2.58, 3.88, 1.31, 1.26, 1.3, 2.02, 1.22, 0.62], level: &[-9.3, -6.6, -25.5, -6.7, -15.7, -4.8, -7.0, 7.7, -4.8], centre: &[4.72, 3.99, 3.44, 5.01, 4.13], grain: Grain { depth: 0.18, places: 1, blend: true, seed: 786 }, phase: Phase::Spread, beat: None, sweep: None },
    // 25: TRANSWAVE AH
    Shape { loudness: 0.23, tilt: 0.33, even: -60.0, between: -2.6, slope: 12.0, hump: [-36.2, 0.73], cut: &[2.65, 1.96, 2.45, 2.14, 2.27, 3.85, 2.36, -0.08, 2.28], level: &[-6.2, -5.3, -4.2, -12.0, -10.1, -6.0, -5.0, -6.7, -5.3], centre: &[1.28, 4.61, 3.48, 4.01, 4.27], grain: Grain { depth: 2.27, places: 1, blend: true, seed: 886 }, phase: Phase::Spread, beat: None, sweep: None },
    // 26: TRANSWAVE EE
    Shape { loudness: 0.24, tilt: 2.2, even: -3.2, between: -11.1, slope: 11.96, hump: [-15.9, 0.05], cut: &[7.13, 5.68, 7.82, 7.64, 6.33, 6.31, 7.51, 7.98, 8.23], level: &[3.7, 9.6, 6.0, 5.5, -8.3, -9.0, -10.2, 6.0, 12.0], centre: &[3.5, 3.13, 3.21, 1.29, 4.46], grain: Grain { depth: 7.6, places: 1, blend: false, seed: 992 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 27: TRANSWAVE OO
    Shape { loudness: 0.23, tilt: -0.69, even: -60.0, between: 5.8, slope: 3.37, hump: [-21.7, 0.31], cut: &[0.16, 1.19, 0.54, 0.81, 0.42, 1.57, -1.03, 0.5, 0.56], level: &[-12.2, -24.7, -12.2, -15.2, -11.4, -12.2, -7.9, -12.2, -9.3], centre: &[3.43, 1.14, 1.93, 2.49, 1.46], grain: Grain { depth: 2.38, places: 1, blend: true, seed: 856 }, phase: Phase::Spread, beat: None, sweep: None },
    // 28: HARMONIX
    Shape { loudness: 0.43, tilt: 3.31, even: -0.6, between: -4.7, slope: 7.09, hump: [-5.9, 0.26], cut: &[2.61, 1.74, -0.33, 0.31, 0.36, 1.43, 0.92, 1.28, 7.36, 7.94], level: &[-15.0, -3.8, -6.2, 1.4, -1.9, -2.4, -8.2, 3.3, -16.7, 5.1], centre: &[5.28, 1.87, 3.03, 1.98, 2.46, 1.56, 2.37, 0.21, 3.12, 1.29], grain: Grain { depth: 0.77, places: 10, blend: false, seed: 645 }, phase: Phase::Random, beat: None, sweep: None },
    // 29: BASS REZ 2
    Shape { loudness: 0.21, tilt: 0.26, even: 0.6, between: -60.0, slope: 12.0, hump: [-26.6, 1.04], cut: &[4.81, 4.41, 4.41, 4.13, 3.99, 3.88, 3.71, 3.51, 3.39, 3.3, 3.18, 3.07, 3.01, 2.95, 2.88, 2.83, 2.78, 2.75, 2.79], level: &[-10.9, -10.0, -9.7, -8.5, -9.0, -8.8, -8.6, -8.3, -7.8, -8.1, -8.0, -8.1, -8.9, -8.3, -8.3, -8.5, -9.4, -8.8, -8.6], centre: &[4.2, 4.17, 3.91, 3.73, 3.82, 3.45, 3.52, 3.37, 3.44, 3.19, 3.05, 3.02, 3.2, 2.97, 3.08, 3.21, 2.92, 2.95, 2.73], grain: Grain { depth: 0.2, places: 9, blend: true, seed: 31 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 30: CYBORG
    Shape { loudness: 0.29, tilt: -1.0, even: 5.9, between: 1.8, slope: 3.33, hump: [14.2, 0.23], cut: &[-0.56, 0.51, 1.39, 1.26, 1.62, 1.75, 1.89, 1.9, 1.88], level: &[0.0, -14.6, -27.2, -26.8, -30.9, -33.9, -36.1, -38.7, -39.6], centre: &[-1.86, 1.6, 2.53, 3.24, 3.51], grain: Grain { depth: 1.95, places: 8, blend: true, seed: 864 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 31: TRANS E.PIANO
    Shape { loudness: 0.56, tilt: 1.08, even: -2.1, between: -0.5, slope: 12.0, hump: [-36.5, 1.03], cut: &[2.48, 2.21, 2.3, 2.6, 2.36, 2.59, 2.64, 2.68, 2.73], level: &[-1.5, -5.5, -3.4, -5.2, -3.4, -5.5, -6.4, -7.4, -3.7], centre: &[3.48, 3.47, 3.11, 3.91, 4.15], grain: Grain { depth: 0.29, places: 8, blend: true, seed: 312 }, phase: Phase::Spread, beat: None, sweep: None },
    // 32: FRANKENWAVE
    Shape { loudness: 0.44, tilt: 1.12, even: -1.0, between: -52.5, slope: 7.12, hump: [-10.1, 0.17], cut: &[4.27, 4.24, 4.69, 5.09, 5.87, 5.65, 5.93, 6.43, 6.41, 4.72, 5.55, 6.01, 4.94, 5.94, 5.74, 5.95, 5.78, 5.8, 4.31], level: &[-1.6, -4.2, -3.7, -2.3, -2.6, -5.2, -3.4, -5.2, -3.8, -8.6, -7.1, -6.7, -5.4, -5.1, -5.2, -4.6, -4.8, -3.5, -11.5], centre: &[1.58, 0.64, 1.16, 0.55, 1.62, 1.5, 1.93, 2.26, 2.22, 4.59, 2.54, 2.99, 3.15, -0.05, 1.29, -0.47, -0.65, -0.01, -0.03], grain: Grain { depth: 0.5, places: 9, blend: false, seed: 175 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 33: TRANZGRUV 04
    Shape { loudness: 0.06, tilt: -1.0, even: -46.7, between: 0.1, slope: 3.78, hump: [-5.4, 2.19], cut: &[-6.49, 3.44, -3.66, 2.7, -3.43, 2.17, 1.63, 0.88, 3.53], level: &[-20.7, -29.7, -7.3, -23.7, -17.7, -19.6, -14.1, -22.2, -27.6], centre: &[2.2, 0.02, 0.99, -2.31, 4.96], grain: Grain { depth: 0.61, places: 129, blend: false, seed: 761 }, phase: Phase::Random, beat: Some(Beat { hits: 0b00100101010100010010001101010111, decay: 1.44, floor: -23.0, bright: 0.47 }), sweep: None },
    // 34: LIGHT YEARS
    Shape { loudness: 0.31, tilt: 0.9, even: -4.3, between: -3.9, slope: 8.02, hump: [-18.9, 0.85], cut: &[3.97, 1.91, 1.23, 2.37, 0.29, 2.3, 5.85, 0.59, 0.41], level: &[-15.7, -12.7, -4.9, -5.5, -2.8, -20.4, -29.3, -11.5, -7.7], centre: &[3.06, 2.77, 2.78, 3.15, 2.48], grain: Grain { depth: 1.91, places: 16, blend: true, seed: 759 }, phase: Phase::Spread, beat: None, sweep: None },
    // 35: TRANZGRUV 05
    Shape { loudness: 0.04, tilt: -0.38, even: 6.9, between: 3.7, slope: 2.98, hump: [-7.7, 0.67], cut: &[-1.11, 3.67, 2.57, -2.12, -0.45, -0.57, -1.21, 4.56, 4.6], level: &[-12.7, -40.3, -18.4, -6.8, -15.7, -7.4, 1.8, -38.2, -26.4], centre: &[3.29, 2.79, 3.0, 3.1, -4.78], grain: Grain { depth: 4.07, places: 129, blend: true, seed: 490 }, phase: Phase::Spread, beat: Some(Beat { hits: 0b00110011000100010001000101010010, decay: 1.43, floor: -25.4, bright: 0.13 }), sweep: None },
    // 36: RAT BREATH X
    Shape { loudness: 0.23, tilt: 0.75, even: -25.7, between: -5.9, slope: 10.62, hump: [18.5, 0.14], cut: &[3.62, 2.82, 2.54, 4.36, 3.67, 3.9, 4.02, 3.75, 3.63], level: &[4.6, -16.3, -31.3, -17.2, -20.1, -27.8, -31.6, -24.9, -11.8], centre: &[-1.45, -0.84, -0.97, -0.29, -2.7], grain: Grain { depth: 0.48, places: 1, blend: false, seed: 159 }, phase: Phase::Spread, beat: None, sweep: None },
    // 37: PULSEWAVEMOD
    Shape { loudness: 0.44, tilt: 0.96, even: 0.7, between: -0.2, slope: 6.53, hump: [-1.9, 0.46], cut: &[5.1, 5.16, 5.27, 5.3, 5.23, 5.36, 5.37, 5.55, 5.63], level: &[-9.1, -9.3, -9.8, -10.3, -9.4, -11.1, -11.1, -12.5, -13.3], centre: &[-1.55, 0.44, -0.66, 1.11, 1.71], grain: Grain { depth: 0.5, places: 8, blend: true, seed: 689 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 38: SAMPLE & HOLD
    Shape { loudness: 0.45, tilt: 1.16, even: 0.8, between: 13.3, slope: 12.0, hump: [-28.5, 0.19], cut: &[5.66, 5.72, 5.07, 5.18, 5.35, 4.57, 4.74, 6.43, 1.99], level: &[-5.9, -2.6, -7.2, -1.6, -3.3, -1.4, -4.6, -2.8, -2.1], centre: &[1.31, 5.72, 5.8, 5.18, 3.28, 4.79, 6.12, 2.03, 5.87], grain: Grain { depth: 0.46, places: 9, blend: false, seed: 201 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 39: GREEN TRANCE
    Shape { loudness: 0.28, tilt: 0.65, even: 6.2, between: 4.4, slope: 11.99, hump: [-14.9, 1.01], cut: &[1.45, 2.57, 3.16, 2.11, 1.26, 0.53, -0.05, 0.51, 0.97], level: &[-18.7, -15.6, -15.1, -12.7, -11.0, -18.9, -13.6, -13.7, -13.8], centre: &[2.68, 3.4, 3.27, 2.4, 3.26], grain: Grain { depth: 0.55, places: 2, blend: false, seed: 869 }, phase: Phase::Spread, beat: None, sweep: None },
    // 40: YELLOW TRANCE
    Shape { loudness: 0.35, tilt: -1.0, even: 5.5, between: -3.7, slope: 2.39, hump: [9.0, 0.09], cut: &[0.48, 0.7, 0.65, 1.44, 1.22, 0.91, 1.17, 1.74, 2.35], level: &[-17.1, -17.7, -16.6, -28.7, -27.3, -22.2, -22.3, -29.3, -39.0], centre: &[2.02, 1.91, 2.62, 2.44, 2.39], grain: Grain { depth: 4.88, places: 1, blend: true, seed: 671 }, phase: Phase::Random, beat: None, sweep: None },
    // 41: COLOR WHEEL
    Shape { loudness: 0.35, tilt: 0.47, even: 0.3, between: -19.0, slope: 1.31, hump: [21.1, 0.54], cut: &[6.93, 6.86, 4.14, 7.3, 4.97, 4.49, 5.19, 5.12, 4.97], level: &[-27.4, -23.5, -22.3, -25.9, -25.1, -20.5, -23.9, -25.0, -22.2], centre: &[1.11, 1.09, 1.18, 0.5, 0.57], grain: Grain { depth: 0.58, places: 8, blend: true, seed: 664 }, phase: Phase::Spread, beat: None, sweep: None },
    // 43: TRAN-REZ BASS
    Shape { loudness: 0.47, tilt: -0.81, even: 2.2, between: 0.7, slope: 8.95, hump: [11.9, 0.97], cut: &[0.46, 0.48, 0.71, 0.86, 1.04, 1.32, 1.54, 1.77, 1.96], level: &[-11.2, -14.3, -15.9, -17.2, -19.2, -20.7, -21.8, -23.3, -24.1], centre: &[-1.66, -0.95, -0.59, -0.61, -0.89], grain: Grain { depth: 0.0, places: 16, blend: true, seed: 652 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 44: ANA BS XWAVE
    Shape { loudness: 0.18, tilt: 0.29, even: 14.0, between: 5.1, slope: 7.78, hump: [-3.6, 0.55], cut: &[3.91, 3.32, 4.64, 1.75, 1.44, 2.46, 4.32, 3.62, 3.37], level: &[-13.0, -10.1, -13.6, -20.7, -21.1, -7.9, -13.6, -14.9, 6.2], centre: &[2.23, 2.3, 2.31, 1.99, 2.21], grain: Grain { depth: 0.0, places: 1, blend: false, seed: 722 }, phase: Phase::Spread, beat: None, sweep: None },
    // 45: TRANZGRUV 09
    Shape { loudness: 0.14, tilt: 0.19, even: 1.9, between: 0.8, slope: 6.11, hump: [9.3, 0.25], cut: &[4.46, 4.56, 3.77, 4.53, 4.27, 4.23, 4.32, 4.25, 4.12], level: &[-21.8, -16.7, -35.3, -27.5, -27.5, -18.0, -19.8, -30.0, -21.2], centre: &[3.24, 1.9, 2.08, 2.08, 2.12], grain: Grain { depth: 1.62, places: 32, blend: false, seed: 92 }, phase: Phase::Aligned, beat: Some(Beat { hits: 0b01100111100010000111011100110110, decay: 1.34, floor: -6.7, bright: -0.17 }), sweep: None },
    // 46: TRANZGRUV 10
    Shape { loudness: 0.12, tilt: 0.91, even: -3.5, between: -4.3, slope: 1.0, hump: [-21.2, 1.04], cut: &[0.37, 2.27, 0.85, 4.9, -0.08, 8.15, 7.53, -1.07, 3.6], level: &[2.5, -16.2, -4.5, -14.1, -9.7, -16.1, -13.1, -2.4, -20.7], centre: &[4.1, 4.46, 3.87, 4.13, 4.19], grain: Grain { depth: 2.63, places: 119, blend: true, seed: 778 }, phase: Phase::Aligned, beat: Some(Beat { hits: 0b10000010000000110000001000000000, decay: 0.7, floor: -9.4, bright: 0.27 }), sweep: None },
    // 47: STEPS
    Shape { loudness: 0.45, tilt: 0.63, even: -9.6, between: 20.0, slope: 12.0, hump: [-23.5, 1.47], cut: &[1.38, -0.44, 0.49, -1.2, 3.08, 5.23, 0.07, 1.22, 1.11, 2.27, 0.54, 1.4, 0.85, 1.19], level: &[-0.5, 5.6, -0.1, 6.0, -8.0, -16.2, -1.7, -5.3, -7.6, -9.8, -1.5, -2.5, -1.4, 5.3], centre: &[3.15, 2.31, 2.66, 2.61, 4.38, 2.57, 3.02, 3.48, 3.15, 4.12, 3.18, 3.04, 2.58, 1.59], grain: Grain { depth: 0.5, places: 7, blend: false, seed: 518 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 48: CLAVINEX
    Shape { loudness: 0.27, tilt: 0.46, even: -0.7, between: -52.2, slope: 12.0, hump: [-11.0, 0.91], cut: &[0.32, 5.47, 4.03, 1.95, 2.21, 4.96, 5.8, 2.83, 2.77, 2.74, 5.52, 2.28, 2.79, 2.63, 2.09, 2.64, 2.5, 2.14], level: &[-3.1, -19.5, -15.6, -11.8, -6.3, -20.1, -19.2, -9.5, -9.2, -7.7, -16.4, -9.2, -10.6, -7.2, -8.9, -10.5, -8.5, -0.5], centre: &[4.02, 4.24, 5.01, 3.61, 4.06, 4.42, 3.62, 3.96, 3.77, 3.73, 3.73, 3.46, 4.04, 3.47, 3.81, 3.82, 3.67, 3.36], grain: Grain { depth: 0.4, places: 9, blend: false, seed: 297 }, phase: Phase::Random, beat: None, sweep: None },
    // 49: TRANZGRUV 02
    Shape { loudness: 0.16, tilt: 0.59, even: 6.9, between: 2.6, slope: 1.56, hump: [-33.5, 1.49], cut: &[3.25, 3.84, -0.53, 0.56, 0.6, -1.54, -0.67, -2.25, -1.22], level: &[-21.7, -29.0, -20.4, -20.7, -22.9, -12.6, -13.5, -5.7, -18.1], centre: &[3.59, 2.94, 3.71, 3.52, 3.62], grain: Grain { depth: 0.19, places: 4, blend: false, seed: 136 }, phase: Phase::Spread, beat: Some(Beat { hits: 0b11010101000111011001010111001111, decay: 0.34, floor: -9.0, bright: -0.05 }), sweep: None },
    // 50: U B RANDOM
    Shape { loudness: 0.33, tilt: 0.81, even: 6.9, between: 3.6, slope: 7.47, hump: [-21.5, 0.91], cut: &[1.67, 0.13, 0.75, -1.02, -2.0, -0.96, 3.83, 3.92, 3.65], level: &[-16.1, -9.5, -12.0, -11.4, -8.9, -7.4, -25.4, -19.5, -18.7], centre: &[2.8, 2.41, 2.24, 2.65, 0.5], grain: Grain { depth: 1.76, places: 8, blend: true, seed: 181 }, phase: Phase::Spread, beat: None, sweep: None },
    // 51: STEP UP
    Shape { loudness: 0.47, tilt: 2.71, even: -0.8, between: -0.9, slope: 12.0, hump: [-1.3, 0.18], cut: &[0.89, 1.96, 0.32, 0.17, 0.01, -0.05, 3.79, -0.3, 3.62], level: &[-7.0, -1.7, -4.6, -7.6, -5.9, -8.7, -13.4, -9.9, -13.5], centre: &[0.65, 1.62, 2.31, 2.75, 2.95], grain: Grain { depth: 0.42, places: 8, blend: false, seed: 591 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 52: REZ SQUARE
    Shape { loudness: 0.36, tilt: 0.43, even: -17.3, between: -25.8, slope: 4.9, hump: [-2.6, 0.16], cut: &[4.51, 4.15, 3.55, 2.92, 2.58, 2.06, 1.88, 1.84, 1.63], level: &[-12.4, -10.0, -8.0, -5.7, -4.5, -2.2, -5.5, -3.8, -2.8], centre: &[5.33, 3.35, 2.22, 1.49, 1.4], grain: Grain { depth: 0.0, places: 1, blend: true, seed: 933 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 53: GET EVEN
    Shape { loudness: 0.44, tilt: 2.81, even: 20.0, between: 20.0, slope: 12.0, hump: [-35.2, 1.56], cut: &[0.82, 0.81, 0.76, 0.55, 1.1, 1.02, 0.95, 0.86, 0.76], level: &[-5.7, -5.1, -4.7, -5.0, -5.6, -5.2, -4.4, -3.4, -2.8], centre: &[3.06, 3.2, 2.96, 2.28, 1.96], grain: Grain { depth: 0.71, places: 32, blend: true, seed: 63 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 54: POLYMOD SWEEP
    Shape { loudness: 0.34, tilt: 0.56, even: -0.7, between: 6.4, slope: 1.56, hump: [-16.8, 0.44], cut: &[3.8, 3.0, 2.71, 1.66, 1.71, 1.12, 1.44, 0.79, 1.31], level: &[-10.4, -8.3, -6.3, -4.9, -3.1, -2.0, -2.8, -1.6, -2.6], centre: &[5.46, 4.6, 3.93, 3.58, 3.19], grain: Grain { depth: 0.53, places: 16, blend: true, seed: 384 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 55: ANALOG PAD X
    Shape { loudness: 0.56, tilt: 1.21, even: -1.4, between: -44.7, slope: 11.62, hump: [-17.1, 1.29], cut: &[0.85, -0.04, 0.84, 0.88, 1.49, 1.56, 0.72, 3.51, 1.67], level: &[-3.9, -1.4, -1.5, -4.6, -1.5, -4.8, -1.7, -8.9, -8.7], centre: &[1.21, 1.35, 1.11, 1.47, 1.79], grain: Grain { depth: 0.29, places: 8, blend: true, seed: 410 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 56: ORGAN XWAVE
    Shape { loudness: 0.49, tilt: -1.0, even: -7.7, between: -36.9, slope: 11.99, hump: [-7.6, 0.16], cut: &[0.36, 0.39, 0.38, 0.7, 0.86, 1.37, 1.37, 1.43, 1.44], level: &[-1.5, -1.9, -0.3, -1.4, -4.7, -11.9, -10.9, -8.8, -8.3], centre: &[1.65, 1.31, 1.44, 1.64, 1.01], grain: Grain { depth: 0.05, places: 8, blend: false, seed: 761 }, phase: Phase::Aligned, beat: None, sweep: None },
    // 57: TRI SWEEP
    Shape { loudness: 0.51, tilt: 0.86, even: -40.0, between: -43.8, slope: 2.8, hump: [-18.3, 1.1], cut: &[0.49, 0.69, 1.05, 1.46, 2.19, 3.09, 3.57, 3.42, 3.74], level: &[-0.7, 0.0, -1.8, -3.4, -5.1, -6.6, -7.3, -7.4, -6.7], centre: &[1.5, 2.29, 2.7, 2.53, 2.77], grain: Grain { depth: 0.0, places: 4, blend: true, seed: 330 }, phase: Phase::Random, beat: None, sweep: None },
    // 58: BRAINIAC
    Shape { loudness: 0.28, tilt: 0.19, even: 12.1, between: -7.4, slope: 3.42, hump: [21.4, 0.07], cut: &[4.63, 3.41, 4.94, 3.04, 2.58, 4.74, 3.64, 3.8, 5.22, 3.89, 3.69, 3.91, 4.12, 3.58, 4.6, 4.36, 5.06, 3.42], level: &[-19.0, -27.6, -29.8, -14.2, -22.8, -28.1, -22.8, -28.4, -34.5, -26.6, -19.1, -19.8, -23.7, -21.2, -22.1, -25.8, -20.3, -17.2], centre: &[1.52, 2.19, -0.26, 1.94, 1.62, 0.91, 1.64, 1.39, 3.49, 2.22, 1.53, 1.64, 1.8, 1.52, 1.63, 1.9, 3.45, 2.15], grain: Grain { depth: 5.04, places: 18, blend: false, seed: 610 }, phase: Phase::Spread, beat: None, sweep: None },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shape_makes_a_sound_that_loops() {
        for shape in &SHAPES {
            for u in [0.01, 0.5, 0.99] {
                let x = shape.frame(u, 2.0, 200);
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
            assert!((x[0] - x[3519]).abs() < 0.3, "loops at {u}");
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
            hump: [-60.0, 1.0],
            cut: &[5.0],
            level: &[0.0],
            centre: &[1.0],
            grain: Grain {
                depth: 2.0,
                places: 2,
                blend,
                seed: 1,
            },
            phase: Phase::Aligned,
            beat: None,
            sweep: None,
        };
        let same = |s: &Shape| s.frame(0.1, 1.0, 100) == s.frame(0.4, 1.0, 100);
        assert!(same(&shape(false)) && !same(&shape(true)));
    }
}
