//! Procedural replacement for the Fizmo wave ROM.
//!
//! The 4 MB sample ROM is not part of the OS update and is not distributed.
//! The wave *directory* is: it sits in the operating system and gives every
//! wave's address, loop, frame length and tuning. [`synthesize`] reads that
//! directory from the user's OS file and fills each region with newly generated
//! audio, so the unmodified firmware finds in-tune, loopable material exactly
//! where it expects it. The generated audio is dedicated to the public domain
//! (CC0 1.0); it is original and does not reproduce Ensoniq's recordings.

use std::collections::BTreeMap;
use std::f32::consts::{PI, TAU};

use crate::otto48::ROM_WORDS;

const DIRECTORY: usize = 0x1_8F78;
const RECORDS: usize = 171;
/// Per multisample: identifying checksum, then the first directory record.
const CHECKSUMS: usize = 0x1_9D48;
const FIRST_RECORD: usize = 0x1_9DD8;
const GROUPS: usize = 72;
/// Waves selectable from the panel, numbered from 1.
pub const WAVES: usize = 58;

/// One keyzone of a wave.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zone {
    pub top_key: u8,
    /// Low three bits: playback mode. 6 is a transwave, 0 a one-shot.
    pub mode: u8,
    /// Period in samples of the zone's fundamental.
    pub period: f32,
    pub start: usize,
    pub loop_start: usize,
    pub end: usize,
}

impl Zone {
    /// Words per transwave frame, if this zone is one.
    #[must_use]
    pub const fn frame(&self) -> Option<usize> {
        if self.mode & 7 == 6 && self.start > self.loop_start {
            Some(self.start - self.loop_start)
        } else {
            None
        }
    }
}

/// Reads the wave directory: zones grouped by panel wave.
///
/// Returns `None` if the image does not carry the directory of OS 1.10.
#[must_use]
pub fn directory(flash: &[u8]) -> Option<Vec<Vec<Zone>>> {
    let word = |a: usize| {
        flash
            .get(a..a + 2)
            .map(|b| u16::from_be_bytes([b[0], b[1]]))
    };
    let long = |a: usize| {
        flash
            .get(a..a + 4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    let zone = |r: usize| -> Option<Zone> {
        let a = DIRECTORY + 16 * r;
        let tune = f32::from(word(a + 2)? as i16);
        // Pitch is 256 units per semitone; the root key plays at the native rate.
        let root = (1741.0 - tune) / 256.0;
        let at = |o| long(a + o).map(|v| (v >> 4) as usize);
        let z = Zone {
            top_key: flash[a],
            mode: flash[a + 1],
            period: 44_100.0 / (440.0 * ((root - 69.0) / 12.0).exp2()),
            start: at(4)?,
            loop_start: at(8)?,
            end: at(12)?,
        };
        (z.start < z.end && z.loop_start < z.end && z.end < ROM_WORDS).then_some(z)
    };
    let mut waves = Vec::with_capacity(WAVES);
    for g in 0..GROUPS {
        if word(CHECKSUMS + 2 * g)? == 0 {
            continue;
        }
        let mut zones = Vec::new();
        for r in usize::from(word(FIRST_RECORD + 2 * g)?)..RECORDS {
            zones.push(zone(r)?);
            if zones.last()?.top_key == 127 {
                break;
            }
        }
        waves.push(zones);
    }
    (waves.len() == WAVES).then_some(waves)
}

/// Deterministic noise in -1..1.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / 2_147_483_648.0 - 1.0
    }

    fn unit(&mut self) -> f32 {
        self.next() * 0.5 + 0.5
    }
}

/// Stable pseudo-random value in 0..1 for a pair of integers.
fn hash(a: usize, b: usize) -> f32 {
    let mut n =
        Noise((a as u32).wrapping_mul(0x9E37_79B9) ^ (b as u32).wrapping_mul(0x85EB_CA6B) | 1);
    n.next();
    n.next();
    n.unit()
}

/// Amplitude of a partial at `h` times the fundamental, `u` of the way through
/// the wave (0..1).
type Spectrum = fn(h: f32, u: f32) -> f32;

fn bump(x: f32, centre: f32, width: f32) -> f32 {
    (-((x - centre) / width).powi(2)).exp()
}

/// Sawtooth through a resonant low-pass at `cut` harmonics.
fn swept(h: f32, cut: f32, q: f32) -> f32 {
    let r = h / cut.max(0.5);
    let gain = 1.0 / ((1.0 - r * r).powi(2) + (r / q).powi(2)).sqrt();
    gain.min(q) / h * if r > 1.0 { 1.0 / r } else { 1.0 }
}

fn odd(h: f32) -> f32 {
    if h as u32 & 1 == 1 { 1.0 } else { 0.0 }
}

/// Vowel spectrum: three formants over a glottal slope, at a 110 Hz fundamental.
fn vowel(h: f32, f: [f32; 3]) -> f32 {
    let hz = h * 110.0;
    let peaks = bump(hz, f[0], 130.0) + 0.6 * bump(hz, f[1], 170.0) + 0.35 * bump(hz, f[2], 260.0);
    (0.03 + peaks) / h.sqrt()
}

const VOWELS: [[f32; 3]; 5] = [
    [730.0, 1090.0, 2440.0],
    [530.0, 1840.0, 2480.0],
    [270.0, 2290.0, 3010.0],
    [570.0, 840.0, 2410.0],
    [300.0, 870.0, 2240.0],
];

fn morph(points: &[[f32; 3]], u: f32) -> [f32; 3] {
    let x = u * (points.len() - 1) as f32;
    let i = (x as usize).min(points.len() - 2);
    let t = x - i as f32;
    core::array::from_fn(|k| points[i][k] * (1.0 - t) + points[i + 1][k] * t)
}

/// Decaying struck-metal partials; `ratios` need not be integers.
fn struck(h: f32, u: f32, ratios: &[f32], decay: f32) -> f32 {
    ratios
        .iter()
        .enumerate()
        .map(|(i, &r)| bump(h, r, 0.04) * (-(i as f32) * decay * u).exp() / (1.0 + 0.35 * i as f32))
        .sum()
}

/// Random spectrum that changes at each of `steps` points.
fn stepped(h: f32, u: f32, steps: f32, seed: usize) -> f32 {
    let s = (u * steps) as usize;
    let v = hash(seed + s, h as usize);
    v * v * v / h.sqrt()
}

/// Random spectra blending smoothly from one to the next.
fn drifting(h: f32, u: f32, steps: f32, seed: usize, tilt: f32) -> f32 {
    let x = u * steps;
    let (s, t) = (x as usize, x.fract());
    let at = |i| hash(seed + i, h as usize).powi(2);
    (at(s) * (1.0 - t) + at(s + 1) * t) / h.powf(tilt)
}

const BELL: [f32; 7] = [0.5, 1.0, 1.2, 1.5, 2.0, 2.67, 4.0];
const GONG: [f32; 9] = [1.0, 1.36, 1.72, 2.05, 2.5, 3.1, 3.77, 4.9, 6.2];
const TUBE: [f32; 7] = [1.0, 2.76, 4.07, 5.4, 6.8, 8.93, 11.2];

/// How a panel wave (from 1) is generated. Wave 3 is the drum map.
fn recipe(wave: usize) -> Spectrum {
    match wave {
        1 => |h, _| 1.0 / h,
        2 => |h, _| odd(h) / h,
        4 => |h, u| struck(h, u, &GONG, 0.7),
        5 => |h, u| struck(h, u, &[1.0, 2.0, 3.01, 5.0, 7.0, 9.0], 0.9),
        6 => |h, u| bump(h, 1.0 + 14.0 * (1.0 - (2.0 * u - 1.0).abs()), 1.6) + 0.3 / h,
        7 => |h, u| {
            if h < 2.0 {
                0.4
            } else {
                stepped(h, u, 48.0, 700) * 1.8 * (h / 8.0).min(1.0)
            }
        },
        8 => |h, u| struck(h, u, &TUBE, 1.1),
        9 => |h, u| struck(h, u, &BELL, 0.8),
        10 => |h, u| struck(h, u, &[1.0, 2.0, 2.4, 3.0, 4.0, 5.33, 8.0], 1.0),
        11 => |h, u| {
            struck(
                h,
                u,
                &[1.0, 1.5, 2.0, 3.0, 4.5, 6.0],
                0.4 + 0.6 * (u * 5.0).fract(),
            )
        },
        12 => |h, u| swept(h, 2.0 + 22.0 * (1.0 - (u * 8.0).fract()), 7.0),
        13 => |h, u| odd(h) * swept(h, 3.0 + 40.0 * u, 1.2),
        14 => |h, u| swept(h, 1.0 * 40f32.powf(1.0 - u), 6.0),
        15 => |h, u| odd(h) * swept(h, 30f32.powf(u), 3.0) + 0.2 * bump(h, 2.0, 0.5),
        16 => |h, u| odd(h) / h.powf(0.4 + 1.6 * u),
        17 => |h, u| swept(h, 2.0 + (u * 12.0).floor() * 2.5, 8.0),
        18 => |h, u| swept(h, 48f32.powf(u), 9.0),
        19 => |h, u| {
            bump(h, 1.0, 0.3)
                + (0.6 * bump(h, 14.0, 0.8) + 0.3 * bump(h, 3.0, 0.4)) * (-3.0 * u).exp()
        },
        20 => |h, u| swept(h, 1.0 + 30.0 * (-4.0 * u).exp(), 6.0),
        21 => |h, u| vowel(h, morph(&VOWELS, u)),
        22 => |h, u| {
            vowel(h, VOWELS[(u * 14.99) as usize * 7 % 5])
                * (0.35 + 0.65 * (PI * (u * 15.0).fract()).sin())
        },
        23 => |h, u| {
            odd(h) * 0.4 * vowel(h, morph(&VOWELS, u))
                + vowel(h, morph(&[VOWELS[2], VOWELS[4], VOWELS[1]], u))
        },
        24 => |h, u| {
            vowel(
                h,
                morph(&[[660.0, 1720.0, 2410.0], [620.0, 1650.0, 2380.0]], u),
            )
        },
        25 => |h, u| vowel(h, morph(&[VOWELS[0], [700.0, 1150.0, 2500.0]], u)),
        26 => |h, u| vowel(h, morph(&[VOWELS[2], [290.0, 2200.0, 3050.0]], u)),
        27 => |h, u| vowel(h, morph(&[VOWELS[4], [320.0, 820.0, 2200.0]], u)),
        28 => |h, u| bump(h, 1.0 + (u * 24.0).floor(), 0.5) + 0.35 * bump(h, 1.0, 0.4),
        29 => |h, u| swept(h, 24.0 * (-3.0 * u).exp() + 1.5, 5.0),
        30 => |h, u| drifting(h, u, 9.0, 3000, 0.4) * bump(h, 6.0 + 10.0 * u, 9.0),
        31 => |h, u| {
            bump(h, 1.0, 0.3)
                + 0.5 * (-1.5 * u).exp() * bump(h, 2.0, 0.4)
                + 0.35 * (-4.0 * u).exp() * bump(h, 7.0, 1.2)
        },
        32 => |h, u| stepped(h, u, 16.0, 3200),
        33 => |h, u| {
            swept(
                h,
                [3.0, 14.0, 6.0, 24.0, 4.0, 10.0, 30.0, 5.0][(u * 7.99) as usize],
                5.0,
            )
        },
        34 => |h, u| drifting(h, u, 24.0, 3400, 0.8),
        35 => |h, u| odd(h) * swept(h, [20.0, 4.0, 12.0, 3.0][(u * 15.99) as usize % 4], 4.0),
        36 => |h, u| drifting(h, u, 60.0, 3600, 0.2) * bump(h, 14.0, 9.0) + 0.2 / h,
        37 => |h, u| (PI * h * (0.5 - 0.46 * u)).sin().abs() / h,
        38 => |h, u| swept(h, 2.0 + 28.0 * hash(3800, (u * 32.0) as usize), 6.0),
        39 => |h, u| drifting(h, u, 12.0, 3900, 0.7) * bump(h, 4.0 + 12.0 * u, 7.0),
        40 => |h, u| drifting(h, u, 12.0, 4000, 0.4) * bump(h, 16.0 - 12.0 * u, 7.0),
        41 => |h, u| {
            bump(h, 3.0 + 9.0 * (0.5 - 0.5 * (TAU * u).cos()), 2.0)
                + bump(h, 16.0 * u, 1.2)
                + 0.4 / h
        },
        42 => |h, _| bump(h, 1.0, 0.2),
        43 => {
            |h, u| odd(h) * swept(h, 1.5 + 20.0 * (1.0 - u).powi(2), 8.0) + 0.4 * bump(h, 1.0, 0.3)
        }
        44 => |h, u| swept(h, 2.0 + 16.0 * (-2.5 * u).exp(), 2.5),
        45 => |h, u| {
            if (u * 16.0) as u32 & 1 == 0 {
                swept(h, 18.0, 3.0)
            } else {
                0.6 * vowel(h, VOWELS[(u * 15.99) as usize % 5])
            }
        },
        46 => |h, u| {
            if (u * 8.0) as u32 & 1 == 0 {
                odd(h) / h
            } else {
                stepped(h, u, 8.0, 4600)
            }
        },
        47 => |h, u| {
            if h <= 1.0 + (u * 16.0).floor() {
                1.0 / h.sqrt()
            } else {
                0.0
            }
        },
        48 => |h, u| (PI * h * 0.12).sin().abs() / h.sqrt() * (-(h / 20.0) * 3.0 * u).exp(),
        49 => |h, u| {
            swept(
                h,
                [24.0, 6.0, 6.0, 16.0, 3.0, 12.0][(u * 11.99) as usize % 6],
                6.0,
            )
        },
        50 => |h, u| stepped(h, u, 64.0, 5000),
        51 => |h, u| bump(h, 1.0 + (u * 12.0).floor(), 0.7) + 0.5 * bump(h, 1.0, 0.3) + 0.15 / h,
        52 => |h, u| odd(h) * swept(h, 40f32.powf(1.0 - u), 9.0),
        53 => |h, u| {
            if h as u32 & 1 == 0 {
                (0.2 + 0.8 * u) / h
            } else {
                (1.0 - 0.9 * u) / h
            }
        },
        54 => |h, u| (PI * h * u * 1.7).cos().abs() * (1.0 / h.sqrt()) * bump(h, 0.0, 24.0),
        55 => |h, u| 1.0 / h * (0.55 + 0.45 * (TAU * (u + h * 0.17)).sin()),
        56 => |h, u| {
            [1.0, 2.0, 3.0, 4.0, 6.0, 8.0]
                .iter()
                .enumerate()
                .map(|(i, &r)| bump(h, r, 0.2) * (0.25 + 0.75 * bump(u * 6.0, i as f32, 1.6)))
                .sum()
        },
        57 => |h, u| odd(h) / (h * h) * (1.0 + h * u),
        _ => |h, u| struck(h, u, &GONG, 0.3) + stepped(h, u, 18.0, 5800) * 0.7,
    }
}

/// Renders one drum hit; `kind` counts keyzones upwards from the lowest.
fn drum(kind: usize, i: usize, len: usize, noise: &mut Noise, state: &mut [f32; 3]) -> f32 {
    let t = i as f32 / 44_100.0;
    let fade = ((len - i) as f32 / 256.0).min(1.0);
    let n = noise.next();
    // One-pole split of the noise into low and high bands.
    state[0] += 0.35 * (n - state[0]);
    let high = n - state[0];
    let tone =
        |f0: f32, f1: f32, k: f32| (TAU * (f1 * t + (f0 - f1) / k * (1.0 - (-k * t).exp()))).sin();
    fade * match kind {
        0 => tone(190.0, 48.0, 38.0) * (-14.0 * t).exp() + 0.4 * high * (-400.0 * t).exp(),
        1 => tone(260.0, 185.0, 60.0) * (-22.0 * t).exp() * 0.6 + 0.8 * n * (-18.0 * t).exp(),
        2 => tone(170.0, 90.0, 18.0) * (-11.0 * t).exp(),
        3 => {
            let clap = [0.0, 0.011, 0.022, 0.03]
                .iter()
                .filter(|&&s| t >= s)
                .map(|&s| (-(t - s) * if s < 0.03 { 260.0 } else { 45.0 }).exp())
                .sum::<f32>();
            state[1] += 0.25 * (high - state[1]);
            2.0 * state[1] * clap
        }
        4 => (tone(1720.0, 1700.0, 90.0) + 0.5 * tone(2480.0, 2470.0, 90.0)) * (-70.0 * t).exp(),
        5 => high * (-90.0 * t).exp() * 1.2,
        6 => high * (-14.0 * t).exp(),
        _ => {
            let metal = [0.0f32, 1.0, 2.0, 3.0, 4.0]
                .iter()
                .map(|&k| (TAU * (3140.0 + 871.0 * k + 97.0 * k * k) * t).sin())
                .sum::<f32>();
            (0.7 * high + 0.18 * metal) * (-9.0 * t).exp()
        }
    }
}

fn store(out: &mut [i16], audio: &[f32]) {
    let peak = audio.iter().fold(1e-9f32, |p, x| p.max(x.abs()));
    let rms = (audio.iter().map(|x| x * x).sum::<f32>() / audio.len() as f32).sqrt();
    // Even loudness, without clipping.
    let gain = (0.22 / rms.max(1e-9)).min(0.95 / peak) * 32_767.0;
    for (o, x) in out.iter_mut().zip(audio) {
        *o = (x * gain) as i16;
    }
}

/// Fills one periodic region. `origin` is the word where a cycle begins and
/// `frame` the length over which the spectrum is held constant.
fn periodic(audio: &mut [f32], origin: usize, frame: usize, z: &Zone, wave: usize) {
    let (spectrum, inharmonic) = (recipe(wave), INHARMONIC.contains(&wave));
    let cycles = (frame as f32 / z.period).max(1.0);
    // Highest partial that stays below Nyquist at the top of the keyzone.
    let stretch = (f32::from(z.top_key.min(108))
        - (69.0 + 12.0 * (44_100.0 / z.period / 440.0).log2()))
        / 12.0;
    let bins = (frame as f32 * 0.46 / stretch.exp2().clamp(1.0, 3.0)) as usize;
    let whole = (cycles - cycles.round()).abs() < 0.06;
    let cycles = if whole { cycles.round() } else { cycles };
    let sine: Vec<f32> = (0..frame)
        .map(|i| (TAU * i as f32 / frame as f32).sin())
        .collect();
    let count = (audio.len() as f32 / frame as f32).max(1.0);
    let lead = origin % frame;
    let mut at = 0;
    let mut index = 0;
    while at < audio.len() {
        let phase = (at + frame - lead) % frame;
        let n = (frame - phase).min(audio.len() - at);
        let u = ((index as f32 + 0.5) / count.ceil()).min(1.0);
        for bin in 1..=bins {
            let h = bin as f32 / cycles;
            // Frames holding several cycles stay harmonic unless the wave asks
            // for partials in between.
            if whole && !inharmonic && bin % cycles as usize != 0 {
                continue;
            }
            let a = spectrum(h, u);
            if a < 1e-4 {
                continue;
            }
            let sign = if (bin * bin / 3) & 1 == 0 { a } else { -a };
            let mut p = phase * bin % frame;
            for x in &mut audio[at..at + n] {
                *x += sign * sine[p];
                p += bin;
                if p >= frame {
                    p -= frame;
                }
            }
        }
        at += n;
        index += 1;
    }
}

/// Panel waves with energy between harmonics.
const INHARMONIC: [usize; 7] = [4, 5, 8, 9, 10, 11, 58];

/// Converts a 4 MB ROM dump (big-endian words) made from the user's own Fizmo.
#[must_use]
pub fn from_dump(bytes: &[u8]) -> Option<Box<[i16]>> {
    (bytes.len() == 2 * ROM_WORDS).then(|| {
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&b| i16::from_be_bytes(b))
            .collect()
    })
}

/// Samples in one cycle of the usual wavetable file.
const CYCLE: usize = 2048;
/// Harmonics kept from the user's audio; more than any zone can play.
const HARMONICS: usize = 256;

/// The user's own audio for one wave.
///
/// The firmware expects single cycles, so a recording is read as a wavetable:
/// cycles of 2048 samples if its length is a multiple of that, otherwise one
/// cycle if it is short, otherwise 64 equal slices. One-shot waves play it as
/// it is.
pub struct Recording {
    audio: Vec<f32>,
    /// Sine and cosine part of each harmonic, per cycle.
    cycles: Vec<Vec<[f32; 2]>>,
}

impl Recording {
    /// Analyses mono audio of the given sample rate.
    #[must_use]
    pub fn new(audio: &[f32], rate: u32) -> Self {
        let len = match audio.len() {
            n if n >= CYCLE && n % CYCLE == 0 => CYCLE,
            n if n < 2 * CYCLE => n.max(1),
            n => n / 64,
        };
        let cycles = audio
            .chunks_exact(len)
            .take(HARMONICS)
            .map(|cycle| {
                (1..=HARMONICS.min(len / 2))
                    .map(|h| {
                        let turn = TAU * h as f32 / len as f32;
                        let [s, c] = cycle.iter().enumerate().fold([0.0; 2], |[s, c], (i, x)| {
                            let (sin, cos) = (turn * i as f32).sin_cos();
                            [s + x * sin, c + x * cos]
                        });
                        [s, c].map(|v| v * 2.0 / len as f32)
                    })
                    .collect()
            })
            .collect();
        let step = rate as f32 / 44_100.0;
        let audio = (0..(audio.len() as f32 / step) as usize)
            .map(|i| {
                let at = i as f32 * step;
                let (n, t) = (at as usize, at.fract());
                let next = audio.get(n + 1).copied().unwrap_or(0.0);
                audio[n.min(audio.len() - 1)] * (1.0 - t) + next * t
            })
            .collect();
        Self { audio, cycles }
    }

    /// Fills a periodic region like [`periodic`], from the analysed cycles.
    fn play(&self, audio: &mut [f32], origin: usize, frame: usize, z: &Zone) {
        let repeats = (frame as f32 / z.period).round().max(1.0) as usize;
        let highest = (z.period * 0.46) as usize;
        let count = audio.len().div_ceil(frame);
        let offset = (frame - origin % frame) % frame;
        let sine: Vec<f32> = (0..frame)
            .map(|i| (TAU * i as f32 / frame as f32).sin())
            .collect();
        for (i, x) in audio.iter_mut().enumerate() {
            let at = i + offset;
            let cycle = (at / frame).min(count - 1) * self.cycles.len() / count;
            *x = self.cycles[cycle]
                .iter()
                .take(highest)
                .enumerate()
                .map(|(h, [s, c])| {
                    let p = at * (h + 1) * repeats % frame;
                    s * sine[p] + c * sine[(p + frame / 4) % frame]
                })
                .sum();
        }
    }
}

/// Generates the complete 4 MB wave memory for the given operating system.
///
/// Returns `None` if the image has no recognisable wave directory.
#[must_use]
pub fn synthesize(flash: &[u8]) -> Option<Box<[i16]>> {
    synthesize_with(flash, &BTreeMap::new())
}

/// Like [`synthesize`], with the user's recordings in place of some waves,
/// keyed by panel number.
#[must_use]
pub fn synthesize_with(
    flash: &[u8],
    recordings: &BTreeMap<usize, Recording>,
) -> Option<Box<[i16]>> {
    let waves = directory(flash)?;
    let mut rom = vec![0i16; ROM_WORDS].into_boxed_slice();
    // Zones are stored back to back, each followed by one guard word.
    let mut zones: Vec<(usize, usize, Zone)> = waves
        .iter()
        .enumerate()
        .flat_map(|(w, z)| z.iter().enumerate().map(move |(k, &z)| (w + 1, k, z)))
        .collect();
    zones.sort_by_key(|&(_, _, z)| (z.end, z.loop_start));
    zones.dedup_by_key(|&mut (_, _, z)| z.end);
    let mut from = zones
        .first()
        .map_or(0, |&(_, _, z)| z.start.min(z.loop_start));
    let mut jobs = Vec::with_capacity(zones.len());
    let mut rest = &mut rom[from..];
    for (wave, key, z) in zones {
        let (region, tail) = rest.split_at_mut(z.end + 2 - from);
        jobs.push((wave, key, z, from, region));
        (rest, from) = (tail, z.end + 2);
    }
    // Independent regions: share them between a few threads.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    jobs.sort_by_key(|j| core::cmp::Reverse(j.4.len()));
    let mut lots: Vec<Vec<_>> = (0..threads).map(|_| Vec::new()).collect();
    for (i, job) in jobs.into_iter().enumerate() {
        lots[i % threads].push(job);
    }
    std::thread::scope(|s| {
        for lot in lots {
            s.spawn(move || {
                for (wave, key, z, base, region) in lot {
                    fill(wave, key, &z, base, region, recordings.get(&wave));
                }
            });
        }
    });
    Some(rom)
}

fn fill(
    wave: usize,
    key: usize,
    z: &Zone,
    base: usize,
    region: &mut [i16],
    own: Option<&Recording>,
) {
    let mut audio = vec![0.0; region.len()];
    if z.mode & 7 == 0
        && let Some(own) = own
    {
        audio.iter_mut().zip(&own.audio).for_each(|(o, x)| *o = *x);
    } else if z.mode & 7 == 0 {
        let len = audio.len();
        let (mut noise, mut state) = (Noise(0x1234_5679 + key as u32), [0.0; 3]);
        for (i, x) in audio.iter_mut().enumerate() {
            *x = drum(key, i, len, &mut noise, &mut state);
        }
    } else {
        // Single-cycle and one-loop zones repeat with the length of the loop.
        let frame = z.frame().unwrap_or(z.end - z.loop_start);
        let origin = z.loop_start - base.min(z.loop_start);
        match own {
            Some(own) => own.play(&mut audio, origin, frame, z),
            None => periodic(&mut audio, origin, frame, z, wave),
        }
    }
    store(region, &audio);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_images_without_a_directory() {
        assert!(directory(&[]).is_none());
        assert!(directory(&vec![0xFF; 0x10_0000]).is_none());
    }

    #[test]
    fn periodic_regions_loop_without_a_step() {
        let z = Zone {
            top_key: 80,
            mode: 2,
            period: 100.0,
            start: 0,
            loop_start: 0,
            end: 100,
        };
        let mut audio = vec![0.0; 102];
        periodic(&mut audio, 0, 100, &z, 1);
        assert!((audio[0] - audio[100]).abs() < 1e-4 && (audio[1] - audio[101]).abs() < 1e-3);
        assert!(audio.iter().any(|x| x.abs() > 0.5));
    }

    #[test]
    fn every_recipe_makes_sound() {
        for w in (1..=WAVES).filter(|&w| w != 3) {
            for u in [0.01, 0.5, 0.99] {
                let s: f32 = (1..200).map(|b| recipe(w)(b as f32 / 5.0, u)).sum();
                assert!(s.is_finite() && s > 0.01, "wave {w} at {u}: {s}");
            }
        }
    }

    #[test]
    fn a_recorded_cycle_comes_back_with_its_shape() {
        let z = Zone {
            top_key: 60,
            mode: 2,
            period: 200.0,
            start: 0,
            loop_start: 0,
            end: 200,
        };
        // A wavetable of two cycles: a fundamental, then a third harmonic.
        let table: Vec<f32> = (0..2 * CYCLE)
            .map(|i| {
                let h = if i < CYCLE { 1.0 } else { 3.0 };
                (TAU * h * i as f32 / CYCLE as f32).cos()
            })
            .collect();
        let own = Recording::new(&table, 44_100);
        assert_eq!(own.cycles.len(), 2);
        let mut audio = vec![0.0; 400];
        own.play(&mut audio, 0, 200, &z);
        for (i, x) in audio.iter().enumerate() {
            let h = if i < 200 { 1.0 } else { 3.0 };
            let want = (TAU * h * i as f32 / 200.0).cos();
            assert!((x - want).abs() < 0.01, "{i}: {x} {want}");
        }
    }
}
