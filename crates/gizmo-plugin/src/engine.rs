//! Runs the emulated instrument on its own thread and connects it to the audio
//! thread and the editor.
//!
//! Three parties share [`Shared`]: the audio thread, which only touches rings
//! and atomics; the editor, which reads a [`View`] and leaves edits in it; and
//! the worker, which owns the [`Machine`]. The worker's code is sequential. It
//! plays the instrument a little further whenever an edit needs time, so audio
//! keeps flowing while a menu is being worked through.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering::{AcqRel, Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::{self, JoinHandle, Thread};
use std::time::{Duration, Instant};
use std::{fs, path::PathBuf};

use crossbeam_queue::SegQueue;
use gizmo_core::machine::{Machine, SAMPLE_RATE};
use gizmo_core::panel::Led;
use gizmo_core::params::{self, EDIT_MS, preset};
use gizmo_core::rom_set;
use gizmo_core::settings::{BASE_CHANNEL, SETTINGS};
use rtrb::{Consumer, Producer, RingBuffer};
use serde::{Deserialize, Serialize};

use crate::banks::{self, Id, OWN_PRESETS, SaveTo};
use crate::files::{Settings, Store};
use crate::patch::{Patch, Target};

/// Samples rendered between looks at the queues.
const CHUNK: usize = 32;
/// Least amount of audio kept ready, about 12 ms.
pub const LEAD: usize = 512;
pub const AUDIO_RING: usize = 16_384;
const MIDI_RING: usize = 2048;
/// Pending edits from which the instrument is muted and run at full speed.
const BULK: usize = 24;
/// Time from a program change until the edit buffer can be trusted.
const LOADED: usize = ms(80);

const fn ms(n: usize) -> usize {
    n * SAMPLE_RATE as usize / 1000
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Status {
    #[default]
    Idle,
    NoOs,
    Booting,
    Running,
    Failed,
}

impl Status {
    const ALL: [Self; 5] = [
        Self::Idle,
        Self::NoOs,
        Self::Booting,
        Self::Running,
        Self::Failed,
    ];
}

/// The front panel as the editor draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelView {
    pub digits: [u8; 4],
    pub punctuation: u8,
    pub leds: [Led; 32],
}

/// What a project keeps.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    /// The edited preset; `None` leaves the instrument as it starts.
    pub patch: Option<Patch>,
    /// SysEx the preset was imported from, if it was.
    pub sysex: Option<Vec<u8>>,
}

/// State shown by the editor. Only the editor and the worker lock it.
#[derive(Default)]
pub struct View {
    pub patch: Patch,
    /// The preset as it was loaded, to mark edited values.
    pub reference: Patch,
    pending: BTreeMap<Target, i16>,
    pub panel: Option<PanelView>,
    pub names: Vec<String>,
    pub rom: String,
    pub message: Option<String>,
    /// Waits for the worker to become a project's state.
    restore: Option<Project>,
    /// The dump the preset came from, unless it is one of the instrument's.
    pub sysex: Option<Arc<Vec<u8>>>,
    /// Where the preset was last saved, for the editor to take.
    pub saved: Option<(Id, usize)>,
    /// A ROM was just read from a zip with this many changed files, for the editor to start.
    pub zip: Option<usize>,
}

pub enum Control {
    /// Start, or start over with other files.
    Boot(Settings),
    /// Apply the project stored with [`Shared::restore`].
    Restore,
    Preset(usize),
    Midi([u8; 3]),
    Button(u8, bool),
    Knob(usize, u16),
    /// Play a preset dump. It takes the place of the edited preset and is stored nowhere.
    Load(Arc<Vec<u8>>),
    Export(PathBuf),
    /// Save the preset with its edits to a bank, under a name.
    SaveTo(SaveTo, String),
    /// Write the wave ROM that plays now as a zip of WAV files.
    ExportRom(PathBuf),
    /// Write a bank of the instrument, 0 or 1, as one file.
    ExportBank(u8, PathBuf),
    Panic,
}

#[derive(Clone, Copy, Debug)]
pub struct MidiEvent {
    /// Native sample at which it is due.
    pub at: u64,
    pub data: [u8; 3],
    pub len: u8,
}

/// Host parameters that turn real controls: the five FIZMO knobs, the mod
/// wheel, keyboard pressure and MIDI volume.
pub const DIALS: usize = 8;
const DIAL_KNOBS: [usize; 7] = [9, 13, 6, 5, 3, 24, 25];

/// The last audio the plugin put out, for the analyzer.
pub struct AnalyzerRing {
    frames: Box<[[AtomicU32; 2]]>,
    head: AtomicU64,
    rate: AtomicU32,
}

impl AnalyzerRing {
    pub const LEN: usize = 16_384;

    fn new() -> Self {
        Self {
            frames: (0..Self::LEN)
                .map(|_| [const { AtomicU32::new(0) }; 2])
                .collect(),
            head: AtomicU64::new(0),
            rate: AtomicU32::new(SAMPLE_RATE),
        }
    }

    pub fn set_rate(&self, rate: f32) {
        self.rate.store(rate as u32, Relaxed);
    }

    #[must_use]
    pub fn rate(&self) -> f32 {
        self.rate.load(Relaxed) as f32
    }

    #[inline]
    pub fn push(&self, x: [f32; 2]) {
        let head = self.head.load(Relaxed);
        let frame = &self.frames[head as usize % Self::LEN];
        frame
            .iter()
            .zip(x)
            .for_each(|(f, x)| f.store(x.to_bits(), Relaxed));
        self.head.store(head + 1, Release);
    }

    /// Copies the latest frames, oldest first.
    pub fn latest(&self, out: &mut [[f32; 2]]) {
        let from = self.head.load(Acquire) + Self::LEN as u64 - out.len().min(Self::LEN) as u64;
        for (i, o) in out.iter_mut().take(Self::LEN).enumerate() {
            let frame = &self.frames[(from as usize + i) % Self::LEN];
            *o = [0, 1].map(|c| f32::from_bits(frame[c].load(Relaxed)));
        }
    }
}

pub struct Shared {
    status: AtomicU8,
    /// Set while the worker makes no sound on purpose.
    pub silent: AtomicBool,
    stop: AtomicBool,
    pub offline: AtomicBool,
    /// Whether the output goes through the instrument's converter.
    pub dac: AtomicBool,
    /// Asks the worker to release every note.
    pub flush: AtomicBool,
    /// Samples the audio thread has taken.
    pub consumed: AtomicU64,
    pub lead: AtomicU32,
    pub underruns: AtomicU32,
    /// Speed as a multiple of real time, times 100.
    pub speed: AtomicU32,
    pub boot_ms: AtomicU32,
    pub voices: AtomicU8,
    /// MIDI channel presets play on, from 0.
    pub base_channel: AtomicU8,
    dials: [AtomicU8; DIALS],
    /// Dials that moved, one bit each.
    turned: AtomicU8,
    /// Dials that are away from where the instrument starts.
    away: AtomicU8,
    pub analyzer: AnalyzerRing,
    control: SegQueue<Control>,
    view: Mutex<View>,
    worker: OnceLock<Thread>,
    pub store: Store,
}

impl Shared {
    #[must_use]
    pub fn new(store: Store) -> Arc<Self> {
        Arc::new(Self {
            status: AtomicU8::new(Status::Idle as u8),
            silent: AtomicBool::new(true),
            stop: AtomicBool::new(false),
            offline: AtomicBool::new(false),
            dac: AtomicBool::new(false),
            flush: AtomicBool::new(false),
            consumed: AtomicU64::new(0),
            lead: AtomicU32::new(LEAD as u32),
            underruns: AtomicU32::new(0),
            speed: AtomicU32::new(0),
            boot_ms: AtomicU32::new(0),
            voices: AtomicU8::new(0),
            base_channel: AtomicU8::new(0),
            dials: [const { AtomicU8::new(0) }; DIALS],
            turned: AtomicU8::new(0),
            away: AtomicU8::new(0),
            analyzer: AnalyzerRing::new(),
            control: SegQueue::new(),
            view: Mutex::default(),
            worker: OnceLock::new(),
            store,
        })
    }

    #[must_use]
    pub fn status(&self) -> Status {
        Status::ALL[usize::from(self.status.load(Acquire))]
    }

    fn set_status(&self, s: Status) {
        self.status.store(s as u8, Release);
    }

    /// The editor's state. Never call this on the audio thread.
    pub fn view(&self) -> MutexGuard<'_, View> {
        self.view.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn send(&self, c: Control) {
        self.control.push(c);
        self.wake();
    }

    #[inline]
    pub fn wake(&self) {
        if let Some(t) = self.worker.get() {
            t.unpark();
        }
    }

    /// Asks for one value; a newer request replaces one still waiting.
    pub fn edit(&self, t: Target, value: i16) {
        let mut view = self.view();
        view.patch.set(t, value);
        view.pending.insert(t, value);
        drop(view);
        self.wake();
    }

    /// Asks for all the edits that lead to `patch`.
    pub fn apply(&self, patch: &Patch) {
        let mut view = self.view();
        if !patch.reachable_from(&view.patch) {
            let project = Project {
                patch: Some(patch.clone()),
                sysex: view.sysex.as_deref().cloned(),
            };
            drop(view);
            return self.restore(project);
        }
        for (t, v) in patch.changes_from(&view.patch) {
            view.patch.set(t, v);
            view.pending.insert(t, v);
        }
        drop(view);
        self.wake();
    }

    /// Edits not yet taken in by the instrument.
    #[must_use]
    pub fn waiting(&self) -> usize {
        self.view().pending.len()
    }

    pub fn restore(&self, project: Project) {
        self.view().restore = Some(project);
        self.send(Control::Restore);
    }

    /// The state to save in a project.
    #[must_use]
    pub fn project(&self) -> Project {
        let view = self.view();
        // Until the worker gets to it, the project to restore is the state.
        view.restore.clone().unwrap_or_else(|| Project {
            patch: (!view.patch.settings.is_empty()).then(|| view.patch.clone()),
            sysex: view.sysex.as_deref().cloned(),
        })
    }

    /// Turns a host dial to `0..=127`; `rest` is where it starts.
    pub fn dial(&self, n: usize, value: u8, rest: u8) {
        self.dials[n].store(value, Relaxed);
        let bit = 1 << n;
        if value == rest {
            self.away.fetch_and(!bit, Relaxed);
        } else {
            self.away.fetch_or(bit, Relaxed);
        }
        self.turned.fetch_or(bit, Release);
    }

    /// Reads a zip with a ROM beside the editor; [`View::zip`] says when it is there.
    pub fn import_rom(self: &Arc<Self>, path: PathBuf) {
        let shared = Arc::clone(self);
        self.say("Reading the zip...");
        thread::spawn(move || match shared.store.import_zip(&path) {
            Ok(changed) => shared.view().zip = Some(changed),
            Err(e) => shared.say(e),
        });
    }

    fn say(&self, message: impl Into<String>) {
        self.view().message = Some(message.into());
    }
}

/// The audio thread's end.
pub struct Engine {
    pub audio: Consumer<[f32; 2]>,
    pub midi: Producer<MidiEvent>,
    pub input: Producer<[f32; 2]>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    /// How long this block may wait for samples.
    patience: Option<Instant>,
}

impl Engine {
    /// Starts the worker, which boots the instrument with `settings`.
    ///
    /// # Panics
    ///
    /// If the system cannot start a thread.
    #[must_use]
    pub fn start(shared: &Arc<Shared>, settings: Settings) -> Self {
        let (to_host, audio) = RingBuffer::new(AUDIO_RING);
        let (midi, from_host) = RingBuffer::new(MIDI_RING);
        let (input, line_in) = RingBuffer::new(AUDIO_RING);
        shared.stop.store(false, Release);
        shared.set_status(Status::Booting);
        shared.dac.store(settings.dac, Relaxed);
        shared.send(Control::Boot(settings));
        let own = Arc::clone(shared);
        let thread = thread::Builder::new()
            .name("gizmo".into())
            .spawn(move || {
                let _ = own.worker.set(thread::current());
                if !own.offline.load(Relaxed) {
                    crate::priority::raise();
                }
                Worker::new(own, to_host, from_host, line_in).run();
            })
            .expect("the system can start a thread");
        Self {
            audio,
            midi,
            input,
            shared: Arc::clone(shared),
            thread: Some(thread),
            patience: None,
        }
    }

    /// Starts a block that lasts `time`. Hosts that work ahead ask for several
    /// at once, faster than the worker has them ready. It takes about a tenth
    /// of `time`, so waiting for it beats a gap.
    pub fn begin(&mut self, time: Duration) {
        self.patience = Some(Instant::now() + time * 3 / 4);
    }

    /// Waits for the worker, but not beyond the patience of this block.
    #[cold]
    fn wait(&mut self) -> Option<[f32; 2]> {
        let until = self.patience?;
        while !self.shared.silent.load(Relaxed)
            && self.shared.status() == Status::Running
            && Instant::now() < until
        {
            self.shared.wake();
            // Leaves the core to the worker, should it need this one.
            thread::sleep(Duration::from_micros(50));
            if let Ok(x) = self.audio.pop() {
                self.shared.consumed.fetch_add(1, Release);
                return Some(x);
            }
        }
        // The rest of the block does not wait either.
        self.patience = None;
        None
    }

    /// Next native sample; silence if there is none.
    #[inline]
    pub fn pull(&mut self) -> [f32; 2] {
        if let Ok(x) = self.audio.pop() {
            self.shared.consumed.fetch_add(1, Release);
            return x;
        }
        if self.shared.offline.load(Relaxed) && self.shared.status() != Status::Failed {
            // A bounce has to wait for every sample, however long it takes.
            let start = Instant::now();
            while self.shared.status() != Status::NoOs && start.elapsed().as_secs() < 20 {
                self.shared.wake();
                thread::sleep(Duration::from_micros(100));
                if let Ok(x) = self.audio.pop() {
                    self.shared.consumed.fetch_add(1, Release);
                    return x;
                }
            }
        }
        if let Some(x) = self.wait() {
            return x;
        }
        if !self.shared.silent.load(Relaxed) && self.shared.status() == Status::Running {
            self.shared.underruns.fetch_add(1, Relaxed);
        }
        [0.0; 2]
    }

    /// Discards audio that is waiting and lets the instrument fall silent.
    pub fn flush(&mut self) {
        let mut n = 0;
        while self.audio.pop().is_ok() {
            n += 1;
        }
        self.shared.consumed.fetch_add(n, Release);
        self.shared.flush.store(true, Release);
        self.shared.wake();
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shared.stop.store(true, Release);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
        self.shared.set_status(Status::Idle);
    }
}

struct Worker {
    machine: Option<Machine>,
    out: Output,
    shared: Arc<Shared>,
    /// Preset the reference copy was taken from.
    known: Option<usize>,
    /// When to publish next.
    due: u64,
    /// Preset chosen while an effect was loading, to be chosen once more.
    early: Option<usize>,
    names_stale: bool,
    save: Option<(SaveTo, String)>,
}

/// Everything that lets the instrument play on, apart from the instrument.
struct Output {
    shared: Arc<Shared>,
    audio: Producer<[f32; 2]>,
    midi: Consumer<MidiEvent>,
    line_in: Consumer<[f32; 2]>,
    /// Samples handed to the audio thread, and samples rendered in all.
    produced: u64,
    clock: u64,
    muted: bool,
    /// The host takes no audio at the moment.
    idle: bool,
    /// The host has sent a program change.
    chosen: bool,
    busy: Duration,
    rendered: u64,
}

impl Output {
    fn stopping(&self) -> bool {
        self.shared.stop.load(Acquire)
    }

    /// Waits until the audio thread wants more. Gives up when it seems to have
    /// stopped, so that edits still go through while the host is idle.
    fn room(&mut self) -> bool {
        let start = Instant::now();
        loop {
            let ahead = self
                .produced
                .saturating_sub(self.shared.consumed.load(Acquire));
            if ahead < u64::from(self.shared.lead.load(Relaxed)) && self.audio.slots() >= CHUNK {
                self.idle = false;
                return true;
            }
            self.shared.silent.store(false, Relaxed);
            self.idle |= start.elapsed() > Duration::from_millis(100);
            if self.idle || self.stopping() {
                return false;
            }
            thread::park_timeout(Duration::from_millis(5));
        }
    }

    fn deliver(&mut self, m: &mut Machine) {
        while let Ok(e) = self.midi.peek().copied()
            && e.at < self.produced + CHUNK as u64
        {
            let _ = self.midi.pop();
            let base = self.shared.base_channel.load(Relaxed);
            self.chosen |= e.data[0] == 0xC0 | base;
            m.midi(&e.data[..usize::from(e.len)]);
        }
        let turned = self.shared.turned.swap(0, Acquire);
        for n in (0..DIALS).filter(|n| turned >> n & 1 != 0) {
            let v = self.shared.dials[n].load(Relaxed);
            match DIAL_KNOBS.get(n) {
                // Centred at 64, like the real pots.
                Some(&knob) => m.knob(knob, u16::from(v) * 8 + u16::from(v / 18)),
                None => m.midi(&[0xB0 | self.shared.base_channel.load(Relaxed), 7, v]),
            }
        }
    }

    /// Plays the instrument for `n` samples.
    fn advance(&mut self, m: &mut Machine, n: usize) {
        let mut left = n;
        while left > 0 && !self.stopping() {
            let len = left.min(CHUNK);
            let audible = !self.muted && self.room();
            let mut block = [[0.0; 2]; CHUNK];
            if audible {
                self.deliver(m);
                // Drop what piled up while nobody listened.
                let spare = self.line_in.slots().saturating_sub(AUDIO_RING / 2);
                for _ in 0..spare {
                    let _ = self.line_in.pop();
                }
                for x in &mut block[..len] {
                    *x = self.line_in.pop().unwrap_or_default();
                }
            }
            let start = Instant::now();
            m.render(&mut block[..len]);
            self.busy += start.elapsed();
            self.rendered += len as u64;
            self.clock += len as u64;
            if audible {
                for x in &block[..len] {
                    let _ = self.audio.push(*x);
                }
                self.produced += len as u64;
            }
            left -= len;
        }
        if self.busy > Duration::from_millis(150) || self.rendered > 2 * u64::from(SAMPLE_RATE) {
            let seconds = self.rendered as f64 / f64::from(SAMPLE_RATE);
            let speed = seconds / self.busy.as_secs_f64() * 100.0;
            self.shared.speed.store(speed as u32, Relaxed);
            (self.busy, self.rendered) = (Duration::ZERO, 0);
        }
    }

    fn mute(&mut self, on: bool) {
        self.muted = on;
        if on {
            self.shared.silent.store(true, Relaxed);
        }
    }
}

impl Worker {
    fn new(
        shared: Arc<Shared>,
        audio: Producer<[f32; 2]>,
        midi: Consumer<MidiEvent>,
        line_in: Consumer<[f32; 2]>,
    ) -> Self {
        let produced = shared.consumed.load(Acquire);
        Self {
            machine: None,
            out: Output {
                shared: Arc::clone(&shared),
                audio,
                midi,
                line_in,
                produced,
                clock: 0,
                muted: false,
                idle: false,
                chosen: false,
                busy: Duration::ZERO,
                rendered: 0,
            },
            shared,
            known: None,
            due: 0,
            early: None,
            names_stale: true,
            save: None,
        }
    }

    fn run(mut self) {
        let mut used = Instant::now();
        while !self.out.stopping() {
            if let Some(c) = self.shared.control.pop() {
                self.control(c);
                used = Instant::now();
                continue;
            }
            if self.save.is_some() && self.shared.waiting() == 0 {
                self.save();
            }
            let Some(m) = &mut self.machine else {
                thread::park_timeout(Duration::from_millis(50));
                continue;
            };
            if let Some(n) = self.early
                && m.takes_effects()
            {
                self.early = None;
                if m.preset() == n {
                    load(m, &mut self.out, n);
                    self.known = None;
                }
            }
            if self.shared.flush.swap(false, AcqRel) {
                silence(m, self.shared.base_channel.load(Relaxed));
            }
            // The editor may hold this and be interrupted; the sound goes on.
            let (edit, waiting) = if let Ok(mut view) = self.shared.view.try_lock() {
                let n = view.pending.len();
                // Choosing the preset again would undo them.
                let next = if self.early.is_none() {
                    view.pending.pop_first()
                } else {
                    None
                };
                (next, n)
            } else {
                (None, 0)
            };
            if let Some((t, v)) = edit {
                if waiting > BULK && !self.out.muted {
                    silence(m, self.shared.base_channel.load(Relaxed));
                    self.out.mute(true);
                }
                apply(m, &mut self.out, t, v);
                if waiting == 1 {
                    self.out.mute(false);
                }
                used = Instant::now();
            } else if self.out.idle && !self.out.room() {
                // Nobody listens. Follow the editor for a while, then rest.
                if used.elapsed() < Duration::from_secs(3) {
                    thread::park_timeout(Duration::from_micros(700));
                    self.out.advance(m, CHUNK);
                } else {
                    thread::park_timeout(Duration::from_millis(50));
                }
            } else {
                self.out.advance(m, CHUNK);
            }
            if self.out.clock >= self.due && self.shared.view.try_lock().is_ok() {
                self.publish();
            }
        }
    }

    fn boot(&mut self, settings: &Settings) {
        let s = Arc::clone(&self.shared);
        self.machine = None;
        s.silent.store(true, Relaxed);
        s.set_status(Status::Booting);
        let start = Instant::now();
        let images = match s.store.images(settings) {
            Ok(Some(images)) => images,
            Ok(None) => return s.set_status(Status::NoOs),
            Err(e) => {
                s.say(e);
                return s.set_status(Status::Failed);
            }
        };
        let mut m = Machine::new(images.flash, images.rom);
        if !m.boot() {
            s.say("The operating system did not start");
            return s.set_status(Status::Failed);
        }
        s.boot_ms.store(start.elapsed().as_millis() as u32, Relaxed);
        {
            let mut view = s.view();
            view.rom = images.rom_label;
            view.message = images.warning;
            view.pending.clear();
        }
        self.machine = Some(m);
        self.early = None;
        (self.known, self.names_stale) = (None, true);
        s.turned.fetch_or(s.away.load(Relaxed), Relaxed);
        self.publish();
        if s.view().restore.is_some() {
            self.restore();
        }
        s.set_status(Status::Running);
    }

    /// Has a copy of the instrument dump its preset, and puts that in a bank. If the sound is
    /// still the same then, the saved preset takes its place.
    fn save(&mut self) {
        let (Some(m), Some((to, name))) = (&self.machine, self.save.take()) else {
            return;
        };
        let (mut copy, shared) = (m.clone(), Arc::clone(&self.shared));
        let before = Patch::read(&copy);
        thread::spawn(move || {
            // The last edits may still be on their way in.
            copy.skip(ms(50));
            for _ in 0..30 {
                if copy.takes_effects() {
                    break;
                }
                copy.skip(ms(50));
            }
            let dump = copy.export().and_then(|m| banks::parse(&m).pop());
            let Some(dump) = dump.map(|d| d.named(&name)) else {
                return shared.say("The instrument sent no dump");
            };
            match shared.store.save_preset(&dump, &to) {
                Ok((place, bank)) => {
                    let mut view = shared.view();
                    view.message = Some(format!("Saved {} to {bank}", dump.name));
                    if view.pending.is_empty() && view.patch == before {
                        view.saved = Some(place);
                        drop(view);
                        shared.send(Control::Load(dump.bytes));
                    }
                }
                Err(e) => shared.say(e),
            }
        });
    }

    fn restore(&mut self) {
        let Some(m) = &mut self.machine else { return };
        let Some(project) = self.shared.view().restore.clone() else {
            return;
        };
        self.out.mute(true);
        silence(m, self.shared.base_channel.load(Relaxed));
        self.early = None;
        settle(m, &mut self.out);
        if let Some(patch) = &project.patch {
            load(m, &mut self.out, patch.preset);
        }
        if let Some(sysex) = &project.sysex {
            receive(m, &mut self.out, sysex);
        }
        self.known = Some(m.preset());
        let now = Patch::read(m);
        {
            let mut view = self.shared.view();
            view.reference = now.clone();
            view.sysex = project.sysex.clone().map(Arc::new);
            view.pending.clear();
        }
        if let Some(patch) = &project.patch {
            for (t, v) in patch.changes_from(&now) {
                apply(m, &mut self.out, t, v);
            }
        }
        self.out.mute(false);
        self.shared.view().restore = None;
        self.shared
            .turned
            .fetch_or(self.shared.away.load(Relaxed), Relaxed);
        self.publish();
    }

    fn control(&mut self, c: Control) {
        if let Control::Boot(settings) = &c {
            return self.boot(settings);
        }
        let Some(m) = &mut self.machine else { return };
        match c {
            Control::Boot(_) => {}
            Control::Restore => self.restore(),
            Control::Preset(n) => {
                {
                    let mut view = self.shared.view();
                    view.pending.clear();
                    view.sysex = None;
                }
                self.early = (!m.takes_effects()).then_some(n);
                load(m, &mut self.out, n);
                self.known = None;
                self.publish();
            }
            Control::Midi(bytes) => {
                let len = if matches!(bytes[0] & 0xF0, 0xC0 | 0xD0) {
                    2
                } else {
                    3
                };
                m.midi(&bytes[..len]);
            }
            Control::Button(n, down) => m.button(n, down),
            Control::Knob(n, position) => m.knob(n, position),
            Control::Load(sysex) => {
                self.shared.view().pending.clear();
                self.early = None;
                // MIDI would take over a second for it. So the notes end, and the
                // instrument takes it in at full speed while nothing is heard.
                silence(m, self.shared.base_channel.load(Relaxed));
                self.out.advance(m, ms(30));
                self.out.mute(true);
                receive(m, &mut self.out, &sysex);
                self.out.mute(false);
                self.known = None;
                self.publish();
                self.shared.view().sysex = Some(sysex);
            }
            Control::Export(path) => {
                // On a copy and beside the audio; this takes a few seconds of
                // the instrument's time.
                let (copy, shared) = (m.clone(), Arc::clone(&self.shared));
                thread::spawn(move || {
                    shared.say(match copy.export() {
                        Some(sysex) => match fs::write(&path, sysex) {
                            Ok(()) => format!("Saved {}", path.display()),
                            Err(e) => format!("Cannot write the file: {e}"),
                        },
                        None => "The instrument sent no dump".into(),
                    });
                });
            }
            // Edits still waiting belong to what is saved.
            Control::SaveTo(to, name) => self.save = Some((to, name)),
            Control::ExportBank(bank, path) => {
                let base = self.shared.base_channel.load(Relaxed);
                let (copy, shared) = (m.clone(), Arc::clone(&self.shared));
                shared.say("Writing the bank...");
                thread::spawn(move || {
                    shared.say(match export_bank(&copy, base, bank) {
                        Some(sysex) => match fs::write(&path, sysex) {
                            Ok(()) => format!("Saved {}", path.display()),
                            Err(e) => format!("Cannot write the file: {e}"),
                        },
                        None => "The instrument sent no dump".into(),
                    });
                });
            }
            Control::ExportRom(path) => {
                let (flash, rom) = m.memory();
                let (flash, rom) = (flash.to_vec(), rom.to_vec());
                let shared = Arc::clone(&self.shared);
                shared.say("Writing the wave ROM...");
                thread::spawn(move || {
                    let zip = rom_set::export(&flash, &rom);
                    let written = zip.and_then(|zip| {
                        fs::write(&path, zip).map_err(|e| format!("Cannot write the file: {e}"))
                    });
                    shared.say(match written {
                        Ok(()) => format!("Saved {}", path.display()),
                        Err(e) => e,
                    });
                });
            }
            Control::Panic => {
                while self.out.midi.pop().is_ok() {}
                silence(m, self.shared.base_channel.load(Relaxed));
            }
        }
    }

    /// Updates what the editor and the project see.
    fn publish(&mut self) {
        let Some(m) = &mut self.machine else { return };
        self.due = self.out.clock + ms(20) as u64;
        let chosen = std::mem::take(&mut self.out.chosen);
        if chosen || self.known.is_some_and(|k| k != m.preset()) {
            // Somebody chose a preset, by MIDI or on the panel.
            self.shared.view().sysex = None;
            self.out.advance(m, LOADED);
            self.known = None;
        }
        if m.board.flash_dirty {
            m.board.flash_dirty = false;
            self.names_stale = true;
            if let Err(e) = self.shared.store.save_user_area(&m.board.flash[..]) {
                self.shared.say(e);
            }
        }
        let patch = Patch::read(m);
        let base = patch.settings[BASE_CHANNEL].clamp(1, 16) - 1;
        self.shared.base_channel.store(base as u8, Relaxed);
        self.shared.voices.store(m.voices() as u8, Relaxed);
        let mut view = self.shared.view();
        if self.known.is_none() {
            view.reference = patch.clone();
            self.known = Some(m.preset());
        }
        view.patch = patch;
        let waiting = view.pending.clone();
        waiting.into_iter().for_each(|(t, v)| view.patch.set(t, v));
        view.panel = Some(PanelView {
            digits: m.panel.digits,
            punctuation: m.panel.punctuation,
            leds: m.panel.leds,
        });
        if std::mem::take(&mut self.names_stale) {
            view.names = m.preset_names();
        }
    }
}

/// Sustain off, all sound off, all notes off, on every channel in use.
fn silence(m: &mut Machine, base: u8) {
    for channel in (0..4).map(|n| (base + n) & 15) {
        for cc in [64, 120, 123] {
            m.midi(&[0xB0 | channel, cc, 0]);
        }
    }
}

fn load(m: &mut Machine, out: &mut Output, preset: usize) {
    let base = out.shared.base_channel.load(Relaxed);
    m.midi(&[0xC0 | base, (preset % params::PRESETS) as u8]);
    out.advance(m, LOADED);
}

/// Waits until the instrument can take another effect.
fn settle(m: &mut Machine, out: &mut Output) {
    for _ in 0..ms(1500) / CHUNK {
        if m.takes_effects() {
            break;
        }
        out.advance(m, CHUNK);
    }
}

fn receive(m: &mut Machine, out: &mut Output, sysex: &[u8]) {
    settle(m, out);
    // The instrument only takes what is addressed to its own SysEx ID.
    let id = SETTINGS.iter().find(|s| s.name == "SysEx ID");
    let id = id.map_or(0, |s| m.setting(s) as u8 & 0x7F);
    let mut sysex = sysex.to_vec();
    if let Some(to) = sysex.get_mut(4) {
        *to = id;
    }
    m.midi(&sysex);
    // 14.2 samples a byte on the wire.
    out.advance(m, sysex.len() * 15 + ms(300));
}

/// Dumps of all presets in a bank, made on copies of the instrument.
fn export_bank(m: &Machine, base: u8, bank: u8) -> Option<Vec<u8>> {
    let first = bank * OWN_PRESETS as u8;
    let half = |from: u8| {
        let mut m = m.clone();
        let mut sysex = vec![];
        for n in from..from + OWN_PRESETS as u8 / 2 {
            m.midi(&[0xC0 | base, n]);
            m.skip(ms(400));
            for _ in 0..30 {
                if m.takes_effects() {
                    break;
                }
                m.skip(ms(50));
            }
            sysex.extend(m.export()?);
        }
        Some(sysex)
    };
    // Two at a time: quicker, and the sound keeps the other cores.
    thread::scope(|s| {
        let rest = s.spawn(|| half(first + OWN_PRESETS as u8 / 2));
        let mut all = half(first)?;
        all.extend(rest.join().ok()??);
        Some(all)
    })
}

/// Makes one edit the way the instrument allows and waits until it is in.
fn apply(m: &mut Machine, out: &mut Output, t: Target, value: i16) {
    let edit = ms(EDIT_MS);
    for _ in 0..3 {
        match t {
            Target::Setting(i) => {
                let setting = &SETTINGS[usize::from(i)];
                m.set(setting, value, &mut |m, n| out.advance(m, n));
                return;
            }
            Target::Enable(s) => {
                m.edit_preset(preset::enable(s), value);
                out.advance(m, edit);
                if (m.preset_field(preset::enable(s)) != 0) == (value != 0) {
                    return;
                }
            }
            Target::Wave { sound, osc } => {
                let (s, o) = (usize::from(sound), usize::from(osc));
                m.aim_wave(s, o);
                out.advance(m, 2 * edit);
                m.turn_wave(value as usize);
                out.advance(m, 2 * edit);
                if m.wave(s, o) as i16 == value {
                    return;
                }
                // A knob that does not move says nothing.
                m.turn_wave(if value > 1 { value as usize - 1 } else { 2 });
                out.advance(m, edit);
            }
            Target::Osc { sound, osc, id } => {
                let (s, o) = (usize::from(sound), usize::from(osc));
                m.edit(s, o, id, value);
                out.advance(m, edit);
                if params::all().any(|p| p.id == id && m.value(s, o, p) == value) {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_analyzer_ring_returns_the_latest_frames_in_order() {
        let ring = AnalyzerRing::new();
        for i in 0..AnalyzerRing::LEN + 10 {
            ring.push([i as f32, -(i as f32)]);
        }
        let mut out = [[0.0; 2]; 4];
        ring.latest(&mut out);
        let last = (AnalyzerRing::LEN + 9) as f32;
        assert_eq!(out[3], [last, -last]);
        assert_eq!(out[0][0], last - 3.0);
    }
}
