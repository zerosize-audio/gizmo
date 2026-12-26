//! Uses the editor with a mouse and keyboard, without a window. Tests that
//! need the operating system are skipped without it (`SYNTH_FW_PATH`).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use gizmo_plugin::banks::{Id, parse};
use gizmo_plugin::editor::{Headless, Page};
use gizmo_plugin::engine::{Control, Engine, Shared, Status};
use gizmo_plugin::files::{RomKind, Settings, Store};
use gizmo_plugin::params::GizmoParams;
use gizmo_plugin::patch::{Patch, Target};
use nih_plug_egui::egui::{Event, Key, Modifiers, PointerButton, Pos2, pos2};

/// Cutoff of filter 1 of the first oscillator, and where the page has it.
const CUTOFF: Target = Target::Osc {
    sound: 0,
    osc: 0,
    id: 32,
};
const CUTOFF_AT: Pos2 = pos2(50.0 + 146.0 * 1.5, 225.0 + 62.0);

struct Rig {
    shared: Arc<Shared>,
    engine: Engine,
    ui: Headless,
    folder: PathBuf,
}

impl Rig {
    fn new(name: &str, with_os: bool) -> Option<Self> {
        let folder = std::env::temp_dir().join(format!("gizmo-ui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let store = Store::at(folder.clone());
        if with_os {
            let private = concat!(env!("CARGO_MANIFEST_DIR"), "/../../private-os/os/fizmo.img");
            let os = std::env::var_os("SYNTH_FW_PATH").map_or(private.into(), PathBuf::from);
            if !os.exists() {
                eprintln!("skipped: no firmware at {}", os.display());
                return None;
            }
            store.import_os(&os).unwrap();
        }
        let shared = Shared::new(store);
        let engine = Engine::start(&shared, Settings::default());
        let params = Arc::new(GizmoParams::new(Arc::clone(&shared)));
        let ui = Headless::new(params, Arc::clone(&shared));
        let mut rig = Self {
            shared,
            engine,
            ui,
            folder,
        };
        let end = if with_os {
            Status::Running
        } else {
            Status::NoOs
        };
        rig.until("started", |r| r.shared.status() == end);
        rig.play(0.1);
        rig.events(vec![]);
        Some(rig)
    }

    fn play(&mut self, seconds: f32) {
        self.shared.offline.store(true, Relaxed);
        for _ in 0..(seconds * 44_100.0) as usize {
            self.engine.pull();
        }
        self.shared.offline.store(false, Relaxed);
    }

    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < Duration::from_secs(20), "never {what}");
            if self.shared.status() == Status::Running {
                self.play(0.02);
            } else {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    fn patch(&self) -> Patch {
        self.shared.view().patch.clone()
    }

    fn events(&mut self, events: Vec<Event>) {
        let _ = self.ui.frame(1.0, events);
    }

    fn click(&mut self, at: Pos2, modifiers: Modifiers) {
        self.events(vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            self.events(vec![Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers,
            }]);
        }
    }

    fn type_in(&mut self, text: &str) {
        self.events(vec![]);
        self.events(vec![Event::Text(text.into())]);
        let key = |pressed| Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        self.events(vec![key(true)]);
        self.events(vec![key(false)]);
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn every_page_opens_without_an_operating_system() {
    let mut rig = Rig::new("empty", false).unwrap();
    for page in Page::ALL {
        rig.ui.show(page);
        rig.events(vec![]);
        rig.events(vec![]);
        assert_eq!(rig.ui.page(), page);
    }
}

#[test]
fn a_typed_value_reaches_the_firmware_and_alt_click_takes_it_back() {
    let Some(mut rig) = Rig::new("typed", true) else {
        return;
    };
    rig.ui.show(Page::Filter);
    rig.events(vec![]);
    let loaded = rig.patch().get(CUTOFF);
    let wanted = if loaded == 93 { 94 } else { 93 };
    rig.click(CUTOFF_AT, Modifiers::NONE);
    rig.click(CUTOFF_AT, Modifiers::NONE);
    rig.type_in(&wanted.to_string());
    rig.until("typed", |r| r.patch().get(CUTOFF) == wanted);
    // Out of the shared copy the worker re-reads from the instrument's memory.
    rig.until("settled", |r| r.shared.waiting() == 0);
    rig.play(0.6);
    assert_eq!(rig.patch().get(CUTOFF), wanted);

    rig.events(vec![]);
    rig.events(vec![Event::PointerGone]);
    for _ in 0..30 {
        rig.events(vec![]);
    }
    rig.click(CUTOFF_AT, Modifiers::ALT);
    rig.until("reset", |r| r.patch().get(CUTOFF) == loaded);
}

#[test]
fn a_dragged_knob_and_the_preset_list_reach_the_firmware() {
    let Some(mut rig) = Rig::new("drag", true) else {
        return;
    };
    rig.ui.show(Page::Filter);
    rig.events(vec![]);
    let loaded = rig.patch().get(CUTOFF);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let up = if loaded > 60 { 1.0 } else { -1.0 };
    rig.events(vec![Event::PointerMoved(CUTOFF_AT)]);
    rig.events(vec![button(CUTOFF_AT, true)]);
    let mut at = CUTOFF_AT;
    for _ in 0..10 {
        at.y += 4.0 * up;
        rig.events(vec![Event::PointerMoved(at)]);
    }
    rig.events(vec![button(at, false)]);
    rig.until("dragged", |r| r.patch().get(CUTOFF) != loaded);

    // Preset 18 is second in the second column.
    rig.ui.show(Page::Presets);
    rig.events(vec![]);
    rig.click(pos2(450.0, 220.0), Modifiers::NONE);
    rig.until("preset", |r| r.patch().preset == 17);
}

#[test]
fn an_exported_rom_is_loaded_again() {
    let Some(mut rig) = Rig::new("rom-zip", true) else {
        return;
    };
    let zip = rig.folder.join("rom.zip");
    rig.ui.show(Page::Rom);
    rig.shared.send(Control::ExportRom(zip.clone()));
    let message = |r: &Rig| r.shared.view().message.clone().unwrap_or_default();
    rig.until("saved", |r| message(r).starts_with("Saved"));
    let refused = rig.shared.store.os_path();
    rig.shared.import_rom(refused);
    rig.until("refused", |r| message(r).starts_with("Not a readable zip"));
    rig.shared.import_rom(zip);
    rig.until("read", |r| r.shared.view().zip.is_some());
    rig.events(vec![]);
    let label = "OWN ZIP · 0 CHANGED";
    rig.until("started", |r| r.shared.view().rom == label);
    let settings = rig.shared.store.settings();
    assert_eq!(settings.rom, RomKind::Zip);
    let store = &rig.shared.store;
    let rom = |s: &Settings| store.images(s).unwrap().unwrap().rom;
    assert!(rom(&settings) == rom(&Settings::default()));
}

#[test]
fn setup_leaves_every_kind_of_rom_alone() {
    let mut rig = Rig::new("setup-rom", false).unwrap();
    for rom in RomKind::ALL {
        let settings = Settings {
            rom,
            ..Settings::default()
        };
        rig.shared.store.save_settings(&settings).unwrap();
        let params = Arc::new(GizmoParams::new(Arc::clone(&rig.shared)));
        rig.ui = Headless::new(params, Arc::clone(&rig.shared));
        rig.ui.show(Page::Setup);
        rig.events(vec![]);
        rig.events(vec![]);
        assert_eq!(rig.shared.store.settings().rom, rom);
    }
}

#[test]
fn the_converter_is_off_until_it_is_switched_on_in_setup() {
    let mut rig = Rig::new("setup-dac", false).unwrap();
    rig.ui.show(Page::Setup);
    rig.events(vec![]);
    let state = |r: &Rig| (r.shared.store.settings().dac, r.shared.dac.load(Relaxed));
    assert_eq!(state(&rig), (false, false));
    for on in [true, false, true] {
        rig.click(pos2(300.0, 456.0), Modifiers::NONE);
        rig.events(vec![]);
        assert_eq!(state(&rig), (on, on));
    }
    // The next instance starts with it.
    let next = Shared::new(rig.shared.store.clone());
    let engine = Engine::start(&next, next.store.settings());
    assert!(next.dac.load(Relaxed));
    drop(engine);
}

#[test]
fn random_can_be_undone() {
    let Some(mut rig) = Rig::new("undo", true) else {
        return;
    };
    let before = rig.patch();
    let changed = |r: &Rig| r.patch().changes_from(&before).len();
    rig.click(pos2(981.0, 222.0), Modifiers::NONE);
    rig.until("random", |r| changed(r) > 5);
    rig.until("settled", |r| r.shared.waiting() == 0);
    rig.play(0.6);
    rig.events(vec![]);
    rig.click(pos2(1118.0, 222.0), Modifiers::NONE);
    rig.until("undone", |r| changed(r) == 0);
}

const HERE: Modifiers = Modifiers::NONE;
const MANAGE: Pos2 = pos2(574.0, 112.0);
/// The buttons for a bank, left and right in two rows.
const RENAME: Pos2 = pos2(1146.0, 235.0);
const REMOVE: Pos2 = pos2(1146.0, 290.0);
/// The arrow of the third bank.
const MOVE_UP: Pos2 = pos2(772.0, 296.0);
/// Where a removal is confirmed.
const CONFIRM: Pos2 = pos2(970.0, 316.0);

impl Rig {
    /// Clicks after a while, not to make a double-click of two.
    fn click_alone(&mut self, at: Pos2) {
        for _ in 0..15 {
            self.events(vec![]);
        }
        self.click(at, HERE);
        self.events(vec![]);
    }

    fn banks(&self) -> Vec<String> {
        let banks = self.shared.store.library().banks;
        banks.into_iter().map(|b| b.name).collect()
    }

    /// Adds a bank with presets 6 and 31 of the instrument.
    fn add_bank(&mut self) -> [String; 2] {
        let mut set = vec![];
        for n in [5, 30] {
            let file = self.folder.join(format!("{n}.syx"));
            self.shared.send(Control::Preset(n));
            self.play(1.0);
            self.shared.view().message = None;
            self.shared.send(Control::Export(file.clone()));
            self.until("exported", |r| r.shared.view().message.is_some());
            set.extend(std::fs::read(file).unwrap());
        }
        let file = self.folder.join("Set.syx");
        std::fs::write(&file, &set).unwrap();
        assert_eq!(
            self.shared.store.import_banks(&[file]).summary(),
            "ADDED Set"
        );
        let names: Vec<_> = parse(&set).into_iter().map(|d| d.name).collect();
        names.try_into().unwrap()
    }
}

/// Row `i` of the list of banks.
fn bank_row(i: usize) -> Pos2 {
    pos2(150.0, 200.0 + 48.0 * i as f32)
}

#[test]
fn an_imported_bank_is_opened_and_played() {
    let Some(mut rig) = Rig::new("play-bank", true) else {
        return;
    };
    let names = rig.add_bank();
    rig.ui.show(Page::Presets);
    rig.click_alone(MANAGE);
    // A double-click opens the bank.
    rig.click_alone(bank_row(2));
    rig.click(bank_row(2), HERE);
    rig.click_alone(pos2(150.0, 196.0));
    rig.until("loaded", |r| r.shared.view().sysex.is_some());
    rig.play(0.5);
    assert_eq!(rig.patch().name.trim(), names[0]);
    // The arrow on HOME goes to the bank's next preset, then to the first of all.
    rig.ui.show(Page::Home);
    let next = pos2(336.0, 176.0);
    rig.click_alone(next);
    rig.until("the next one", |r| r.patch().name.trim() == names[1]);
    rig.events(vec![]);
    rig.click_alone(next);
    rig.until("around", |r| r.shared.view().sysex.is_none());
    rig.play(0.5);
    assert_eq!(rig.patch().preset, 0);
}

#[test]
fn the_sound_is_saved_to_a_bank_from_the_form() {
    let Some(mut rig) = Rig::new("save-form", true) else {
        return;
    };
    let save = pos2(1055.0, 464.0);
    let confirm = pos2(960.0, 530.0);
    let cancel = pos2(1146.0, 530.0);
    let replace = pos2(1055.0, 585.0);
    rig.ui.show(Page::Presets);
    rig.click_alone(save);
    rig.click_alone(cancel);
    rig.play(0.3);
    assert_eq!(rig.banks().len(), 2);

    // Without an imported bank it makes one. The name is typed after the old one.
    let name = rig.patch().name.trim().to_owned();
    rig.click_alone(save);
    rig.type_in(" 2");
    rig.click_alone(confirm);
    rig.until("saved", |r| r.shared.view().sysex.is_some());
    rig.play(0.5);
    let dumps = |r: &Rig| -> Vec<String> {
        let bank = r.shared.store.library().banks.pop().unwrap();
        bank.dumps.into_iter().map(|d| d.name).collect()
    };
    assert_eq!(dumps(&rig), [format!("{name} 2")]);
    assert_eq!(rig.banks(), ["FIZMO 1", "FIZMO 2", "MY BANK"]);

    // The preset is one of that bank now, so it can be replaced or added to.
    for (button, count) in [(replace, 1), (confirm, 2)] {
        rig.shared.view().message = None;
        rig.click_alone(save);
        rig.click_alone(button);
        rig.until("saved again", |r| r.shared.view().message.is_some());
        rig.play(0.5);
        assert_eq!(dumps(&rig).len(), count);
    }
}

#[test]
fn banks_are_renamed_moved_removed_and_restored() {
    let Some(mut rig) = Rig::new("manage", true) else {
        return;
    };
    rig.add_bank();
    rig.ui.show(Page::Presets);
    rig.click_alone(MANAGE);
    rig.click_alone(bank_row(2));
    rig.click_alone(RENAME);
    rig.type_in(" of mine");
    rig.events(vec![]);
    assert_eq!(rig.banks(), ["FIZMO 1", "FIZMO 2", "Set of mine"]);

    // The arrow up stands left of the row's end.
    rig.click_alone(MOVE_UP);
    assert_eq!(rig.banks(), ["FIZMO 1", "Set of mine", "FIZMO 2"]);

    // Escape keeps the bank; the button deletes its file.
    rig.click_alone(REMOVE);
    let escape = |pressed| Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: HERE,
    };
    rig.events(vec![escape(true)]);
    rig.events(vec![escape(false)]);
    rig.click_alone(CONFIRM);
    assert_eq!(rig.banks().len(), 3);
    rig.click_alone(REMOVE);
    rig.click_alone(CONFIRM);
    assert_eq!(rig.banks(), ["FIZMO 1", "FIZMO 2"]);
    let files = std::fs::read_dir(rig.folder.join("banks")).unwrap();
    assert_eq!(files.count(), 1, "only the index is left");

    // One of the instrument's comes back.
    rig.click_alone(bank_row(0));
    rig.click_alone(REMOVE);
    rig.click_alone(CONFIRM);
    assert_eq!(rig.banks(), ["FIZMO 2"]);
    rig.click_alone(pos2(1100.0, 390.0));
    assert_eq!(rig.shared.store.library().banks[0].id, Id::Own(0));
}
