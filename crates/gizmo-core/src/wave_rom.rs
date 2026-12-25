//! Procedural replacement for the Fizmo wave ROM.
//!
//! The 4 MB sample ROM is not part of the OS update and is not distributed.
//! The wave *directory* is: it sits in the operating system and gives every
//! wave's address, loop, frame length and tuning. [`synthesize`] reads that
//! directory from the user's OS file and fills each region with newly generated
//! audio, so the unmodified firmware finds in-tune, loopable material exactly
//! where it expects it. The audio holds no recordings of Ensoniq's. It imitates
//! the originals, with settings that were fitted to wavetables of them.

use std::collections::BTreeMap;
use std::f32::consts::TAU;

use crate::otto48::ROM_WORDS;
use crate::shapes::{Frame, Shape};
use crate::tables::{self, Tables};

const DIRECTORY: usize = 0x1_8F78;
const RECORDS: usize = 171;
/// Per multisample: identifying checksum, then the first directory record.
const CHECKSUMS: usize = 0x1_9D48;
const FIRST_RECORD: usize = 0x1_9DD8;
const GROUPS: usize = 72;
/// Waves selectable from the panel, numbered from 1.
pub const WAVES: usize = 58;

/// Where the ROM's waves end, as a part of the rate of their words.
pub(crate) const ROM_TOP: f32 = 0.5;

/// VOWELS holds a voice sampled at four pitches, so that its formants stay
/// where they are when the pitch changes; two of the zones share one of them.
/// The last has only the first frames. Other waves have the same frame in all
/// zones, only shorter. Recorded notes from the zones fit one outline at these
/// keys.
pub(crate) const VOICE: usize = 21;
pub(crate) const VOICE_KEYS: [i32; 5] = [48, 60, 66, 66, 72];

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

/// Writes a zone at this RMS level. `lead` samples come before the first whole
/// frame; frames whose peaks do not fit get softer on their own.
fn store(out: &mut [i16], audio: &[f32], loudness: f32, lead: usize, frame: usize) {
    let rms = (audio.iter().map(|x| x * x).sum::<f32>() / audio.len() as f32).sqrt();
    let gain = loudness / rms.max(1e-9);
    let mut write = |from: usize, to: usize| {
        let audio = &audio[from..to];
        let peak = audio.iter().fold(1e-9f32, |p, x| p.max(x.abs()));
        let gain = gain.min(0.99 / peak) * 32_767.0;
        for (o, x) in out[from..to].iter_mut().zip(audio) {
            *o = (x * gain) as i16;
        }
    };
    let lead = lead.min(audio.len());
    write(0, lead);
    let mut from = lead;
    while from < audio.len() {
        let to = (from + frame).min(audio.len());
        write(from, to);
        from = to;
    }
}

/// Where the frames of a zone lie. High keys may play a part of the frames of
/// another zone; then these are the frames of that one.
pub(crate) struct Frames {
    pub len: usize,
    pub start: usize,
    pub count: usize,
}

impl Frames {
    pub fn of(zones: &[Zone], key: usize) -> Self {
        let own = &zones[key];
        let len = own.frame().unwrap_or(own.end - own.loop_start);
        zones
            .iter()
            .filter(|z| {
                z.frame() == own.frame() && z.loop_start <= own.loop_start && z.end >= own.end
            })
            .map(|z| Self {
                len,
                start: z.loop_start,
                count: z.frame().map_or(1, |f| (z.end - z.loop_start) / f),
            })
            .max_by_key(|f| f.count)
            .unwrap_or(Self {
                len,
                start: own.loop_start,
                count: 1,
            })
    }

    /// Fills the ROM from word `base` on with what `make` returns for each
    /// frame. The first and the last go on into the space around them.
    pub fn fill(&self, base: usize, out: &mut [f32], make: impl Fn(usize) -> Vec<f32>) {
        let mut done = 0;
        while done < out.len() {
            let at = (base + done) as isize - self.start as isize;
            let phase = at.rem_euclid(self.len as isize) as usize;
            let frame = at
                .div_euclid(self.len as isize)
                .clamp(0, self.count as isize - 1);
            let n = (self.len - phase).min(out.len() - done);
            out[done..done + n].copy_from_slice(&make(frame as usize)[phase..phase + n]);
            done += n;
        }
    }
}

/// The highest harmonic in the frames of each zone, as a part of their length.
///
/// The first zone has the wave as it was sampled. Shorter copies for higher keys
/// went through a filter on the way: recorded notes have harmonics up to a
/// quarter of the length at full level and nothing above. A second copy of the
/// same length can only be there because it is duller; let it lose as much as
/// its range lies higher. Zones that share memory are not copies.
pub(crate) fn limits(zones: &[Zone]) -> Vec<f32> {
    let words = |z: &Zone| z.frame().unwrap_or(z.end - z.loop_start);
    let mut limit = ROM_TOP;
    let mut before: Option<&Zone> = None;
    zones
        .iter()
        .map(|z| {
            if let Some(b) = before {
                if words(z) * 5 < words(b) * 4 {
                    limit = 0.25;
                } else if z.loop_start >= b.end || b.loop_start >= z.end {
                    let up = f32::from(z.top_key.saturating_sub(b.top_key)).min(12.0);
                    limit *= (-up / 12.0).exp2();
                }
            }
            before = Some(z);
            limit
        })
        .collect()
}

/// The last partial of a frame that lies below this part of its length. One
/// just at the limit is gone: recorded notes of QUITE ODD lack partial 7 where
/// the frame has 28 words.
pub(crate) fn below(limit: f32, len: usize) -> usize {
    ((limit * len as f32).ceil() as usize).saturating_sub(1)
}

/// Waves that get duller towards their end.
const DULL_END: [usize; 9] = [10, 14, 16, 17, 29, 38, 52, 53, 54];

/// Where frame `i` of a zone lies in the wave, from 0 to 1.
///
/// Zones for higher keys leave out the brightest frames of the first one,
/// which would alias. If that one has only every other frame, the next is the
/// complete wave.
pub(crate) fn place(wave: usize, i: usize, count: usize, counts: &[usize]) -> f32 {
    let most = counts.iter().copied().max().unwrap_or(count);
    let all = if counts[0] * 3 < most * 2 {
        most
    } else {
        counts[0]
    };
    let halved = count == counts[0] && all == most && count * 3 < most * 2;
    let (i, all) = match count * 20 < all * 19 && !halved {
        true if DULL_END.contains(&wave) => (i + all - count, all),
        true => (i, all),
        false => (i, count),
    };
    (i as f32 + 0.5) / all as f32
}

/// Generates the frames of a wave.
fn generate(
    audio: &mut [f32],
    base: usize,
    frames: &Frames,
    zones: &[Zone],
    key: usize,
    wave: usize,
) {
    let cycles = (frames.len as f32 / zones[key].period).max(1.0);
    // The voice was sampled anew for each zone, so none is a shorter copy.
    let limit = if wave == VOICE {
        ROM_TOP
    } else {
        limits(zones)[key]
    };
    let highest = below(limit.min(0.46), frames.len);
    let whole = (cycles - cycles.round()).abs() < 0.06;
    let cycles = if whole { cycles.round() } else { cycles };
    let higher = match VOICE_KEYS.get(key) {
        Some(sampled) if wave == VOICE => (sampled - VOICE_KEYS[0]) as f32 / 12.0,
        _ => 0.0,
    };
    let frame = Frame {
        cycles,
        len: frames.len,
        highest,
        higher,
    };
    let counts: Vec<_> = (0..zones.len())
        .map(|key| Frames::of(zones, key).count)
        .collect();
    frames.fill(base, audio, |i| {
        let u = place(wave, i, frames.count, &counts);
        Shape::of(wave).map_or_else(|| plain(wave, &frame), |shape| shape.frame(u, &frame))
    });
}

/// The waves without a movement: sawtooth, square and the test sine.
fn plain(wave: usize, frame: &Frame) -> Vec<f32> {
    let &Frame { cycles, len, .. } = frame;
    let highest = (frame.highest as f32 / cycles) as usize;
    let harmonics = match wave {
        1 => (1..=highest).step_by(1),
        2 => (1..=highest).step_by(2),
        _ => (1..=1).step_by(1),
    };
    (0..len)
        .map(|i| {
            let turn = TAU * cycles * i as f32 / len as f32;
            harmonics
                .clone()
                .map(|h| (h as f32 * turn).sin() / h as f32)
                .sum()
        })
        .collect()
}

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
    pub(crate) audio: Vec<f32>,
    /// Sine and cosine part of each harmonic, per cycle.
    pub(crate) cycles: Vec<Vec<[f32; 2]>>,
}

/// Audio at the rate of the ROM's one-shot waves.
pub(crate) fn resample(audio: &[f32], rate: u32) -> Vec<f32> {
    let step = rate as f32 / 44_100.0;
    (0..(audio.len() as f32 / step) as usize)
        .map(|i| {
            let at = i as f32 * step;
            let (n, t) = (at as usize, at.fract());
            let next = audio.get(n + 1).copied().unwrap_or(0.0);
            audio[n.min(audio.len() - 1)] * (1.0 - t) + next * t
        })
        .collect()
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
        Self {
            audio: resample(audio, rate),
            cycles,
        }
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
    build(flash, &BTreeMap::new(), None)
}

/// Like [`synthesize`], with the user's recordings in place of some waves,
/// keyed by panel number.
#[must_use]
pub fn synthesize_with(
    flash: &[u8],
    recordings: &BTreeMap<usize, Recording>,
) -> Option<Box<[i16]>> {
    build(flash, recordings, None)
}

/// Like [`synthesize`], with the waves of a set of wavetables.
#[must_use]
pub fn synthesize_from(flash: &[u8], tables: &Tables) -> Option<Box<[i16]>> {
    build(flash, &BTreeMap::new(), Some(tables))
}

/// The words of the ROM that belong to one zone.
pub(crate) struct Region {
    /// Panel number of the wave, and which of its zones.
    pub wave: usize,
    pub key: usize,
    pub from: usize,
    pub to: usize,
}

/// Cuts the ROM up between the zones. One that lies within another only gets the words up to
/// its end, and the other the rest; of zones with the same end the first gets them all.
pub(crate) fn regions(waves: &[Vec<Zone>]) -> Vec<Region> {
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
    zones
        .into_iter()
        .map(|(wave, key, z)| {
            let region = Region {
                wave,
                key,
                from,
                to: z.end + 2,
            };
            from = region.to;
            region
        })
        .collect()
}

fn build(
    flash: &[u8],
    recordings: &BTreeMap<usize, Recording>,
    tables: Option<&Tables>,
) -> Option<Box<[i16]>> {
    let waves = directory(flash)?;
    let mut rom = vec![0i16; ROM_WORDS].into_boxed_slice();
    let regions = regions(&waves);
    let mut from = regions.first().map_or(0, |r| r.from);
    let mut jobs = Vec::with_capacity(regions.len());
    let mut rest = &mut rom[from..];
    for r in regions {
        let (region, tail) = rest.split_at_mut(r.to - from);
        jobs.push((r.wave, r.key, from, region));
        (rest, from) = (tail, r.to);
    }
    // Independent regions: share them between a few threads.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    jobs.sort_by_key(|j| core::cmp::Reverse(j.3.len()));
    let mut lots: Vec<Vec<_>> = (0..threads).map(|_| Vec::new()).collect();
    for (i, job) in jobs.into_iter().enumerate() {
        lots[i % threads].push(job);
    }
    let waves = &waves;
    std::thread::scope(|s| {
        for lot in lots {
            s.spawn(move || {
                for (wave, key, base, region) in lot {
                    let zones = &waves[wave - 1];
                    if !tables.is_some_and(|t| t.fill(wave, key, zones, base, region)) {
                        fill(wave, key, zones, base, region, recordings.get(&wave));
                    }
                }
            });
        }
    });
    Some(rom)
}

fn fill(
    wave: usize,
    key: usize,
    zones: &[Zone],
    base: usize,
    region: &mut [i16],
    own: Option<&Recording>,
) {
    let z = &zones[key];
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
            None => {
                let mut frames = Frames::of(zones, key);
                if tables::is_loop(wave) {
                    // The firmware plays the last one to four loops' worth of
                    // these: a burst, and the silence before it.
                    frames.start = z.end - frames.len;
                    frames.count = 1;
                    generate(&mut audio, base, &frames, zones, key, wave);
                    audio[..frames.start - base].fill(0.0);
                } else {
                    generate(&mut audio, base, &frames, zones, key, wave);
                }
            }
        }
    }
    let Some(shape) = Shape::of(wave).filter(|_| own.is_none()) else {
        return store(region, &audio, 0.22, 0, audio.len());
    };
    // Silence before a burst does not count towards its level.
    let silent = audio.iter().take_while(|x| **x == 0.0).count();
    let silent = if tables::is_loop(wave) { silent } else { 0 };
    let (quiet, region) = region.split_at_mut(silent);
    quiet.fill(0);
    let (lead, frame) = match z.frame() {
        Some(frame) => ((z.loop_start - base.min(z.loop_start)) % frame, frame),
        None => (0, region.len()),
    };
    store(region, &audio[silent..], shape.loudness(key), lead, frame);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_zones_leave_out_the_bright_frames() {
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        assert!(near(place(16, 0, 55, &[128, 55]), 73.5 / 128.0));
        assert!(near(place(11, 51, 52, &[128, 52]), 51.5 / 128.0));
        // The first zone has every other frame here.
        let counts = [19, 37, 32];
        assert!(near(place(29, 0, 19, &counts), 0.5 / 19.0));
        assert!(near(place(29, 0, 37, &counts), 0.5 / 37.0));
        assert!(near(place(29, 0, 32, &counts), 5.5 / 37.0));
    }

    #[test]
    fn rejects_images_without_a_directory() {
        assert!(directory(&[]).is_none());
        assert!(directory(&vec![0xFF; 0x10_0000]).is_none());
    }

    fn frames(len: usize, count: usize) -> Frames {
        Frames {
            len,
            start: 0,
            count,
        }
    }

    fn zone(len: usize) -> Zone {
        Zone {
            top_key: 127,
            mode: 2,
            period: 100.0,
            start: 0,
            loop_start: 0,
            end: len,
        }
    }

    #[test]
    fn periodic_regions_loop_without_a_step() {
        let mut audio = vec![0.0; 102];
        generate(&mut audio, 0, &frames(100, 1), &[zone(100)], 0, 1);
        assert!((audio[0] - audio[100]).abs() < 1e-4 && (audio[1] - audio[101]).abs() < 1e-3);
        assert!(audio.iter().any(|x| x.abs() > 0.5));
    }

    #[test]
    fn frames_reach_into_the_space_around_them() {
        let mut out = vec![0.0; 9];
        let frames = Frames {
            len: 2,
            start: 11,
            count: 3,
        };
        frames.fill(10, &mut out, |i| vec![i as f32, i as f32 + 0.5]);
        assert_eq!(out, [0.5, 0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 2.0, 2.5]);
    }

    #[test]
    fn every_wave_makes_sound() {
        for w in (1..=WAVES).filter(|&w| w != 3) {
            let mut audio = vec![0.0; 600];
            generate(&mut audio, 0, &frames(200, 3), &[zone(200)], 0, w);
            let power = audio.iter().map(|x| x * x).sum::<f32>();
            assert!(power.is_finite() && power > 1e-6, "wave {w}: {power}");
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

    #[test]
    fn shorter_and_repeated_zones_are_duller() {
        let at = |top_key, start, len| Zone {
            top_key,
            start,
            loop_start: start,
            end: start + len,
            ..zone(len)
        };
        let limits = limits(&[at(60, 0, 400), at(72, 400, 400), at(84, 800, 100)]);
        assert_eq!(limits[0], ROM_TOP);
        assert!(limits[1] < limits[0]);
        assert_eq!(limits[2], 0.25);
        assert_eq!([28, 29, 100].map(|len| below(0.25, len)), [6, 7, 24]);
        // Zones on the same words sound the same.
        let shared = super::limits(&[at(60, 0, 400), at(72, 0, 400)]);
        assert_eq!(shared[0], shared[1]);
    }
}
