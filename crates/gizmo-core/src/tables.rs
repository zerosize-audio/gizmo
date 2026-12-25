//! Wavetables of the Fizmo's waves, put back into the layout of its ROM.
//!
//! Owners have shared the instrument's waves as a set of tables for the Vital
//! synthesizer: a zip archive with one `.vitaltable` file per wave, each a
//! sequence of cycles of 2048 samples taken while the wave modulation went from
//! its highest to its lowest value. The set is the user's own file; nothing of
//! it is part of Gizmo.
//!
//! A cycle holds a whole number of the ROM's frames, so its harmonics fall
//! exactly on those of the frame and the conversion loses only what the ROM
//! itself could not hold. In the waves that the firmware plays with a loop of
//! variable length, from one to four periods, the first cycle holds all four.
//!
//! What the set lacks is put back from what recorded notes of the instrument
//! show: where frames begin, the partials above the recordings' range, and how
//! the zones for other keys differ from the one that was recorded.

use std::collections::BTreeMap;
use std::f32::consts::TAU;
use std::io::{Cursor, Read};
use std::sync::OnceLock;

use crate::params::WAVES;
use crate::wave_rom::{Frames, ROM_TOP, VOICE, VOICE_KEYS, Zone, below, limits};

const CYCLE: usize = 2048;
/// More than the longest table of a wave takes as text.
const MAX_ENTRY: u64 = 8 << 20;
const MAX_ENTRIES: usize = 512;

/// Rate of the recordings the tables were cut from, and the key held in them.
const RATE: f32 = 44_100.0;
const RECORDED_KEY: u8 = 60;
const RECORDED_PITCH: f32 = 261.625_58;
/// Where the recordings end, as a part of their rate.
const RECORDED_TOP: f32 = 0.45;
/// Partials below this in nearly every cycle, and below this in one, are noise.
const NOISE: [f32; 2] = [6e-4, 5e-5];
/// Cycles that tell which harmonics a wave has.
const PROBES: usize = 44;

/// Waves with a loop of variable length, and where in the table's first cycle
/// that loop ends.
const LOOPS: [(usize, usize); 7] = [
    (19, 1332),
    (24, 1026),
    (25, 1797),
    (26, 1281),
    (27, 1179),
    (36, 453),
    (44, 972),
];

/// Waves that do not use the whole range of a word, and their level in dB:
/// recorded notes have them this much quieter next to other waves. For the last
/// three, the levels of the harmonics in 15 notes agree on it.
pub(crate) const QUIETER: [(usize, f32); 5] =
    [(4, -6.5), (16, -3.0), (34, -2.1), (36, -3.6), (50, -2.3)];

/// Moving the formants down to the lowest zone of VOWELS makes a few frames
/// stand out. Recorded notes have the zone this much louder, in dB, than those
/// frames would leave it.
const LOW_VOICE: f32 = 3.0;

/// The first cycles of CYBORG are too faint in the set, by this much in dB:
/// recorded notes keep their level while these frames play.
const FAINT: (usize, [f32; 5]) = (30, [2.0, 6.0, 6.0, 6.0, 6.0]);

/// Whether the firmware plays this wave with a loop of variable length.
pub(crate) fn is_loop(wave: usize) -> bool {
    LOOPS.iter().any(|(w, _)| *w == wave)
}

/// The set's names where they differ from those on the panel.
const NAMES: [(&str, usize); 15] = [
    ("LONGGONG", 4),
    ("MULTIBELL", 11),
    ("REZLOOPS", 12),
    ("FATSQUARES", 13),
    ("REZPOPATTACKS", 20),
    ("BASREZ", 29),
    ("TRANSGRUV", 33),
    ("TRANSGRUV04", 33),
    ("TRANSGRUV05", 35),
    ("RATBREATH", 36),
    ("TRANSREZBASS", 43),
    ("TRANSGRUV09", 45),
    ("TRANSGRUV10", 46),
    ("TRANSGRUV02", 49),
    ("ANALOGPAD", 55),
];

/// The cycles of one wave, in the order of the set.
struct Table {
    samples: Vec<f32>,
    /// ROM frames in one cycle.
    frames: usize,
    /// Where in each cycle a ROM frame begins.
    starts: Vec<f32>,
    /// Keys at which the zones were sampled, if formants differ between them.
    keys: &'static [i32],
    /// The highest word of every zone in the ROM.
    peak: f32,
    /// How strong each harmonic gets.
    heard: OnceLock<Vec<f32>>,
    /// Whether the first cycles are the brighter ones.
    falling: bool,
}

/// Tables by panel number.
pub struct Tables(BTreeMap<usize, Table>);

fn number(name: &str) -> Option<usize> {
    let plain = |s: &str| -> String {
        s.chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_uppercase())
            .collect()
    };
    let name = plain(name);
    WAVES
        .iter()
        .position(|w| plain(w) == name)
        .map(|i| i + 1)
        .or_else(|| NAMES.iter().find(|(n, _)| *n == name).map(|&(_, w)| w))
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut held) = (0u32, 0);
    for c in text.bytes().filter(|&c| c != b'\\' && c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(v);
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push((bits >> held) as u8);
        }
    }
    Some(out)
}

/// The 16-bit audio inside a `.vitaltable` file.
fn audio(file: &str) -> Option<Vec<f32>> {
    let (_, rest) = file.split_once("\"audio_file\"")?;
    let text = rest.split('"').nth(1)?;
    let mut samples: Vec<f32> = base64(text)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&b| f32::from(i16::from_le_bytes(b)) / 32_768.0)
        .collect();
    samples.truncate(samples.len() / CYCLE * CYCLE);
    (!samples.is_empty()).then_some(samples)
}

/// Harmonics of one cycle as sine and cosine parts, by a radix-2 transform.
fn harmonics(cycle: &[f32]) -> Vec<[f32; 2]> {
    let n = cycle.len();
    let shift = usize::BITS - n.trailing_zeros();
    let mut z: Vec<[f32; 2]> = (0..n)
        .map(|i| [cycle[i.reverse_bits() >> shift], 0.0])
        .collect();
    let mut half = 1;
    while half < n {
        for k in 0..half {
            let (s, c) = (TAU * k as f32 / (2 * half) as f32).sin_cos();
            for a in (k..n).step_by(2 * half) {
                let [re, im] = z[a + half];
                let t = [re * c + im * s, im * c - re * s];
                let [x, y] = z[a];
                z[a] = [x + t[0], y + t[1]];
                z[a + half] = [x - t[0], y - t[1]];
            }
        }
        half *= 2;
    }
    let scale = 2.0 / n as f32;
    z[..n / 2]
        .iter()
        .map(|[re, im]| [-im * scale, re * scale])
        .collect()
}

/// The zone that played while the tables were recorded.
fn recorded(zones: &[Zone]) -> usize {
    let zone = zones.iter().position(|z| z.top_key >= RECORDED_KEY);
    zone.unwrap_or(zones.len() - 1)
}

/// How a table lost treble on its way out of the ROM.
///
/// A cycle was cut from a recording of middle C and stretched to 2048 samples
/// by linear interpolation. That dulls the partials and leaves mirror images
/// above half the recording's rate. The chip's own interpolation did the same
/// with the ROM's words, and the recording is as dull again as one more
/// interpolation at its rate would make it.
struct Loss {
    /// ROM words in one cycle of the table.
    words: f32,
    /// Samples of the recording in one cycle.
    samples: f32,
}

impl Loss {
    fn new(zones: &[Zone], words: impl Fn(&Zone) -> usize) -> Self {
        let zone = &zones[recorded(zones)];
        let words = words(zone) as f32;
        Self {
            words,
            samples: words * RATE / (RECORDED_PITCH * zone.period),
        }
    }

    /// The highest harmonic of the cycle in the recording.
    fn top(&self) -> usize {
        (self.words / 2.0).min(self.samples * RECORDED_TOP) as usize
    }

    /// Undoes the loss, drops the images and continues the spectrum to `reach`
    /// harmonics of the cycle, where the ROM has more than the recording.
    /// `comb` harmonics apart, partials belong together.
    fn undo(&self, h: &mut Vec<[f32; 2]>, comb: usize, reach: usize) {
        let dull = |x: f32| {
            let x = x * TAU / 2.0;
            if x < 1e-3 { 1.0 } else { (x.sin() / x).powi(2) }
        };
        let top = self.top().min(h.len() - 1);
        h.truncate(top + 1);
        for (b, v) in h.iter_mut().enumerate() {
            let b = b as f32;
            let gain = 1.0 / (dull(b / self.words) * dull(b / self.samples).powi(2));
            *v = v.map(|x| x * gain);
        }
        let shift = top / 2 / (2 * comb) * 2 * comb;
        if reach <= top || shift == 0 {
            return;
        }
        // The slope of the last octave goes on, with that octave's partials.
        let level = |from: usize, to: usize| {
            let sum: f32 = h[from..to].iter().map(|[s, c]| s * s + c * c).sum();
            (sum / (to - from) as f32).max(1e-12).log2()
        };
        let low = top - shift;
        let middle = low + shift / 2;
        let octaves = ((middle + top) as f32 / (low + middle) as f32).log2();
        let slope = ((level(middle, top) - level(low, middle)) / octaves).clamp(-20.0, -5.0) / 2.0;
        for b in top + 1..=reach {
            let from = b - shift;
            let gain = (b as f32 / from as f32).powf(slope);
            h.push(h[from].map(|x| x * gain));
        }
    }
}

/// Moves the formants of partials that lie `comb` apart down by `ratio`, as they
/// are in a voice that much higher.
pub(crate) fn move_formants(partials: &mut [[f32; 2]], comb: usize, ratio: f32) {
    let level = |[s, c]: [f32; 2]| s.hypot(c).max(1e-6).ln();
    let levels: Vec<f32> = partials.iter().step_by(comb).map(|p| level(*p)).collect();
    for (h, p) in partials.iter_mut().step_by(comb).enumerate().skip(1) {
        let at = (h as f32 * ratio).max(1.0);
        let i = at as usize;
        let new = match levels.get(i..i + 2) {
            Some(l) => l[0] + (l[1] - l[0]) * (at - i as f32),
            None => 1e-6f32.ln(),
        };
        let gain = (new - level(*p)).exp();
        *p = p.map(|x| x * gain);
    }
}

/// Levels of a frame's partials on a logarithmic scale of frequency, in dB.
struct Outline {
    levels: Vec<f32>,
    /// Logarithm of the lowest harmonic.
    low: f32,
}

impl Outline {
    /// Points in an octave.
    const FINE: f32 = 48.0;
    /// Octaves below the last recorded partial.
    const SPAN: f32 = 1.6;

    /// Of the last octaves of `count` harmonics that lie `comb` partials apart.
    fn of(partials: &[[f32; 2]], comb: usize, count: usize) -> Self {
        Self::spanning(partials, comb, count, Self::SPAN)
    }

    /// Of the last `span` octaves.
    fn spanning(partials: &[[f32; 2]], comb: usize, count: usize, span: f32) -> Self {
        let power = |h: usize| partials[h * comb].iter().map(|x| x * x).sum::<f32>();
        let power: Vec<f32> = (0..=count).map(power).collect();
        let low = (count as f32).log2() - span;
        let level = |i: usize| {
            let at = (low + i as f32 / Self::FINE).exp2();
            let width = (0.045 * at).max(0.8);
            let from = (at - 4.0 * width).max(1.0) as usize;
            let to = ((at + 4.0 * width) as usize).min(count);
            let (mut sum, mut all) = (0.0, 1e-9);
            for (h, p) in (from..=to).zip(&power[from..=to]) {
                let weight = (-0.5 * ((h as f32 - at) / width).powi(2)).exp();
                sum += weight * p;
                all += weight;
            }
            10.0 * (sum / all + 1e-14).log10()
        };
        let points = (span * Self::FINE) as usize + 1;
        Self {
            levels: (0..points).map(level).collect(),
            low,
        }
    }

    /// How far the peaks lie higher in `next`, in points, and how alike the
    /// two are then.
    fn moved(&self, next: &Self) -> (isize, f32) {
        let half = Self::FINE as isize / 2;
        let fit = |by: isize| {
            let up = by.max(0) as usize;
            let down = (-by).max(0) as usize;
            let a = level_off(&self.levels[down..self.levels.len() - up]);
            let b = level_off(&next.levels[up..next.levels.len() - down]);
            let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
            dot(&a, &b) / (dot(&a, &a) * dot(&b, &b) + 1e-9).sqrt()
        };
        let far = |by: isize| 0.1 * by.unsigned_abs() as f32 / Self::FINE;
        (-half..=half)
            .map(|by| (by, fit(by) - far(by)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap_or_default()
    }

    /// The level at the logarithm of a harmonic.
    fn at(&self, h: f32) -> f32 {
        let x = ((h - self.low) * Self::FINE).clamp(0.0, (self.levels.len() - 1) as f32);
        let i = (x as usize).min(self.levels.len() - 2);
        self.levels[i] + (self.levels[i + 1] - self.levels[i]) * (x - i as f32)
    }
}

/// Takes the straight line that fits best out of `x`.
fn level_off(x: &[f32]) -> Vec<f32> {
    let middle = (x.len() as f32 - 1.0) / 2.0;
    let mean = x.iter().sum::<f32>() / x.len() as f32;
    let (mut slope, mut all) = (0.0, 1e-9);
    for (i, v) in x.iter().enumerate() {
        slope += (i as f32 - middle) * v;
        all += (i as f32 - middle).powi(2);
    }
    let line = |i: usize| mean + slope / all * (i as f32 - middle);
    x.iter().enumerate().map(|(i, v)| v - line(i)).collect()
}

/// What a resonance loses when it moves up by an octave, in dB.
const FALL: f32 = 4.0;

/// Carries resonances that move from frame to frame on beyond the `count`
/// recorded harmonics: a frame gets there what its neighbours have lower down,
/// where the same resonance is still in the recording. Recorded notes in low
/// keys have these peaks.
fn follow(frames: &mut [Vec<[f32; 2]>], comb: usize, count: usize) {
    /// Frames to look ahead or back, and how alike they must be.
    const FAR: usize = 6;
    const ALIKE: f32 = 0.25;
    let outlines: Vec<_> = frames.iter().map(|f| Outline::of(f, comb, count)).collect();
    let moves: Vec<_> = outlines.windows(2).map(|w| w[0].moved(&w[1])).collect();
    let edge = (count as f32).log2() - 0.03;
    let search = |frame: usize, h: f32, ahead: bool| {
        let (mut by, mut alike, mut at) = (0, 1.0, frame);
        for _ in 0..FAR {
            let step = if ahead { at } else { at.checked_sub(1)? };
            let &(moved, like) = moves.get(step)?;
            by += if ahead { moved } else { -moved };
            at = if ahead { at + 1 } else { step };
            alike *= like.max(0.0);
            if alike < ALIKE {
                return None;
            }
            let octaves = by as f32 / Outline::FINE;
            if h + octaves <= edge {
                return Some((alike, outlines[at].at(h + octaves) + FALL * octaves));
            }
        }
        None
    };
    for (i, partials) in frames.iter_mut().enumerate() {
        for h in count + 1..=(partials.len() - 1) / comb {
            let log = (h as f32).log2();
            let found = [true, false]
                .into_iter()
                .filter_map(|ahead| search(i, log, ahead));
            let Some((_, level)) = found.max_by(|a, b| a.0.total_cmp(&b.0)) else {
                continue;
            };
            let p = &mut partials[h * comb];
            let gain = 10f32.powf(level / 20.0) / p[0].hypot(p[1]).max(1e-9);
            *p = p.map(|x| x * gain);
        }
    }
}

/// Lets the sweep of the first recorded frames go on back through the `missing`
/// ones before them, which did not play while the set was recorded: the whole
/// outline of the first one moves up, at the pace that the next ones have.
fn go_on(frames: &mut [Vec<[f32; 2]>], missing: usize, comb: usize, count: usize) {
    /// Recorded frames that tell the pace.
    const NEAR: usize = 24;
    let next: Vec<_> = frames[missing..]
        .iter()
        .take(NEAR)
        .map(|f| Outline::of(f, comb, count))
        .collect();
    let mut moves: Vec<isize> = next.windows(2).map(|w| -w[0].moved(&w[1]).0).collect();
    moves.sort_unstable();
    let pace = moves.get(moves.len() / 2).map_or(0.0, |m| *m as f32) / Outline::FINE;
    if pace <= 0.0 {
        return;
    }
    let first = frames[missing].clone();
    let harmonics = (first.len() - 1) / comb;
    let outline = Outline::spanning(&first, comb, harmonics, (harmonics as f32).log2());
    for (i, partials) in frames[..missing].iter_mut().enumerate() {
        let up = pace * (missing - i) as f32;
        for h in 1..=harmonics {
            let log = (h as f32).log2();
            let level = outline.at(log - up) - outline.at(log) - FALL * up;
            let gain = 10f32.powf(level / 20.0);
            partials[h * comb] = first[h * comb].map(|x| x * gain);
        }
    }
}

/// One period of `len` samples from every `step`th harmonic.
fn period(harmonics: &[[f32; 2]], step: usize, len: usize) -> Vec<f32> {
    let sine: Vec<f32> = (0..len)
        .map(|i| (TAU * i as f32 / len as f32).sin())
        .collect();
    let mut out = vec![0.0; len];
    for h in 1..=(len - 1) / 2 {
        let Some(&[s, c]) = harmonics.get(h * step) else {
            break;
        };
        if s.abs().max(c.abs()) < 1e-6 {
            continue;
        }
        let (mut p, mut q) = (0, len / 4);
        // A quarter turn is a whole number of samples only in some lengths.
        let exact = len.is_multiple_of(4);
        let (sin, cos) = (TAU * h as f32 / len as f32).sin_cos();
        let mut turn = [0.0f32, 1.0];
        for x in &mut out {
            if exact {
                *x += s * sine[p] + c * sine[q];
                p = (p + h) % len;
                q = (q + h) % len;
            } else {
                *x += s * turn[0] + c * turn[1];
                turn = [turn[0] * cos + turn[1] * sin, turn[1] * cos - turn[0] * sin];
            }
        }
    }
    out
}

/// ROM frames in one cycle of the table: the cycle repeats that often within
/// itself, and the ROM has no use for the repetitions.
fn frames_per_cycle(samples: &[f32]) -> usize {
    // A few cycles tell; the set has seven or two frames in one, or one.
    let rows = samples.len() / CYCLE;
    let mut power = vec![0.0f32; CYCLE / 2];
    for row in (0..rows).step_by(rows.div_ceil(8)) {
        let cycle = &samples[row * CYCLE..][..CYCLE];
        for (p, [s, c]) in power.iter_mut().zip(harmonics(cycle)).skip(1) {
            *p += s * s + c * c;
        }
    }
    let all: f32 = power.iter().sum();
    let repeats = |n: &usize| power.iter().step_by(*n).sum::<f32>() > 0.99 * all;
    [7, 2].into_iter().find(repeats).unwrap_or(1)
}

/// Where in each cycle a ROM frame begins.
///
/// All frames of a wave begin at zero, so that nothing clicks when playback
/// moves from one to the next. The cycles were cut elsewhere, and as their
/// length is not exactly the period of the recording, the place moves a little
/// from cycle to cycle. So look for the path through the table that stays
/// nearest to zero. A few waves have no such path; there the place may move
/// further, since a click is worse than a shifted phase.
fn starts(samples: &[f32], frames: usize) -> Vec<f32> {
    let (path, miss) = quiet_path(samples, CYCLE / frames, 3, 1e-4);
    if miss > 0.01 {
        return quiet_path(samples, CYCLE / frames, 24, 3e-6).0;
    }
    // An even drift is one finer than whole samples.
    let rows = path.len() as f32;
    let turn = |i: usize| i as f32 - (rows - 1.0) / 2.0;
    let mean = path.iter().sum::<f32>() / rows;
    let (mut spread, mut drift) = (1e-9, 0.0);
    for (i, p) in path.iter().enumerate() {
        spread += turn(i).powi(2);
        drift += turn(i) * p;
    }
    let line = |i: usize| mean + drift / spread * turn(i);
    if path
        .iter()
        .enumerate()
        .any(|(i, p)| (p - line(i)).abs() > 3.0)
    {
        return path;
    }
    (0..path.len()).map(line).collect()
}

/// The path from cycle to cycle that stays nearest to zero, moving up to
/// `reach` samples each time at a cost of `effort`, and its mean square there
/// relative to that of the wave. The first `len` samples of a cycle count.
fn quiet_path(samples: &[f32], len: usize, reach: usize, effort: f32) -> (Vec<f32>, f32) {
    let rows = samples.len() / CYCLE;
    let mut cost = vec![0.0f32; len];
    let mut moves = Vec::with_capacity(rows * len);
    for cycle in samples.as_chunks::<CYCLE>().0 {
        let mean = cycle.iter().sum::<f32>() / CYCLE as f32;
        let power = cycle.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / CYCLE as f32;
        let scale = if power < 1e-10 { 0.0 } else { 1.0 / power };
        let next = (0..len).map(|at| {
            let (way, step) = (0..=2 * reach)
                .map(|step| {
                    let from = (at + len + step - reach) % len;
                    (
                        cost[from] + effort * step.abs_diff(reach).pow(2) as f32,
                        step,
                    )
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .unwrap_or_default();
            moves.push(step);
            way + (cycle[at] - mean).powi(2) * scale
        });
        cost = next.collect();
    }
    let best = (0..len)
        .min_by(|&a, &b| cost[a].total_cmp(&cost[b]))
        .unwrap_or(0);
    let mut at = best as isize;
    let mut path: Vec<f32> = moves
        .chunks_exact(len)
        .rev()
        .map(|step| {
            let here = at;
            at += step[at.rem_euclid(len as isize) as usize] as isize - reach as isize;
            here as f32
        })
        .collect();
    path.reverse();
    (path, cost[best] / rows as f32)
}

/// Moves a wave ahead by `by` samples of its cycle.
fn advance(harmonics: &mut [[f32; 2]], by: f32) {
    for (h, [s, c]) in harmonics.iter_mut().enumerate() {
        let (sin, cos) = (TAU * (h as f32 * by / CYCLE as f32).fract()).sin_cos();
        (*s, *c) = (*s * cos - *c * sin, *s * sin + *c * cos);
    }
}

impl Tables {
    /// Reads a set of tables from a zip archive.
    ///
    /// # Errors
    ///
    /// If the file is no archive or has no table named like a wave.
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        let bad = |e: zip::result::ZipError| format!("Not a readable zip archive: {e}");
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(bad)?;
        let mut tables = BTreeMap::new();
        for i in 0..zip.len().min(MAX_ENTRIES) {
            let entry = zip.by_index(i).map_err(bad)?;
            let path = entry.name().to_owned();
            let name = path.rsplit('/').next().unwrap_or_default();
            let Some(wave) = name.strip_suffix(".vitaltable").and_then(number) else {
                continue;
            };
            let mut text = String::new();
            entry
                .take(MAX_ENTRY)
                .read_to_string(&mut text)
                .map_err(|e| format!("{name}: {e}"))?;
            let mut samples = audio(&text).ok_or_else(|| format!("{name} has no audio"))?;
            if wave == FAINT.0 {
                for (cycle, db) in samples.chunks_mut(CYCLE).zip(FAINT.1) {
                    cycle.iter_mut().for_each(|x| *x *= 10f32.powf(db / 20.0));
                }
            }
            let mut table = Table::new(samples);
            if let Some((_, db)) = QUIETER.iter().find(|(w, _)| *w == wave) {
                table.peak *= 10f32.powf(db / 20.0);
            }
            if wave == VOICE {
                table.keys = &VOICE_KEYS;
            }
            tables.insert(wave, table);
        }
        if tables.is_empty() {
            return Err("This archive has no .vitaltable file named like a Fizmo wave".into());
        }
        Ok(Self(tables))
    }

    /// How many waves the set covers.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Fills the ROM from word `base` on, where zone `key` of a wave lies.
    /// Returns false if the set lacks the wave.
    pub(crate) fn fill(
        &self,
        wave: usize,
        key: usize,
        zones: &[Zone],
        base: usize,
        region: &mut [i16],
    ) -> bool {
        let Some(table) = self.0.get(&wave) else {
            return false;
        };
        if let Some(&(_, end)) = LOOPS.iter().find(|(w, _)| *w == wave) {
            table.fill_loop(end, key, zones, base, region);
        } else {
            table.fill_frames(key, zones, base, region);
        }
        true
    }
}

impl Table {
    fn new(samples: Vec<f32>) -> Self {
        let slope = |s: &[f32]| {
            let steps: f32 = s.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
            steps / s.iter().map(|x| x * x).sum::<f32>().max(1e-9)
        };
        let quarter = (samples.len() / CYCLE).div_ceil(4) * CYCLE;
        let frames = frames_per_cycle(&samples);
        let starts = starts(&samples, frames);
        let falling = slope(&samples[..quarter]) > slope(&samples[samples.len() - quarter..]);
        Self {
            // The waves use the whole range of a word.
            peak: 0.95 * 32_767.0,
            keys: &[],
            heard: OnceLock::new(),
            falling,
            frames,
            starts,
            samples,
        }
    }

    /// How strong each harmonic gets, leaving out the few cycles with a click.
    fn heard(&self) -> &[f32] {
        self.heard.get_or_init(|| {
            let rows = self.samples.len() / CYCLE;
            let probes: Vec<_> = (0..rows)
                .step_by(rows.div_ceil(PROBES))
                .map(|row| harmonics(self.cycle(row)))
                .collect();
            let rank = probes.len() / 15;
            (0..CYCLE / 2)
                .map(|h| {
                    let mut levels: Vec<f32> =
                        probes.iter().map(|p| p[h][0].hypot(p[h][1])).collect();
                    levels.sort_by(|a, b| b.total_cmp(a));
                    levels[rank]
                })
                .collect()
        })
    }

    fn cycle(&self, n: usize) -> &[f32] {
        &self.samples[n * CYCLE..][..CYCLE]
    }

    /// Four periods, of which the last word is the end of the loop.
    fn fill_loop(&self, end: usize, key: usize, zones: &[Zone], base: usize, region: &mut [i16]) {
        let z = &zones[key];
        let mut cycle = self.cycle(0).to_vec();
        cycle.rotate_left(end);
        let words = |z: &Zone| 4 * (z.end - z.loop_start);
        let len = words(z);
        let mut partials = harmonics(&cycle);
        let reach = (len as f32 * ROM_TOP) as usize;
        let limit = (len as f32 * limits(zones)[key]) as usize;
        Loss::new(zones, words).undo(&mut partials, 1, reach);
        partials.truncate(limit + 1);
        let wave = period(&partials, 1, len);
        let peak = wave.iter().fold(1e-9f32, |p, x| p.max(x.abs()));
        let gain = self.peak / peak;
        // Words before the four periods are never played; let them repeat.
        let first = base as isize - z.end as isize;
        for (o, at) in region.iter_mut().zip(first..) {
            *o = (wave[at.rem_euclid(len as isize) as usize] * gain) as i16;
        }
    }

    fn fill_frames(&self, key: usize, zones: &[Zone], base: usize, region: &mut [i16]) {
        let frames = Frames::of(zones, key);
        let from = recorded(zones);
        let z = &zones[from];
        let played = z.frame().map_or(1, |f| (z.end - z.loop_start) / f);
        let loss = Loss::new(zones, |z| {
            self.frames * z.frame().unwrap_or(z.end - z.loop_start)
        });
        let heard = self.heard();
        let make = |row: usize, len: usize| {
            let mut partials = harmonics(self.cycle(row));
            for (p, most) in partials.iter_mut().zip(heard) {
                if *most < NOISE[0] || p[0].hypot(p[1]) < NOISE[1] {
                    *p = [0.0; 2];
                }
            }
            advance(&mut partials, self.starts[row]);
            let reach = (self.frames * len) as f32 * ROM_TOP;
            loss.undo(&mut partials, self.frames, reach as usize);
            partials
        };
        let rows = (0..frames.count).map(|i| self.row(i, frames.count, played, key < from));
        let mut partials: Vec<_> = rows.map(|row| make(row, frames.len)).collect();
        if let (Some(new), Some(old)) = (self.keys.get(key), self.keys.get(from))
            && new != old
        {
            let ratio = ((new - old) as f32 / 12.0).exp2();
            for p in &mut partials {
                move_formants(p, self.frames, ratio);
            }
        }
        let count = loss.top().min(CYCLE / 2) / self.frames;
        if count > 8 && !self.falling && frames.count * 20 > played * 21 {
            go_on(&mut partials, frames.count - played, self.frames, count);
        }
        if count > 8 && partials[0].len() > count * self.frames + 1 {
            follow(&mut partials, self.frames, count);
        }
        if self.keys.is_empty() {
            let limit = below(limits(zones)[key], frames.len);
            for p in &mut partials {
                p.truncate(limit * self.frames + 1);
            }
        }
        let mut audio = vec![0.0; region.len()];
        frames.fill(base, &mut audio, |i| {
            period(&partials[i], self.frames, frames.len)
        });
        let top = |a: &[f32]| a.iter().fold(1e-9f32, |p, x| p.max(x.abs()));
        let mut gain = self.peak / top(&audio);
        if key == 0 && !self.keys.is_empty() {
            gain *= 10f32.powf(LOW_VOICE / 20.0);
        }
        let limit = |audio: &mut [f32]| {
            for frame in audio.chunks_mut(frames.len) {
                let gain = gain.min(self.peak / top(frame));
                frame.iter_mut().for_each(|x| *x *= gain);
            }
        };
        let lead = (frames.start as isize - base as isize).rem_euclid(frames.len as isize);
        let (before, rest) = audio.split_at_mut((lead as usize).min(region.len()));
        limit(before);
        limit(rest);
        for (o, x) in region.iter_mut().zip(audio) {
            *o = x as i16;
        }
    }

    /// The cycle recorded while frame `i` of `n` played, or the nearest one.
    /// The recorded zone has `played` frames.
    fn row(&self, i: usize, n: usize, played: usize, lower: bool) -> usize {
        // Zones for higher keys leave out the brightest frames, which would
        // alias, and those for lower keys have more of them. A zone with half
        // the frames for low keys has every other one.
        let more = n * 20 > played * 21;
        let fewer = n * 20 < played * 19 && !lower;
        let (i, n) = match (more || fewer, self.falling || !self.keys.is_empty()) {
            (false, _) => (i, n),
            (true, true) => (i.min(played - 1), played),
            (true, false) => ((i + played).saturating_sub(n), played),
        };
        let rows = self.samples.len() / CYCLE;
        let scale = rows as f32 / 131.0;
        // The modulation reaches its end about one cycle in 130 early, and the
        // set starts at the last frame.
        let from_end = (n - 1 - i) as f32 + 0.5;
        let row = (from_end * 130.0 / n as f32 - 1.8) * scale;
        (row.round().max(0.0) as usize).min(rows - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_the_set_find_their_waves() {
        assert_eq!(number("Bas Rez"), Some(29));
        assert_eq!(number("Sample & Hold"), Some(38));
        assert_eq!(number("TransGruv 10"), Some(46));
        assert_eq!(number("Something else"), None);
    }

    #[test]
    fn text_decodes_to_samples() {
        assert_eq!(base64("AAEC/w==").unwrap(), [0, 1, 2, 255]);
        assert!(base64("a b").is_none());
        assert!(audio("{\"name\":\"x\"}").is_none());
        assert!(audio("{\"audio_file\"").is_none());
    }

    #[test]
    fn a_cycle_fits_any_frame_length() {
        let shape = |t: f32| (TAU * 2.0 * t).sin() + 0.5 * (TAU * 6.0 * t).cos();
        let cycle: Vec<f32> = (0..CYCLE).map(|i| shape(i as f32 / CYCLE as f32)).collect();
        let h = harmonics(&cycle);
        for len in [100, 281, 450, 3520] {
            for (step, turns) in [(1, 1.0), (2, 0.5)] {
                for (i, x) in period(&h, step, len).iter().enumerate() {
                    let want = shape(turns * i as f32 / len as f32);
                    assert!((x - want).abs() < 0.01, "{len} {step} {i}: {x} {want}");
                }
            }
        }
    }

    #[test]
    fn repetitions_within_a_cycle_are_taken_out() {
        for n in [1, 2, 7] {
            let shape = |i: usize| (0.01 + (i % CYCLE * n) as f32 / CYCLE as f32).fract();
            let samples: Vec<f32> = (0..3 * CYCLE).map(shape).collect();
            assert_eq!(frames_per_cycle(&samples), n);
        }
    }

    #[test]
    fn frames_run_against_the_order_of_the_set() {
        let mut samples = vec![0.0; 131 * CYCLE];
        samples[1] = 1.0;
        let t = Table::new(samples);
        let row = |i, n, played| t.row(i, n, played, false);
        assert_eq!((row(13, 14, 14), row(0, 14, 14)), (3, 124));
        assert_eq!((row(127, 128, 128), row(0, 128, 128)), (0, 128));
        // Bright at the end, so a short zone has the start.
        assert_eq!(row(9, 64, 128), row(9, 128, 128));
        // Frames that did not play while recording take the nearest cycle.
        assert_eq!(row(102, 128, 103), row(102, 103, 103));
        assert_eq!(row(127, 128, 103), row(102, 103, 103));
    }

    #[test]
    fn frames_begin_where_the_table_drifts_to() {
        let samples: Vec<f32> = (0..40 * CYCLE)
            .map(|i| {
                let from = 300.0 + 1.5 * (i / CYCLE) as f32;
                let t = ((i % CYCLE) as f32 - from) / CYCLE as f32;
                (TAU * t).sin() + 0.5 * (TAU * 3.0 * t).sin()
            })
            .collect();
        let starts = starts(&samples, 1);
        for (row, at) in starts.iter().enumerate() {
            // The wave crosses zero at its beginning and at its middle.
            let off = (at - 300.0 - 1.5 * row as f32).rem_euclid(CYCLE as f32 / 2.0);
            assert!(
                !(2.0..CYCLE as f32 / 2.0 - 2.0).contains(&off),
                "{row}: {at}"
            );
        }
    }

    #[test]
    fn a_voice_keeps_its_formants_at_other_pitches() {
        let level = |h: f32| (-((h - 20.0) / 5.0).powi(2)).exp() + 0.01;
        let mut partials: Vec<_> = (0..65).map(|h| [level(h as f32), 0.0]).collect();
        move_formants(&mut partials, 1, 2.0);
        for (h, p) in partials.iter().enumerate().take(30).skip(1) {
            assert!((p[0] - level(2.0 * h as f32)).abs() < 1e-3, "{h}: {}", p[0]);
        }
    }

    #[test]
    fn a_moving_peak_goes_on_above_the_recording() {
        // One peak that rises half a semitone in each frame, on a steady slope.
        let centre = |frame: usize| 60.0 * (frame as f32 / 24.0).exp2();
        let level = |frame: usize, h: usize| {
            let octaves = (h as f32 / centre(frame)).log2();
            (1.0 + 9.0 * (-(octaves / 0.08).powi(2)).exp()) / h as f32
        };
        let mut frames: Vec<Vec<[f32; 2]>> = (0..14)
            .map(|f| {
                let there = |h: usize| if h <= 75 { level(f, h) } else { 1e-4 };
                (0..160).map(|h| [there(h.max(1)), 0.0]).collect()
            })
            .collect();
        follow(&mut frames, 1, 75);
        // The peak has left the recorded range, by less than frames reach.
        let peak = centre(10).round() as usize;
        assert!(peak > 78 && frames[10][peak][0] > 0.5 * level(10, peak));
        assert!((frames[10][40][0] - level(10, 40)).abs() < 1e-6);
    }

    #[test]
    fn a_sweep_goes_on_before_the_first_recorded_frame() {
        // A low-pass with a resonance that falls by a quarter tone in each frame.
        let corner = |frame: usize| 50.0 * (-(frame as f32) / 24.0).exp2();
        let frame = |f: usize| -> Vec<[f32; 2]> {
            let level = |h: usize| {
                let x = h as f32 / corner(f);
                (1.0 + 9.0 * (-(x.log2() / 0.1).powi(2)).exp()) / (1.0 + x.powi(4))
            };
            (0..129).map(|h| [level(h.max(1)), 0.0]).collect()
        };
        let mut frames: Vec<_> = (0..20).map(|f| frame(f.max(8))).collect();
        go_on(&mut frames, 8, 1, 75);
        let peak = |f: &[[f32; 2]]| (1..129).max_by(|&a, &b| f[a][0].total_cmp(&f[b][0]));
        let [new, was] = [peak(&frames[0]), peak(&frame(0))].map(Option::unwrap);
        assert!(new.abs_diff(was) < 5, "{new} {was}");
        assert_eq!(frames[8], frame(8));
    }
}
