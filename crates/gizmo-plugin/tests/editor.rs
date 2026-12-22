//! Uses the editor with a mouse and keyboard, without a window. Tests that
//! need the operating system are skipped without it (`SYNTH_FW_PATH`).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use gizmo_plugin::editor::{Headless, Page};
use gizmo_plugin::engine::{Engine, Shared, Status};
use gizmo_plugin::files::{Settings, Store};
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
