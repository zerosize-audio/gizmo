//! Drives the worker the way a host and the editor do. Tests that need the
//! operating system are skipped without it (`SYNTH_FW_PATH`).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use gizmo_core::machine::Machine;
use gizmo_core::os_image;
use gizmo_core::settings::{EFFECT, FX_MIX, SETTINGS, TEMPO, VARIATION};
use gizmo_plugin::banks::{SaveTo, parse};
use gizmo_plugin::engine::{Control, Engine, MidiEvent, Shared, Status};
use gizmo_plugin::files::{Settings, Store};
use gizmo_plugin::patch::{Patch, Rng, Scope, Target};

/// The file with the operating system, if it is there.
fn os() -> Option<PathBuf> {
    let private = concat!(env!("CARGO_MANIFEST_DIR"), "/../../private-os/os/fizmo.img");
    let os = std::env::var_os("SYNTH_FW_PATH").map_or(private.into(), PathBuf::from);
    if !os.exists() {
        eprintln!("skipped: no firmware at {}", os.display());
        return None;
    }
    Some(os)
}

struct Rig {
    shared: Arc<Shared>,
    engine: Engine,
    folder: PathBuf,
}

impl Rig {
    fn new(name: &str) -> Option<Self> {
        let os = os()?;
        let folder = std::env::temp_dir().join(format!("gizmo-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let store = Store::at(folder.clone());
        store.import_os(&os).unwrap();
        let shared = Shared::new(store);
        let engine = Engine::start(&shared, Settings::default());
        let mut rig = Self {
            shared,
            engine,
            folder,
        };
        rig.until("running", |s| s.status() == Status::Running);
        rig.play(0.1);
        Some(rig)
    }

    /// Takes audio like a host that runs as fast as it can.
    fn play(&mut self, seconds: f32) -> Vec<[f32; 2]> {
        let n = (seconds * 44_100.0) as usize;
        self.shared.offline.store(true, Relaxed);
        let audio = (0..n).map(|_| self.engine.pull()).collect();
        self.shared.offline.store(false, Relaxed);
        audio
    }

    fn until(&mut self, what: &str, done: impl Fn(&Shared) -> bool) {
        let start = Instant::now();
        while !done(&self.shared) {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "never {what}: {:?}, preset {}, {} waiting",
                self.shared.status(),
                self.patch().preset,
                self.shared.waiting(),
            );
            if self.shared.status() == Status::Running {
                self.play(0.01);
            } else {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    fn settle(&mut self) {
        self.until("settled", |s| s.waiting() == 0);
        // The last edit is out of the queue before it is in the instrument.
        self.play(0.6);
    }

    fn patch(&self) -> Patch {
        self.shared.view().patch.clone()
    }

    fn reference(&self) -> Patch {
        self.shared.view().reference.clone()
    }

    fn note(&mut self, status: u8, after: u64) {
        let at = self.shared.consumed.load(Relaxed) + u64::from(self.shared.lead.load(Relaxed));
        let data = [status, 60, 100];
        self.engine
            .midi
            .push(MidiEvent {
                at: at + after,
                data,
                len: 3,
            })
            .unwrap();
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn peak(audio: &[[f32; 2]]) -> f32 {
    audio.iter().flatten().fold(0.0, |p, x| p.max(x.abs()))
}

#[test]
fn starts_without_an_operating_system() {
    let folder = std::env::temp_dir().join(format!("gizmo-none-{}", std::process::id()));
    let shared = Shared::new(Store::at(folder));
    let mut engine = Engine::start(&shared, Settings::default());
    let start = Instant::now();
    while shared.status() != Status::NoOs {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(engine.pull(), [0.0; 2]);
    assert_eq!(shared.underruns.load(Relaxed), 0);
}

#[test]
fn notes_start_where_they_are_due_and_stop_on_panic() {
    let Some(mut rig) = Rig::new("notes") else {
        return;
    };
    let onset = |rig: &mut Rig, after: u64| {
        rig.shared.send(Control::Panic);
        rig.play(3.0);
        rig.note(0x90, after);
        let audio = rig.play(0.5);
        assert!(peak(&audio) > 0.002, "silent");
        audio.iter().position(|x| x[0].abs() > 0.001).unwrap() as i64
    };
    let first = onset(&mut rig, 0);
    let later = onset(&mut rig, 4000);
    // The firmware scans for notes in steps of about 5 ms.
    assert!((later - first - 4000).abs() < 400, "{first} and {later}");
    rig.shared.send(Control::Panic);
    rig.play(3.0);
    assert!(peak(&rig.play(0.2)) < 1e-3);
}

#[test]
fn edits_reach_the_instrument_and_a_project_brings_them_back() {
    let Some(mut rig) = Rig::new("edits") else {
        return;
    };
    rig.shared.send(Control::Preset(9));
    rig.play(0.5);
    let osc = |sound, osc, id| Target::Osc { sound, osc, id };
    let edits = [
        (Target::Setting(FX_MIX as u8), 77),
        (Target::Setting(TEMPO as u8), 131),
        (Target::Enable(2), 1),
        (Target::Wave { sound: 1, osc: 0 }, 21),
        (osc(0, 0, 32), 45),
        (osc(3, 1, 32), 99),
    ];
    for (t, v) in edits {
        rig.shared.edit(t, v);
        assert_eq!(rig.patch().get(t), v, "shown at once");
    }
    rig.settle();
    for (t, v) in edits {
        assert_eq!(rig.patch().get(t), v, "{t:?}");
    }
    assert_ne!(rig.reference(), rig.patch());
    let project = rig.shared.project();

    rig.shared.send(Control::Preset(20));
    rig.play(0.5);
    assert_eq!(rig.patch().preset, 20);
    assert_eq!(rig.reference(), rig.patch());

    rig.shared.restore(project.clone());
    assert_eq!(rig.shared.project(), project, "not lost while waiting");
    rig.play(0.5);
    rig.until("restored", |s| s.view().patch.preset == 9);
    rig.play(0.5);
    assert_eq!(rig.patch(), project.patch.unwrap());

    // Undo after another effect: the preset's own effect settings return.
    let before = rig.patch();
    assert_eq!(before.settings[VARIATION], 0);
    rig.shared.send(Control::Preset(4));
    rig.play(0.5);
    let own = rig.patch();
    assert_eq!(own.settings[VARIATION], -1);
    rig.shared.edit(Target::Setting(EFFECT as u8), 28);
    rig.settle();
    assert_eq!(rig.patch().settings[EFFECT], 28);
    rig.shared.apply(&own);
    rig.play(0.5);
    assert_eq!(rig.patch(), own);
}

#[test]
fn a_random_patch_is_taken_in_completely() {
    let Some(mut rig) = Rig::new("random") else {
        return;
    };
    let wanted = rig.patch().randomized(Scope::All, 0.5, &mut Rng(3));
    let start = Instant::now();
    rig.shared.apply(&wanted);
    rig.settle();
    eprintln!("{} ms", start.elapsed().as_millis());
    let missing: Vec<_> = wanted
        .changes_from(&rig.patch())
        .into_iter()
        .filter(|&(t, v)| rig.patch().get(t) != v)
        .map(|(t, v)| format!("{t:?} {v}, is {}", rig.patch().get(t)))
        .collect();
    assert!(missing.is_empty(), "{missing:#?}");
}

#[test]
fn the_initial_patch_can_be_played() {
    let Some(mut rig) = Rig::new("init") else {
        return;
    };
    let init = rig.patch().init();
    rig.shared.apply(&init);
    rig.settle();
    let missing: Vec<_> = init
        .changes_from(&rig.patch())
        .into_iter()
        .filter(|&(t, v)| rig.patch().get(t) != v)
        .map(|(t, v)| match t {
            Target::Setting(i) => format!("{} {v}", SETTINGS[usize::from(i)].name),
            t => format!("{t:?} {v}, is {}", rig.patch().get(t)),
        })
        .collect();
    assert!(missing.is_empty(), "{missing:#?}");
    rig.note(0x90, 0);
    let audio = rig.play(1.0);
    assert!(peak(&audio) > 0.01, "peak {}", peak(&audio));
    // Middle C: count rising zero crossings of the loudest partial's period.
    let tail: Vec<f32> = audio[22_050..].iter().map(|x| x[0]).collect();
    let score = |lag: usize| tail.windows(lag + 1).map(|w| w[0] * w[lag]).sum::<f32>();
    let best = (100..250)
        .max_by(|&a, &b| score(a).total_cmp(&score(b)))
        .unwrap();
    let pitch = 44_100.0 / best as f32;
    assert!((pitch / 261.6 - 1.0).abs() < 0.02, "{pitch} Hz");
}

#[test]
fn presets_travel_as_sysex_files_and_save_survives_a_restart() {
    let Some(mut rig) = Rig::new("files") else {
        return;
    };
    let cutoff = Target::Osc {
        sound: 0,
        osc: 0,
        id: 32,
    };
    rig.shared.edit(cutoff, 23);
    rig.settle();
    let edited = rig.patch();
    let file = rig.folder.join("out.syx");
    rig.shared.send(Control::Export(file.clone()));
    rig.until("exported", |s| s.view().message.is_some());
    assert!(file.exists(), "{:?}", rig.shared.view().message);

    rig.shared.send(Control::Preset(30));
    rig.play(0.5);
    let dump = Arc::new(std::fs::read(file).unwrap());
    rig.shared.send(Control::Load(Arc::clone(&dump)));
    rig.play(1.0);
    rig.until("imported", |s| s.view().patch.name == edited.name);
    assert_eq!(rig.patch().get(cutoff), 23);
    assert_eq!(rig.shared.project().sysex.as_ref(), Some(&*dump));
    assert_eq!(rig.reference(), rig.patch());

    // Save on the panel, into preset 31.
    for down in [true, false, true, false] {
        rig.shared.send(Control::Button(0x0B, down));
        rig.play(0.1);
    }
    rig.play(1.0);
    assert_eq!(rig.shared.view().names[30], edited.name);
    rig.shared.send(Control::Boot(Settings::default()));
    std::thread::sleep(Duration::from_millis(50));
    rig.until("running again", |s| s.status() == Status::Running);
    assert_eq!(rig.shared.view().names[30], edited.name);
}

/// A preset of the instrument chosen after one from a bank is what a project keeps, also
/// when the host chooses the one whose place the dump had taken.
#[test]
fn choosing_a_preset_ends_a_loaded_dump() {
    let Some(mut rig) = Rig::new("choose") else {
        return;
    };
    let file = rig.folder.join("out.syx");
    rig.shared.send(Control::Preset(5));
    rig.play(1.0);
    rig.shared.send(Control::Export(file.clone()));
    rig.until("exported", |s| s.view().message.is_some());
    let name = rig.patch().name;
    let mut dump = std::fs::read(file).unwrap();
    // Dumps of an instrument with another SysEx ID are taken too.
    dump[4] = 9;
    let dump = Arc::new(dump);
    for by_host in [false, true] {
        rig.shared.send(Control::Preset(30));
        rig.play(1.0);
        let own = rig.patch().name;
        assert_ne!(own, name);
        rig.shared.send(Control::Load(Arc::clone(&dump)));
        rig.until("loaded", |s| s.view().sysex.is_some());
        rig.play(0.5);
        assert_eq!(rig.patch().name, name);
        if by_host {
            rig.note(0xC0, 0);
        } else {
            rig.shared.send(Control::Preset(30));
        }
        rig.until("chosen", |s| s.view().sysex.is_none());
        rig.play(0.5);
        assert_eq!(rig.patch().name == own, !by_host);
    }
}

/// The instrument itself takes the renamed dump, edits and all.
#[test]
fn a_preset_is_saved_to_a_bank_with_its_edits() {
    let Some(mut rig) = Rig::new("save-bank") else {
        return;
    };
    let cutoff = Target::Osc {
        sound: 0,
        osc: 0,
        id: 32,
    };
    let saved = |s: &Shared| s.view().sysex.is_some() && s.view().saved.is_some();
    rig.shared.send(Control::Preset(5));
    rig.play(1.0);
    let old = rig.patch();
    let value = if old.get(cutoff) == 23 { 24 } else { 23 };
    // Saved at once after an edit, which has to be in it.
    rig.shared.edit(cutoff, value);
    let to = SaveTo::NewBank;
    rig.shared.send(Control::SaveTo(to, "Mine, bright".into()));
    rig.until("saved", saved);
    rig.play(0.5);
    assert_eq!(rig.patch().name.trim(), "Mine, bright");
    assert_eq!(rig.patch().get(cutoff), value);
    assert_eq!(rig.reference(), rig.patch());
    let bank = rig.shared.store.library().banks.pop().unwrap();
    assert_eq!(
        (&bank.name[..], &bank.dumps[0].name[..]),
        ("MY BANK", "Mine, bright")
    );
    let dump = Arc::clone(&bank.dumps[0].bytes);
    assert_eq!(rig.shared.project().sysex.as_ref(), Some(&*dump));

    // Another preset, then the saved one: only the name and the edit differ from the old.
    rig.shared.send(Control::Preset(30));
    rig.until("chosen", |s| s.view().sysex.is_none());
    rig.play(1.0);
    rig.shared.send(Control::Load(Arc::clone(&dump)));
    rig.until("loaded", |s| s.view().sysex.is_some());
    rig.play(0.5);
    assert_eq!(rig.patch().name.trim(), "Mine, bright");
    let changed: Vec<_> = rig.patch().changes_from(&old).into_iter().collect();
    assert_eq!(changed, [(cutoff, value)]);

    // Replaced, there is still one.
    rig.shared.view().saved = None;
    let over = SaveTo::Over(bank.id, 0, dump);
    rig.shared.send(Control::SaveTo(over, "Second".into()));
    rig.until("saved again", |s| s.view().saved.is_some());
    let bank = rig.shared.store.library().banks.pop().unwrap();
    let names: Vec<_> = bank.dumps.iter().map(|d| &d.name[..]).collect();
    assert_eq!(names, ["Second"]);
}

#[test]
fn a_bank_of_the_instrument_is_written_as_one_file() {
    let Some(mut rig) = Rig::new("bank") else {
        return;
    };
    let file = rig.folder.join("bank.syx");
    rig.shared.send(Control::ExportBank(1, file.clone()));
    let start = Instant::now();
    while !file.exists() {
        assert!(start.elapsed() < Duration::from_secs(60));
        rig.play(0.01);
    }
    std::thread::sleep(Duration::from_millis(50));
    println!("bank written in {:?}", start.elapsed());
    let names: Vec<_> = parse(&std::fs::read(file).unwrap())
        .into_iter()
        .map(|d| d.name)
        .collect();
    let own: Vec<_> = rig.shared.view().names[32..]
        .iter()
        .map(|n| n.trim().to_owned())
        .collect();
    assert_eq!(names, own);
}

/// MIDI Dump with "bAn1" or "bAn2" chosen, against the dump of each preset by itself.
#[test]
fn a_bank_sent_by_the_instrument_gives_the_presets_it_sends_one_by_one() {
    const SAVE: u8 = 0x0B;
    const DUMP: u8 = 0x0C;
    const VALUE: usize = 14;
    let Some(os) = os() else { return };
    let os = os_image::load(&std::fs::read(os).unwrap()).unwrap();
    let mut m = Machine::new(os, vec![0; 1 << 21].into());
    assert!(m.boot());
    let press = |m: &mut Machine, button, wait| {
        m.button(button, true);
        m.skip(4410);
        m.button(button, false);
        m.skip(wait);
    };
    for (bank, knob, places) in [(0u8, 1000, [0u8, 5]), (1, 1023, [2, 31])] {
        let mut one_by_one = vec![];
        for n in places {
            m.midi(&[0xC0, 32 * bank + n]);
            m.skip(2 * 44_100);
            press(&mut m, SAVE, 8820);
            press(&mut m, SAVE, 2 * 44_100);
            one_by_one.extend(parse(&m.export().unwrap()));
        }
        m.midi_out();
        press(&mut m, DUMP, 4410);
        m.knob(VALUE, 900);
        m.skip(4410);
        m.knob(VALUE, knob);
        m.skip(4410);
        assert_eq!(m.panel.text(), format!("bAn{}", bank + 1));
        press(&mut m, DUMP, 0);
        // 102 kB at 3125 bytes a second.
        let mut sent = vec![];
        for _ in 0..80 {
            m.skip(22_050);
            sent.extend(m.midi_out());
        }
        assert_eq!(parse(&sent), one_by_one);
        assert_eq!(one_by_one.len(), 2);
        m.skip(3 * 44_100);
    }
}

#[test]
fn edits_go_through_while_the_host_is_idle() {
    let Some(rig) = Rig::new("idle") else { return };
    let cutoff = Target::Osc {
        sound: 0,
        osc: 0,
        id: 32,
    };
    std::thread::sleep(Duration::from_millis(300));
    rig.shared.edit(cutoff, 11);
    std::thread::sleep(Duration::from_millis(1000));
    assert_eq!(rig.shared.waiting(), 0);
    assert_eq!(rig.patch().get(cutoff), 11);
}

/// The firmware keeps the old effect when presets change faster than it can
/// load one; stepping through presets has to end with the right one.
#[test]
fn stepping_through_presets_ends_with_the_right_effect() {
    let Some(mut rig) = Rig::new("stepping") else {
        return;
    };
    let mut width = |presets: &[usize]| {
        for &p in presets {
            rig.shared.send(Control::Preset(p));
            rig.play(0.15);
        }
        rig.play(3.0);
        rig.note(0x90, 0);
        let audio = rig.play(4.0);
        rig.shared.send(Control::Panic);
        rig.play(3.0);
        let energy = |sign: f32| {
            audio
                .iter()
                .map(|[l, r]| (l + sign * r).powi(2))
                .sum::<f32>()
        };
        10.0 * (energy(-1.0) / energy(1.0)).log10()
    };
    // The large plate reverb of preset 34 makes it wide.
    let alone = width(&[33]);
    let stepped = width(&[59, 56, 33]);
    assert!(
        (stepped - alone).abs() < 2.5,
        "side to mid {stepped} dB against {alone} dB"
    );
}
