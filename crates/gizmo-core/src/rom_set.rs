//! The wave ROM as a zip archive of WAV files that can be edited and loaded again.
//!
//! The ROM has most waves several times, shorter for higher keys, and the files have each
//! only once, from the zone with the most in it. So the archive also has the ROM itself.
//! When it is loaded, a file that still says what the ROM says leaves the ROM's words as
//! they are; any other is laid out anew in all zones of its wave.
//!
//! Files have the usual form of wavetables: 2048 samples for each cycle. A frame of the ROM
//! may hold several cycles that differ; they follow one another in the file.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::f32::consts::TAU;
use std::io::{Cursor, Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};

use zip::write::SimpleFileOptions;

use crate::otto48::ROM_WORDS;
use crate::params::WAVES;
use crate::tables::{is_loop, move_formants};
use crate::wav;
use crate::wave_rom::{
    self, Frames, ROM_TOP, Recording, Region, VOICE, VOICE_KEYS, Zone, below, directory, limits,
    place,
};

const CYCLE: usize = 2048;
const RATE: u32 = 44_100;
/// The files have half the ROM's level: between its words a wave may rise above them.
const LEVEL: f32 = 0.5;
/// A sample this close to the ROM's is the same, whatever program saved it.
const SAME: f32 = 1e-4;
/// The highest word of the ROM.
const TOP: f32 = 32_767.0 / 32_768.0;
/// The most loops the firmware plays of a wave that has them.
const LOOPS: usize = 4;

const ROM: &str = "wave-rom.bin";
const MAX_ENTRY: u64 = 64 << 20;
const MAX_ENTRIES: usize = 512;

const README: &str = "\
The wave ROM of Gizmo as WAV files
==================================

Change any of the files in \"waves\", zip the folder again and pick the zip with
CHOOSE ZIP on Gizmo's ROM page. You can also leave out what you haven't changed,
but keep wave-rom.bin: it is the exact ROM these files were made from, and every
wave without a changed file is taken from it as it is.

- The number at the start of a name says which wave it is. The rest is free.
- A file has cycles of 2048 samples, one after the other, as wavetable editors
  and synthesizers use them. The first cycle is one end of the wave's
  modulation, the last the other.
- Keep the length, and every cycle goes back to where it came from. A wavetable
  of any other length works too: its cycles are spread over the wave.
- 03-1 to 03-8 are the drums, from the lowest keys to the highest. They are
  plain recordings at 44.1 kHz and have a fixed length: longer ones are cut.
- A wave exists several times in the ROM, shorter for higher keys. The file has
  the fullest version. Change it and Gizmo makes all the others from it.
- If the ROM came from a dump or from wavetables, these files have their sounds.
  Don't share them.
- The files have half the level of the ROM, so half of full scale is as loud as
  the ROM gets. Louder waves are turned down to fit.
- Two waves share one place in the ROM and have one file, with both numbers.
";

/// What a file holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Slot {
    /// Panel number of the wave.
    wave: usize,
    /// The zone, for one-shot waves.
    key: Option<usize>,
}

/// Where the frames of each zone of a wave lie.
struct Layout<'a> {
    wave: usize,
    zones: &'a [Zone],
    frames: Vec<Frames>,
    counts: Vec<usize>,
    /// The zone in the file.
    fullest: usize,
    /// Whether the frames are loops, of which the last ones play.
    loops: bool,
    /// Cycles in a frame.
    cycles: usize,
}

impl<'a> Layout<'a> {
    fn new(wave: usize, zones: &'a [Zone], regions: &[Region]) -> Self {
        // The firmware plays the last loops of these, up to four.
        let loops = is_loop(wave);
        let frames: Vec<_> = (0..zones.len())
            .map(|key| {
                let z = &zones[key];
                if z.frame().is_some() || !loops {
                    return Frames::of(zones, key);
                }
                let len = z.end - z.loop_start;
                let region = regions.iter().find(|r| (r.wave, r.key) == (wave, key));
                let space = region.map_or(len, |r| z.end - r.from);
                let count = (space / len).clamp(1, LOOPS);
                Frames {
                    len,
                    start: z.end - count * len,
                    count,
                }
            })
            .collect();
        let counts: Vec<_> = frames.iter().map(|f| f.count).collect();
        let most = counts.iter().copied().max().unwrap_or(1);
        // The first zone is the longest, but may have only every other frame.
        let fullest = if loops || counts[0] * 3 < most * 2 {
            counts.iter().position(|c| *c == most).unwrap_or(0)
        } else {
            0
        };
        let cycles = frames[fullest].len as f32 / zones[fullest].period;
        Self {
            wave,
            zones,
            frames,
            counts,
            fullest,
            loops,
            cycles: cycles.round().max(1.0) as usize,
        }
    }

    /// The wave as a wavetable.
    fn table(&self, rom: &[i16]) -> Vec<f32> {
        let f = &self.frames[self.fullest];
        let sines = sines(f.len);
        (0..f.count)
            .flat_map(|i| {
                let from = f.start + i * f.len;
                let words: Vec<f32> = rom[from..from + f.len].iter().map(|&w| level(w)).collect();
                stretch(&analyse(&words, &sines), self.cycles)
            })
            .collect()
    }

    /// One frame for a zone, at the level of the file.
    fn frame(&self, source: &Source, key: usize, i: usize, sines: &[f32]) -> Vec<f32> {
        let limit = if key == self.fullest || self.wave == VOICE {
            ROM_TOP
        } else {
            limits(self.zones)[key]
        };
        let count = self.counts[key];
        let at = if self.loops {
            let all = self.counts[self.fullest].max(count);
            ((i + all - count) as f32 + 0.5) / all as f32
        } else {
            place(self.wave, i, count, &self.counts)
        };
        let (partials, apart) = source.at(at, self.cycles);
        let mut partials = Cow::Borrowed(partials);
        if self.wave == VOICE && source.whole && VOICE_KEYS[key] != VOICE_KEYS[self.fullest] {
            // The voice was sampled anew for each zone, and kept its formants.
            let up = (VOICE_KEYS[key] - VOICE_KEYS[self.fullest]) as f32 / 12.0;
            move_formants(partials.to_mut(), apart * self.cycles, up.exp2());
        }
        synthesize(&partials, apart, below(limit, sines.len()), sines)
    }

    /// Lays a wavetable out in the words of its zones. Gives the first word and the audio of
    /// each.
    fn lay(&self, source: &Source, rom: &[i16], regions: &[Region]) -> Vec<(usize, Vec<f32>)> {
        // Zones keep their level against the one in the file.
        let loudness = |f: &Frames, count: usize| {
            let end = f.start + f.count * f.len;
            let words = &rom[end - count * f.len..end];
            let sum: f32 = words.iter().map(|&w| level(w).powi(2)).sum();
            (sum / words.len() as f32).sqrt()
        };
        let f = &self.frames[self.fullest];
        let (whole, turns) = (f, sines(f.len));
        let loudest = (0..f.count)
            .map(|i| peak(&self.frame(source, self.fullest, i, &turns)))
            .fold(TOP, f32::max);
        let lay = |region: &Region| {
            let key = region.key;
            let f = &self.frames[key];
            let sines = sines(f.len);
            // Of loops the last ones are the same.
            let count = if self.loops { f.count } else { whole.count };
            let full = loudness(whole, count);
            let gain = if full > 0.0 {
                loudness(f, f.count) / full
            } else {
                1.0
            };
            let gain = gain * TOP / loudest;
            let mut audio = vec![0.0; region.to - region.from];
            f.fill(region.from, &mut audio, |i| {
                let mut frame = self.frame(source, key, i, &sines);
                let gain = gain.min(TOP / peak(&frame).max(1e-9));
                frame.iter_mut().for_each(|x| *x *= gain);
                frame
            });
            (region.from, audio)
        };
        let own = regions.iter().filter(|r| r.wave == self.wave);
        own.map(lay).collect()
    }
}

/// Partials of the frames that a file holds.
struct Source {
    /// Sine and cosine part of each partial.
    frames: Vec<Vec<[f32; 2]>>,
    /// Whether each is a frame of the ROM, with all its cycles, or a single cycle.
    whole: bool,
}

impl Source {
    fn new(audio: &[f32], rate: u32, layout: &Layout) -> Self {
        let len = CYCLE * layout.cycles;
        let f = &layout.frames[layout.fullest];
        if audio.len() == len * f.count {
            let frames = audio.chunks_exact(len).map(|c| shrink(c, f.len / 2));
            return Self {
                frames: frames.collect(),
                whole: true,
            };
        }
        let frames = if audio.len().is_multiple_of(CYCLE) {
            let (cycles, _) = audio.as_chunks::<CYCLE>();
            cycles.iter().map(|c| shrink(c, CYCLE / 2 - 1)).collect()
        } else {
            let mut frames = Recording::new(audio, rate).cycles;
            frames.iter_mut().for_each(|f| f.insert(0, [0.0; 2]));
            frames
        };
        Self {
            frames,
            whole: false,
        }
    }

    /// The partials at a place from 0 to 1, and how many partials of a ROM frame with that
    /// many cycles they lie apart.
    fn at(&self, at: f32, cycles: usize) -> (&[[f32; 2]], usize) {
        let i = (at * self.frames.len() as f32) as usize;
        let frame = &self.frames[i.min(self.frames.len() - 1)];
        (frame, if self.whole { 1 } else { cycles })
    }
}

fn level(word: i16) -> f32 {
    f32::from(word) / 32_768.0
}

fn word(level: f32) -> i16 {
    (level * 32_768.0).round() as i16
}

fn peak(audio: &[f32]) -> f32 {
    audio.iter().fold(0.0, |p, x| p.max(x.abs()))
}

/// One turn of a sine.
fn sines(len: usize) -> Vec<f32> {
    (0..len)
        .map(|i| (TAU * i as f32 / len as f32).sin())
        .collect()
}

/// Sine and cosine at an angle in steps of the table.
fn turn(sines: &[f32], i: usize) -> [f32; 2] {
    // A quarter turn need not be a whole number of steps.
    let n = sines.len();
    if n.is_multiple_of(4) {
        [sines[i % n], sines[(i + n / 4) % n]]
    } else {
        let (s, c) = (TAU * (i % n) as f32 / n as f32).sin_cos();
        [s, c]
    }
}

/// All partials of a frame of any length.
fn analyse(words: &[f32], sines: &[f32]) -> Vec<[f32; 2]> {
    let n = words.len();
    let turns: Vec<_> = (0..n).map(|i| turn(sines, i)).collect();
    (0..=n / 2)
        .map(|h| {
            let mut at = 0;
            let [s, c] = words.iter().fold([0.0; 2], |[s, c], x| {
                let [sin, cos] = turns[at];
                at += h;
                at -= if at >= n { n } else { 0 };
                [s + x * sin, c + x * cos]
            });
            // The constant and the highest partial of an even length are their own mirrors.
            let scale = if h == 0 || 2 * h == n { 1.0 } else { 2.0 };
            [s, c].map(|v| v * scale / n as f32)
        })
        .collect()
}

/// A frame of the ROM from partials that lie `apart`, up to the `highest`.
fn synthesize(partials: &[[f32; 2]], apart: usize, highest: usize, sines: &[f32]) -> Vec<f32> {
    let n = sines.len();
    let turns: Vec<_> = (0..n).map(|i| turn(sines, i)).collect();
    let mut out = vec![0.0; n];
    for (h, [s, c]) in partials.iter().enumerate().take(highest / apart + 1) {
        let (step, mut at) = (h * apart, 0);
        for o in &mut out {
            let [sin, cos] = turns[at];
            *o += s * sin + c * cos;
            at += step;
            at -= if at >= n { n } else { 0 };
        }
    }
    out
}

/// Fourier transform of [`CYCLE`] complex numbers, in place.
fn transform(z: &mut [[f32; 2]; CYCLE], sines: &[f32], forward: bool) {
    for i in 0..CYCLE {
        let j = i.reverse_bits() >> (usize::BITS - CYCLE.trailing_zeros());
        if i < j {
            z.swap(i, j);
        }
    }
    let mut half = 1;
    while half < CYCLE {
        for k in 0..half {
            let [s, c] = turn(sines, k * CYCLE / (2 * half));
            let s = if forward { -s } else { s };
            for a in (k..CYCLE).step_by(2 * half) {
                let ([x, y], [re, im]) = (z[a], z[a + half]);
                let t = [re * c - im * s, re * s + im * c];
                z[a] = [x + t[0], y + t[1]];
                z[a + half] = [x - t[0], y - t[1]];
            }
        }
        half *= 2;
    }
}

/// Partials as so many cycles of 2048 samples. Every `cycles`-th sample is a transform of
/// its own.
fn stretch(partials: &[[f32; 2]], cycles: usize) -> Vec<f32> {
    let n = cycles * CYCLE;
    let (fine, sines) = (sines(n), sines(CYCLE));
    let mut out = vec![0.0; n];
    for r in 0..cycles {
        let mut z = [[0.0; 2]; CYCLE];
        for (h, [s, c]) in partials.iter().enumerate() {
            let [sin, cos] = turn(&fine, h * r);
            let z = &mut z[h % CYCLE];
            z[0] += c * cos + s * sin;
            z[1] += c * sin - s * cos;
        }
        transform(&mut z, &sines, false);
        for (o, z) in out[r..].iter_mut().step_by(cycles).zip(&z) {
            *o = z[0];
        }
    }
    out
}

/// The partials up to the `highest` of audio in cycles of 2048 samples.
fn shrink(audio: &[f32], highest: usize) -> Vec<[f32; 2]> {
    let cycles = audio.len() / CYCLE;
    let (fine, sines) = (sines(audio.len()), sines(CYCLE));
    let mut partials = vec![[0.0; 2]; highest + 1];
    for r in 0..cycles {
        let mut z = [[0.0; 2]; CYCLE];
        for (z, x) in z.iter_mut().zip(audio[r..].iter().step_by(cycles)) {
            z[0] = *x;
        }
        transform(&mut z, &sines, true);
        for (h, p) in partials.iter_mut().enumerate() {
            let [sin, cos] = turn(&fine, h * r);
            let [re, im] = z[h % CYCLE];
            p[0] += re * sin - im * cos;
            p[1] += re * cos + im * sin;
        }
    }
    for (h, p) in partials.iter_mut().enumerate() {
        let scale = if h == 0 { 1.0 } else { 2.0 } / audio.len() as f32;
        *p = p.map(|v| v * scale);
    }
    partials
}

/// Works through a list on a few threads and gives the results in order.
fn each<T: Sync, R: Send>(list: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let next = AtomicUsize::new(0);
    let turn = || {
        let mut done = vec![];
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some(item) = list.get(i) else {
                return done;
            };
            done.push((i, work(item)));
        }
    };
    let mut all: Vec<_> = std::thread::scope(|s| {
        let threads: Vec<_> = (0..threads).map(|_| s.spawn(turn)).collect();
        threads
            .into_iter()
            .flat_map(|t| t.join().expect("the work does not panic"))
            .collect()
    });
    all.sort_by_key(|(i, _)| *i);
    all.into_iter().map(|(_, r)| r).collect()
}

/// The waves of an operating system and where they lie in the ROM.
struct Map {
    waves: Vec<Vec<Zone>>,
    regions: Vec<Region>,
}

impl Map {
    fn new(flash: &[u8]) -> Result<Self, String> {
        let waves = directory(flash).ok_or("This is not Fizmo OS 1.10")?;
        let regions = wave_rom::regions(&waves);
        Ok(Self { waves, regions })
    }

    fn zones(&self, wave: usize) -> &[Zone] {
        &self.waves[wave - 1]
    }

    fn is_shot(&self, wave: usize) -> bool {
        self.zones(wave)[0].mode & 7 == 0
    }

    /// The wave that has the words of this one: itself, unless they share them.
    fn owner(&self, wave: usize) -> usize {
        let first = |w: usize| self.zones(w).iter().map(|z| (z.loop_start, z.end)).min();
        (1..wave).find(|&w| first(w) == first(wave)).unwrap_or(wave)
    }

    /// Everything that has a file, with its name.
    fn slots(&self) -> Vec<(Slot, String)> {
        let mut slots = vec![];
        for wave in (1..=self.waves.len()).filter(|&w| self.owner(w) == w) {
            let plain: String = WAVES[wave - 1]
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect();
            if self.is_shot(wave) {
                for key in 0..self.zones(wave).len() {
                    let slot = Slot {
                        wave,
                        key: Some(key),
                    };
                    slots.push((slot, format!("{wave:02}-{}_{plain}.wav", key + 1)));
                }
            } else {
                let shared = (wave + 1..=self.waves.len()).filter(|&w| self.owner(w) == wave);
                let shared: String = shared.map(|w| format!("+{w:02}")).collect();
                let slot = Slot { wave, key: None };
                slots.push((slot, format!("{wave:02}{shared}_{plain}.wav")));
            }
        }
        slots
    }

    /// What a file is for, by the number its name starts with.
    fn slot(&self, name: &str) -> Result<Slot, String> {
        let digits = |s: &str| s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let (number, rest) = name.split_at(digits(name));
        let wave = number
            .parse()
            .ok()
            .filter(|n| (1..=self.waves.len()).contains(n));
        let wave = wave.ok_or_else(|| {
            format!("{name}: the name has to start with the number of a wave, 01 to 58")
        })?;
        let wave = self.owner(wave);
        if !self.is_shot(wave) {
            return Ok(Slot { wave, key: None });
        }
        let count = self.zones(wave).len();
        let rest = rest.strip_prefix('-').unwrap_or_default();
        let key = rest[..digits(rest)].parse().ok();
        let key = key.filter(|k| (1..=count).contains(k)).ok_or_else(|| {
            format!("{name}: the name has to start with {wave:02}-1 to {wave:02}-{count}")
        })?;
        Ok(Slot {
            wave,
            key: Some(key - 1),
        })
    }

    /// The words of a one-shot zone.
    fn shot(&self, wave: usize, key: usize) -> std::ops::Range<usize> {
        let z = &self.zones(wave)[key];
        z.start.min(z.loop_start)..z.end
    }

    /// What the file of a slot says for this ROM.
    fn audio(&self, slot: Slot, rom: &[i16]) -> Vec<f32> {
        let mut audio = match slot.key {
            Some(key) => rom[self.shot(slot.wave, key)]
                .iter()
                .map(|&w| level(w))
                .collect(),
            None => Layout::new(slot.wave, self.zones(slot.wave), &self.regions).table(rom),
        };
        audio.iter_mut().for_each(|x| *x *= LEVEL);
        audio
    }

    /// New words for a slot, by the first of each part.
    fn words(&self, slot: Slot, rom: &[i16], audio: &[f32], rate: u32) -> Vec<(usize, Vec<f32>)> {
        let loud: Vec<f32> = audio.iter().map(|x| x / LEVEL).collect();
        if let Some(key) = slot.key {
            let words = self.shot(slot.wave, key);
            let mut audio = if rate == RATE {
                loud
            } else {
                wave_rom::resample(&loud, rate)
            };
            audio.resize(words.len(), 0.0);
            return vec![(words.start, audio)];
        }
        let layout = Layout::new(slot.wave, self.zones(slot.wave), &self.regions);
        let source = Source::new(&loud, rate, &layout);
        layout.lay(&source, rom, &self.regions)
    }
}

/// Writes the wave ROM as a zip archive.
///
/// # Errors
///
/// If the operating system has no wave directory, or the ROM the wrong size.
pub fn export(flash: &[u8], rom: &[i16]) -> Result<Vec<u8>, String> {
    let map = Map::new(flash)?;
    if rom.len() != ROM_WORDS {
        return Err("The wave ROM has the wrong size".into());
    }
    let slots = map.slots();
    let files = each(&slots, |(slot, _)| {
        let audio = map.audio(*slot, rom);
        let audio: Vec<i16> = audio.iter().map(|&x| word(x)).collect();
        wav::write(&audio, RATE)
    });
    let dump: Vec<u8> = rom.iter().flat_map(|w| w.to_be_bytes()).collect();
    let bad = |e: &dyn std::fmt::Display| format!("Cannot write the zip archive: {e}");
    let mut zip = zip::ZipWriter::new(Cursor::new(vec![]));
    let options = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(Some(3));
    let texts = [("README.txt", README.as_bytes()), (ROM, &dump[..])];
    let texts = texts.map(|(name, bytes)| (name.to_owned(), bytes));
    let waves = slots.iter().zip(&files);
    let waves = waves.map(|((_, name), file)| (format!("waves/{name}"), &file[..]));
    for (name, bytes) in texts.into_iter().chain(waves) {
        zip.start_file(name, options).map_err(|e| bad(&e))?;
        zip.write_all(bytes).map_err(|e| bad(&e))?;
    }
    Ok(zip.finish().map_err(|e| bad(&e))?.into_inner())
}

/// Reads an archive of [`export`], with any changes made to its files. Also says how many
/// of them have changed.
///
/// # Errors
///
/// Says which file cannot be used, and why.
pub fn import(flash: &[u8], bytes: &[u8]) -> Result<(Box<[i16]>, usize), String> {
    let map = Map::new(flash)?;
    let bad = |e: zip::result::ZipError| format!("Not a readable zip archive: {e}");
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(bad)?;
    let mut rom = None;
    let mut files: BTreeMap<Slot, (String, Vec<u8>)> = BTreeMap::new();
    for i in 0..zip.len().min(MAX_ENTRIES) {
        let entry = zip.by_index(i).map_err(bad)?;
        let path = entry.name().replace('\\', "/");
        let name = path.rsplit('/').next().unwrap_or_default().to_owned();
        let is_wav = name.to_ascii_lowercase().ends_with(".wav");
        // macOS adds files of its own, with names like "._01_SAWTOOTH.wav".
        if name.starts_with('.') || !(is_wav || name == ROM) {
            continue;
        }
        let mut data = vec![];
        entry
            .take(MAX_ENTRY)
            .read_to_end(&mut data)
            .map_err(|e| format!("{name}: {e}"))?;
        if !is_wav {
            let dump = wave_rom::from_dump(&data);
            rom = Some(dump.ok_or_else(|| format!("{ROM} does not have 4 MB"))?);
        } else if let Some((other, _)) = files.insert(map.slot(&name)?, (name.clone(), data)) {
            return Err(format!("{other} and {name} are for the same wave"));
        }
    }
    let mut rom = rom.ok_or_else(|| {
        format!("This zip has no {ROM}. Export the ROM first, then change the files in it")
    })?;
    let files: Vec<_> = files.into_iter().collect();
    let parts = each(&files, |(slot, (name, data))| {
        let (audio, rate) = wav::read(data).map_err(|e| format!("{name}: {e}"))?;
        let now = map.audio(*slot, &rom);
        let same =
            audio.len() == now.len() && audio.iter().zip(&now).all(|(a, b)| (a - b).abs() < SAME);
        Ok((!same).then(|| map.words(*slot, &rom, &audio, rate)))
    });
    let parts = parts.into_iter().collect::<Result<Vec<_>, String>>()?;
    let mut changed = 0;
    for parts in parts.into_iter().flatten() {
        for (from, audio) in parts {
            let words = rom[from..].iter_mut().zip(audio);
            words.for_each(|(o, x)| *o = word(x));
        }
        changed += 1;
    }
    Ok((rom, changed))
}
