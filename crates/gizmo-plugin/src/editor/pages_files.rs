//! Files: the first start, the wave ROM and the settings page.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use gizmo_core::params::WAVES;
use nih_plug_egui::egui::{self, Rect, Ui, pos2};
use zerosize_ui::{
    Button, Capsule, Field, Label, Peaks, Readout, Segment, TableRow, Type, Waveform, metrics, rule,
};

use super::{Gui, LEFT, RIGHT, area, at, shown};
use crate::banks::Id;
use crate::engine::{Control, Status};
use crate::files::RomKind;
use crate::scale;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pick {
    Os,
    Dump,
    Tables,
    Zip,
    ExportRom,
    Wave(usize),
    Import,
    Export,
    ExportBank(Id),
}

type Answer = Pin<Box<dyn Future<Output = Vec<rfd::FileHandle>> + Send>>;

/// A dialog for one file, as one for any number.
fn one(file: impl Future<Output = Option<rfd::FileHandle>> + Send + 'static) -> Answer {
    Box::pin(async { file.await.into_iter().collect() })
}

/// The open file dialog, if any.
#[derive(Clone, Default)]
pub(super) struct Dialog(Arc<Mutex<Option<(Pick, Answer)>>>);

impl Dialog {
    fn open(&self, pick: Pick, make: impl FnOnce() -> Answer + Send + 'static) {
        let slot = Arc::clone(&self.0);
        let start = move || {
            *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some((pick, make()));
        };
        // AppKit takes the key window away while the dialog opens, which must
        // not happen inside the editor's own frame. So the call waits its turn
        // on the main queue, and opens the dialog there and not when polled.
        #[cfg(target_os = "macos")]
        dispatch2::DispatchQueue::main().exec_async(start);
        #[cfg(not(target_os = "macos"))]
        start();
    }

    fn poll(&self) -> Option<(Pick, Vec<PathBuf>)> {
        let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (pick, answer) = slot.as_mut()?;
        let pick = *pick;
        match answer
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Pending => None,
            Poll::Ready(files) => {
                *slot = None;
                let paths = files.iter().map(|f| f.path().to_path_buf());
                Some((pick, paths.collect()))
            }
        }
    }

    fn is_open(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }
}

impl Gui {
    pub(super) fn ask(&self, pick: Pick) {
        let name = match pick {
            Pick::ExportBank(id) => self.bank_name(id),
            _ => self.patch.name.trim(),
        };
        // Some systems refuse these in a file name.
        let name = name.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "-") + ".syx";
        self.dialog.open(pick, move || {
            let dialog = rfd::AsyncFileDialog::new();
            match pick {
                Pick::Os => one(dialog
                    .set_title("Fizmo operating system 1.10")
                    .add_filter("OS file", &["zip", "mid", "img", "bin", "syx"])
                    .pick_file()),
                Pick::Dump => one(dialog.set_title("4 MB wave ROM dump").pick_file()),
                Pick::Tables => one(dialog
                    .set_title("Zip archive of Fizmo wavetables for Vital")
                    .add_filter("Wavetables", &["zip"])
                    .pick_file()),
                Pick::Zip => one(dialog
                    .set_title("Zip archive of an exported wave ROM")
                    .add_filter("Wave ROM", &["zip"])
                    .pick_file()),
                Pick::ExportRom => one(dialog
                    .add_filter("Wave ROM", &["zip"])
                    .set_file_name("Gizmo wave ROM.zip")
                    .save_file()),
                Pick::Wave(_) => one(dialog.add_filter("WAV", &["wav"]).pick_file()),
                Pick::Import => {
                    let dialog = dialog
                        .set_title("Fizmo presets")
                        .add_filter("SysEx", &["syx", "mid"]);
                    let files = dialog.pick_files();
                    Box::pin(async { files.await.unwrap_or_default() })
                }
                Pick::Export | Pick::ExportBank(_) => one(dialog
                    .add_filter("SysEx", &["syx"])
                    .set_file_name(name)
                    .save_file()),
            }
        });
    }

    pub(super) fn poll_dialog(&mut self, ctx: &egui::Context) {
        if let Some((pick, mut paths)) = self.dialog.poll() {
            if pick == Pick::Import {
                if !paths.is_empty() {
                    self.import_presets(&paths);
                }
            } else if let Some(path) = paths.pop() {
                self.picked(pick, path);
            }
        }
        if self.dialog.is_open() {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
    }

    fn picked(&mut self, pick: Pick, path: PathBuf) {
        let store = &self.shared.store;
        let result = match pick {
            Pick::Os => store.import_os(&path).map(|()| self.boot()),
            Pick::Dump => store.import_dump(&path).map(|()| {
                self.settings.rom = RomKind::Dump;
                self.boot();
            }),
            Pick::Tables => store.import_tables(&path).map(|()| {
                self.settings.rom = RomKind::Tables;
                self.boot();
            }),
            Pick::Wave(n) => store.import_wave(n, &path).map(|name| {
                self.settings.waves.insert(n, name);
                self.settings.rom = RomKind::Custom;
                self.save_settings();
            }),
            Pick::Zip => {
                self.shared.import_rom(path);
                Ok(())
            }
            Pick::ExportRom => {
                self.shared.send(Control::ExportRom(path));
                Ok(())
            }
            // These may be several files.
            Pick::Import => Ok(()),
            Pick::ExportBank(id) => self.export_bank(id, path),
            Pick::Export => {
                self.shared.send(Control::Export(path));
                Ok(())
            }
        };
        if let Err(e) = result {
            self.say(e);
        }
    }

    /// Starts the instrument with the ROM read from a zip.
    pub(super) fn use_zip(&mut self, changed: usize) {
        self.settings.rom = RomKind::Zip;
        self.settings.changed = changed;
        self.boot();
    }

    /// Starts the instrument again with the files chosen now.
    fn boot(&mut self) {
        self.save_settings();
        self.audition = false;
        // The edited preset comes back afterwards.
        let project = self.shared.project();
        if project.patch.is_some() {
            self.shared.restore(project);
        }
        self.shared.send(Control::Boot(self.settings.clone()));
    }

    pub(super) fn message_line(&self, ui: &mut Ui, y: f32) {
        if let Some(text) = &self.message {
            at(ui, area(LEFT, y, RIGHT - LEFT, 24.0), |ui| {
                ui.add(Label::caption(text).accent());
            });
        }
    }

    pub(super) fn onboarding(&mut self, ui: &mut Ui) {
        if matches!(self.shared.status(), Status::Booting) {
            let time = ui.input(|i| i.time);
            let c = metrics::content_rect(ui.max_rect()).center();
            zerosize_ui::spinner(ui.painter(), c, 18.0, time);
            return;
        }
        at(ui, area(240.0, 250.0, 800.0, 460.0), |ui| {
            ui.spacing_mut().item_spacing.y = 22.0;
            ui.add(Label::title("Load the Fizmo OS"));
            zerosize_ui::body(
                ui,
                "Gizmo is the hardware of an Ensoniq Fizmo without its software. It needs a copy \
                 of the instrument's operating system, version 1.10, which Ensoniq published as \
                 an update for owners: a zip archive or the MIDI file inside it.",
            );
            zerosize_ui::body(
                ui,
                "Choose your copy. It stays on this computer, in Gizmo's data folder. A wave ROM \
                 is built in, so nothing else is needed.",
            );
            if ui
                .add(Button::new("CHOOSE OS FILE").strong(true).width(230.0))
                .clicked()
            {
                self.ask(Pick::Os);
            }
        });
        self.message_line(ui, 720.0);
    }

    pub(super) fn rom(&mut self, ui: &mut Ui) {
        at(ui, area(LEFT, 84.0, 500.0, 60.0), |ui| {
            ui.add(Label::title("Wave ROM").style(Type::TITLE.sized(36.0)));
        });
        let mut kind = self.settings.rom.index();
        at(ui, area(RIGHT - 800.0, 92.0, 800.0, 36.0), |ui| {
            ui.add(Segment::new(&mut kind, &RomKind::LABELS).caption("USE"));
        });
        let kind = RomKind::ALL[kind.min(RomKind::ALL.len() - 1)];
        if kind != self.settings.rom {
            self.settings.rom = kind;
            self.save_settings();
        }

        const ROW: f32 = 30.0;
        let width = (RIGHT - LEFT) / 4.0;
        let columns = [("", 0.0), ("WAVE", 40.0)];
        for (i, name) in WAVES.iter().enumerate() {
            let place = area(
                LEFT + (i / 15) as f32 * width,
                160.0 + (i % 15) as f32 * ROW,
                width - 16.0,
                ROW,
            );
            let own = self.settings.waves.contains_key(&(i + 1));
            let number = format!("{:02}", i + 1);
            let hit = at(ui, place, |ui| {
                ui.push_id(i, |ui| {
                    TableRow::new(&number, &[name], &columns)
                        .height(ROW)
                        .style(Type::VALUE_SM)
                        .selected(i + 1 == self.wave_slot)
                        .marked(own)
                        .show(ui)
                })
                .inner
            });
            if hit.clicked {
                self.wave_slot = i + 1;
            }
        }

        at(
            ui,
            Rect::from_min_max(pos2(LEFT, 626.0), pos2(RIGHT, 628.0)),
            rule,
        );
        let slot = self.wave_slot;
        let own = self.settings.waves.get(&slot).cloned();
        let title = format!("{slot:02} · {}", WAVES[slot - 1]);
        at(ui, area(LEFT, 646.0, 360.0, 150.0), |ui| {
            ui.spacing_mut().item_spacing.y = 14.0;
            ui.add(Label::section(&title));
            ui.add(Label::caption(own.as_deref().unwrap_or("BUILT-IN WAVE")));
            ui.horizontal(|ui| {
                if ui.add(Button::new("CHOOSE WAV")).clicked() {
                    self.ask(Pick::Wave(slot));
                }
                if own.is_some() && ui.add(Button::new("CLEAR")).clicked() {
                    self.settings.waves.remove(&slot);
                    self.save_settings();
                }
            });
        });
        if let Some(name) = own {
            let path = self.shared.store.dir().join("waves").join(name);
            if self.preview.as_ref().is_none_or(|p| p.0 != path) {
                let audio = std::fs::read(&path).ok();
                let audio = audio.and_then(|f| gizmo_core::wav::read(&f).ok());
                self.preview = Some((path, audio.map(|(a, _)| Peaks::from_samples(&a))));
            }
            if let Some((_, Some(peaks))) = &self.preview {
                at(ui, area(LEFT + 380.0, 646.0, 320.0, 120.0), |ui| {
                    ui.add(Waveform::new(peaks).size(320.0, 110.0));
                });
            }
        } else {
            at(ui, area(LEFT + 380.0, 646.0, 320.0, 150.0), |ui| {
                zerosize_ui::note(
                    ui,
                    "A WAV with cycles of 2048 samples becomes a transwave; a single cycle or any \
                     other recording is laid out the way the original wave was.",
                );
            });
        }
        let ready = self.ready();
        at(ui, area(RIGHT - 210.0, 646.0, 210.0, 170.0), |ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            if ui.add(Button::new("EXPORT ZIP").width(210.0)).clicked() && ready {
                self.ask(Pick::ExportRom);
            }
            if ui
                .add(Button::new("LOAD ROM").strong(true).width(210.0))
                .clicked()
            {
                self.boot();
            }
        });
        at(ui, area(RIGHT - 432.0, 646.0, 210.0, 170.0), |ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            if ui.add(Button::new("CHOOSE TABLES").width(210.0)).clicked() {
                self.ask(Pick::Tables);
            }
            if ui.add(Button::new("CHOOSE DUMP").width(210.0)).clicked() {
                self.ask(Pick::Dump);
            }
            if ui.add(Button::new("CHOOSE ZIP").width(210.0)).clicked() {
                self.ask(Pick::Zip);
            }
        });
        let loaded = format!(
            "LOADED NOW: {}",
            if self.rom.is_empty() {
                "NOTHING"
            } else {
                &self.rom
            }
        );
        at(ui, area(LEFT, 806.0, 600.0, 20.0), |ui| {
            ui.add(Label::caption(&loaded))
        });
        self.message_line(ui, 832.0);
    }

    pub(super) fn setup(&mut self, ui: &mut Ui) {
        at(ui, area(LEFT, 84.0, 500.0, 60.0), |ui| {
            ui.add(Label::title("Setup").style(Type::TITLE.sized(36.0)));
        });
        let label = |ui: &mut Ui, y: f32, text: &str| {
            at(ui, area(LEFT, y + 12.0, 220.0, 20.0), |ui| {
                ui.add(Label::caption(text))
            });
        };
        const X: f32 = LEFT + 230.0;
        let row = |y: f32| area(X, y, RIGHT - X, 44.0);

        label(ui, 165.0, "OPERATING SYSTEM");
        let os = self.shared.store.os_path();
        let os = if os.exists() {
            shown(&os)
        } else {
            "NONE YET".into()
        };
        at(ui, row(165.0), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.add(Field::new(&os).width(560.0));
                if ui.add(Button::new("CHOOSE")).clicked() {
                    self.ask(Pick::Os);
                }
                if ui.add(Button::new("RELOAD")).clicked() {
                    self.boot();
                }
            });
        });

        label(ui, 225.0, "WAVE ROM");
        let mut kind = self.settings.rom.index();
        at(ui, row(230.0), |ui| {
            ui.add(Segment::new(&mut kind, &RomKind::LABELS))
        });
        let kind = RomKind::ALL[kind.min(RomKind::ALL.len() - 1)];
        if kind != self.settings.rom {
            self.settings.rom = kind;
            self.boot();
        }

        label(ui, 285.0, "PRESET FILES");
        let ready = self.ready();
        at(ui, row(285.0), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                if ui.add(Button::new("IMPORT .SYX")).clicked() && ready {
                    self.ask(Pick::Import);
                }
                if ui.add(Button::new("EXPORT .SYX")).clicked() && ready {
                    self.ask(Pick::Export);
                }
            });
        });

        label(ui, 345.0, "DATA FOLDER");
        let dir = self.shared.store.dir().to_path_buf();
        at(ui, row(345.0), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.add(Field::new(&shown(&dir)).width(560.0));
                if ui.add(Button::new("OPEN")).clicked() {
                    let program = if cfg!(target_os = "macos") {
                        "open"
                    } else if cfg!(target_os = "windows") {
                        "explorer"
                    } else {
                        "xdg-open"
                    };
                    let opened = std::fs::create_dir_all(&dir)
                        .and_then(|()| std::process::Command::new(program).arg(&dir).spawn());
                    if let Err(e) = opened {
                        self.say(format!("Cannot open the folder: {e}"));
                    }
                }
            });
        });

        at(
            ui,
            Rect::from_min_max(pos2(LEFT, 415.0), pos2(RIGHT, 417.0)),
            rule,
        );
        label(ui, 435.0, "DAC EMULATION");
        let mut on = self.settings.dac;
        let state = if on { "ON" } else { "OFF" };
        at(ui, row(438.0), |ui| ui.add(Capsule::new(&mut on, state)));
        if on != self.settings.dac {
            self.settings.dac = on;
            self.shared.dac.store(on, Relaxed);
            self.save_settings();
        }

        label(ui, 495.0, "3D BACKGROUND");
        let mut on = self.settings.backdrop;
        let state = if on { "ON" } else { "OFF" };
        at(ui, row(498.0), |ui| ui.add(Capsule::new(&mut on, state)));
        if on != self.settings.backdrop {
            self.settings.backdrop = on;
            self.bg.visible = on;
            self.save_settings();
        }

        label(ui, 555.0, "WINDOW SIZE");
        const SCALES: [f32; 5] = [scale::DEFAULT_SCALE, 0.75, 1.0, 1.25, 1.5];
        let now = self.params.window.size().0 as f32 / metrics::CANVAS_W;
        let near = |i: &usize| (SCALES[*i] - now).abs() < 0.01;
        let was = (0..SCALES.len()).find(near).unwrap_or(usize::MAX);
        let mut size = was;
        at(ui, row(560.0), |ui| {
            ui.add(Segment::new(
                &mut size,
                &["62%", "75%", "100%", "125%", "150%"],
            ));
        });
        if size != was {
            scale::set(&self.params.window, SCALES[size]);
        }

        at(
            ui,
            Rect::from_min_max(pos2(LEFT, 625.0), pos2(RIGHT, 627.0)),
            rule,
        );
        Self::section(ui, LEFT, 645.0, "INSTRUMENT");
        let s = &self.shared;
        let number = |v: u32, unit: &str| format!("{v}{unit}");
        let values = [
            (
                "SPEED",
                format!("{:.1}×", s.speed.load(Relaxed) as f32 / 100.0),
            ),
            ("BOOT", number(s.boot_ms.load(Relaxed), " MS")),
            ("AHEAD", number(s.lead.load(Relaxed) * 1000 / 44_100, " MS")),
            ("DROPOUTS", number(s.underruns.load(Relaxed), "")),
            (
                "CHANNEL",
                number(u32::from(s.base_channel.load(Relaxed)) + 1, ""),
            ),
        ];
        at(ui, area(LEFT, 680.0, RIGHT - LEFT, 40.0), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 48.0;
                for (name, value) in &values {
                    ui.add(Readout::new(name, value));
                }
            });
        });
        at(ui, area(LEFT, 750.0, 900.0, 80.0), |ui| {
            zerosize_ui::note(
                ui,
                "The preset and all edits are saved with the project. The OS, wave ROM, saved \
                 presets and imported banks belong to this computer. Ensoniq and Fizmo are \
                 names of their owners, who have no part in this plugin.",
            );
        });
        self.message_line(ui, 832.0);
    }
}
