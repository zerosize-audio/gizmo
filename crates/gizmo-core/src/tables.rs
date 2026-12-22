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

use std::collections::BTreeMap;
use std::f32::consts::TAU;
use std::io::{Cursor, Read};

use crate::params::WAVES;
use crate::wave_rom::Zone;

const CYCLE: usize = 2048;
/// More than the longest table of a wave takes as text.
const MAX_ENTRY: u64 = 8 << 20;
const MAX_ENTRIES: usize = 512;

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
    gain: f32,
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

/// ROM frames in one cycle of the table.
fn frames_per_cycle(wave: usize, frame: usize, period: f32) -> usize {
    match wave {
        9 => 7,
        46 => 2,
        _ if (frame as f32) < 1.2 * period => 2,
        _ => 1,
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
            let samples = audio(&text).ok_or_else(|| format!("{name} has no audio"))?;
            tables.insert(wave, Table::new(samples));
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
            table.fill_loop(end, &zones[key], base, region);
        } else {
            table.fill_frames(wave, key, zones, base, region);
        }
        true
    }
}

impl Table {
    fn new(samples: Vec<f32>) -> Self {
        let peak = samples.iter().fold(1e-9f32, |p, x| p.max(x.abs()));
        let slope = |s: &[f32]| {
            let steps: f32 = s.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
            steps / s.iter().map(|x| x * x).sum::<f32>().max(1e-9)
        };
        let quarter = (samples.len() / CYCLE).div_ceil(4) * CYCLE;
        let falling = slope(&samples[..quarter]) > slope(&samples[samples.len() - quarter..]);
        Self {
            gain: 0.95 * 32_767.0 / peak,
            falling,
            samples,
        }
    }

    fn cycle(&self, n: usize) -> &[f32] {
        &self.samples[n * CYCLE..][..CYCLE]
    }

    /// Four periods, of which the last word is the end of the loop.
    fn fill_loop(&self, end: usize, z: &Zone, base: usize, region: &mut [i16]) {
        let mut cycle = self.cycle(0).to_vec();
        cycle.rotate_left(end);
        let len = 4 * (z.end - z.loop_start);
        let wave = period(&harmonics(&cycle), 1, len);
        // Words before the four periods are never played; let them repeat.
        let first = base as isize - z.end as isize;
        for (o, at) in region.iter_mut().zip(first..) {
            *o = (wave[at.rem_euclid(len as isize) as usize] * self.gain) as i16;
        }
    }

    fn fill_frames(
        &self,
        wave: usize,
        key: usize,
        zones: &[Zone],
        base: usize,
        region: &mut [i16],
    ) {
        let own = &zones[key];
        let frame = own.frame().unwrap_or(own.end - own.loop_start);
        let count = |z: &Zone| z.frame().map_or(1, |f| (z.end - z.loop_start) / f);
        // High keys may play a part of the frames of another zone.
        let z = zones
            .iter()
            .filter(|z| {
                z.frame() == own.frame() && z.loop_start <= own.loop_start && z.end >= own.end
            })
            .max_by_key(|z| count(z))
            .unwrap_or(own);
        let n = count(z);
        let step = frames_per_cycle(wave, frame, own.period);
        let mut done = 0;
        while done < region.len() {
            let at = (base + done) as isize - z.loop_start as isize;
            let phase = at.rem_euclid(frame as isize) as usize;
            let i = at.div_euclid(frame as isize).clamp(0, n as isize - 1) as usize;
            let row = self.row(i, n, key, zones.iter().map(count).max().unwrap_or(1));
            let samples = period(&harmonics(self.cycle(row)), step, frame);
            let len = (frame - phase).min(region.len() - done);
            for (o, x) in region[done..done + len].iter_mut().zip(&samples[phase..]) {
                *o = (x * self.gain).clamp(-32_768.0, 32_767.0) as i16;
            }
            done += len;
        }
    }

    /// The cycle recorded while frame `i` of `n` played, in a wave that has up
    /// to `most` frames.
    fn row(&self, i: usize, n: usize, key: usize, most: usize) -> usize {
        // Zones for higher keys leave out the brightest frames, which would alias.
        let (i, n) = match (key > 0 && n * 20 < most * 19, self.falling) {
            (false, _) => (i, n),
            (true, true) => (i, most),
            (true, false) => (most - n + i, most),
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
    fn frames_run_against_the_order_of_the_set() {
        let mut samples = vec![0.0; 131 * CYCLE];
        samples[1] = 1.0;
        let t = Table::new(samples);
        assert_eq!((t.row(13, 14, 0, 14), t.row(0, 14, 0, 14)), (3, 124));
        assert_eq!((t.row(127, 128, 0, 128), t.row(0, 128, 0, 128)), (0, 128));
        // Bright at the end, so a short zone has the start.
        assert_eq!(t.row(9, 64, 1, 128), t.row(9, 128, 0, 128));
    }
}
