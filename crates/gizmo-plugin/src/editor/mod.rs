//! The editor: thirteen pages on a 1280 x 960 canvas, built on `zerosize-ui`.
//!
//! The editor owns no sound state. Every frame it copies what the worker
//! published, and every change goes back as a request to the instrument.

mod analyzer;
mod pages;
mod pages_banks;
mod pages_files;
mod pages_panel;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

use gizmo_core::params::{Labels, Param};
use gizmo_core::settings::{FX_MIX, REVERB_MIX, SETTINGS, VARIATION, VARIATIONS};
use nih_plug::prelude::{Editor, IntParam, ParamSetter};
use nih_plug_egui::create_egui_editor;
use nih_plug_egui::egui::{self, Rect, Ui, UiBuilder, Vec2, pos2, vec2};
use zerosize_ui::{
    Button, Capsule, Header, Knob, KnobSize, Label, Readout, Skin, Stepper, TabBar, Type, metrics,
};

use crate::bg3d::{Bg3d, BgView};
use crate::engine::{Control, PanelView, Shared, Status};
use crate::files::Settings;
use crate::params::GizmoParams;
use crate::patch::{Patch, Rng, Target};
use crate::scale;

/// The violet of the case, with the lime of the lettering as accent.
pub const SKIN: Skin = Skin::from_hex(0x24_12_4A, 0xF3_EE_FF, 0xC6_F5_3C).with_danger(0xFF_9A_8A);

/// The oscillator parameter Cutoff of filter 1.
const CUTOFF: u8 = 32;

/// Notes the AUDITION button holds.
const CHORD: [u8; 3] = [60, 64, 67];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Home,
    Presets,
    Wave,
    Filter,
    Env,
    Mod,
    Mix,
    Fx,
    Arp,
    System,
    Analyzer,
    Rom,
    Setup,
}

impl Page {
    pub const ALL: [Self; 13] = [
        Self::Home,
        Self::Presets,
        Self::Wave,
        Self::Filter,
        Self::Env,
        Self::Mod,
        Self::Mix,
        Self::Fx,
        Self::Arp,
        Self::System,
        Self::Analyzer,
        Self::Rom,
        Self::Setup,
    ];
    pub const LABELS: [&'static str; 13] = [
        "HOME", "PRESETS", "WAVE", "FILTER", "ENV", "MOD", "MIX", "FX", "ARP", "PANEL", "ANALYZER",
        "ROM", "SETUP",
    ];

    const fn view(self) -> BgView {
        match self {
            Self::Home | Self::Presets => BgView::HOME,
            Self::Wave => BgView::WAVE,
            Self::Filter => BgView::FILTER,
            Self::Env => BgView::ENVELOPE,
            Self::Mod => BgView::MODULATION,
            Self::Mix => BgView::MIX,
            Self::Fx | Self::System => BgView::EFFECTS,
            Self::Arp => BgView::ARP,
            Self::Analyzer => BgView::ANALYZER,
            Self::Rom => BgView::ROM,
            Self::Setup => BgView::SETUP,
        }
    }
}

/// Runs `add` in a part of the canvas.
fn at<R>(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope_builder(UiBuilder::new().max_rect(rect), add).inner
}

fn area(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

const LEFT: f32 = metrics::PLATE_INSET + metrics::SPACE_10;
const RIGHT: f32 = metrics::CANVAS_W - LEFT;

fn note_name(n: i32) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{}{}", NAMES[(n.rem_euclid(12)) as usize], n / 12 - 1)
}

/// A path with the home folder shortened.
fn shown(path: &Path) -> String {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    home.and_then(|h| path.strip_prefix(h).ok().map(Path::to_path_buf))
        .map_or_else(
            || path.display().to_string(),
            |rest| format!("~/{}", rest.display()),
        )
}

pub struct Gui {
    params: Arc<GizmoParams>,
    shared: Arc<Shared>,
    settings: Settings,
    page: Page,
    // Copies of what the worker published.
    patch: Patch,
    reference: Patch,
    names: Vec<String>,
    browser: pages_banks::Browser,
    panel: Option<PanelView>,
    rom: String,
    message: Option<String>,

    sound: usize,
    osc: usize,
    envelope: usize,
    amount: f32,
    scope: usize,
    rng: Rng,
    undo: Vec<Patch>,
    /// Mixes that FX RACK brings back.
    dry: Option<[i16; 2]>,
    audition: bool,
    held: Option<u8>,
    wave_slot: usize,
    preview: Option<(PathBuf, Option<zerosize_ui::Peaks>)>,
    dialog: pages_files::Dialog,
    analyzer: analyzer::AnalyzerState,
    bg: Bg3d,
    /// Status line and when it was made; the speed would flicker otherwise.
    status: (String, f64),
}

impl Drop for Gui {
    fn drop(&mut self) {
        self.set_audition(false);
        if let Some(b) = self.held.take() {
            self.shared.send(Control::Button(b, false));
        }
    }
}

impl Gui {
    fn new(params: Arc<GizmoParams>, shared: Arc<Shared>) -> Self {
        let settings = shared.store.settings();
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.as_nanos() as u64);
        Self {
            bg: Bg3d::new(settings.backdrop),
            params,
            shared,
            settings,
            page: Page::Home,
            patch: Patch::default(),
            reference: Patch::default(),
            names: vec![],
            browser: pages_banks::Browser::default(),
            panel: None,
            rom: String::new(),
            message: None,
            sound: 0,
            osc: 0,
            envelope: 0,
            amount: 0.25,
            scope: 0,
            rng: Rng(seed),
            undo: vec![],
            dry: None,
            audition: false,
            held: None,
            wave_slot: 1,
            preview: None,
            dialog: pages_files::Dialog::default(),
            analyzer: analyzer::AnalyzerState::new(),
            status: (String::new(), f64::MIN),
        }
    }

    fn sync(&mut self) {
        let mut view = self.shared.view();
        if view.patch.preset != self.patch.preset {
            self.undo.clear();
            self.dry = None;
        }
        self.patch.clone_from(&view.patch);
        self.reference.clone_from(&view.reference);
        self.names.clone_from(&view.names);
        self.panel.clone_from(&view.panel);
        self.rom.clone_from(&view.rom);
        self.message.clone_from(&view.message);
        let (dump, saved) = (view.sysex.clone(), view.saved.take());
        let zip = view.zip.take();
        drop(view);
        if let Some(changed) = zip {
            self.use_zip(changed);
        }
        self.browser
            .sync(&self.shared.store, self.patch.preset, dump.as_ref(), saved);
        if let Some(sound) = self.patch.sounds.get(self.sound)
            && sound.osc[self.osc].values.is_empty()
        {
            (self.sound, self.osc) = (0, 0);
        }
    }

    fn ready(&self) -> bool {
        !self.patch.settings.is_empty() && self.shared.status() == Status::Running
    }

    fn edit(&mut self, t: Target, value: i32) {
        self.patch.set(t, value as i16);
        self.shared.edit(t, value as i16);
    }

    /// Applies a whole patch, which UNDO takes back.
    fn replace(&mut self, patch: Patch) {
        self.undo.push(self.patch.clone());
        if self.undo.len() > 32 {
            self.undo.remove(0);
        }
        self.shared.apply(&patch);
    }

    fn choose_preset(&mut self, n: usize) {
        self.undo.clear();
        self.shared.send(Control::Preset(n % 64));
    }

    fn set_audition(&mut self, on: bool) {
        if std::mem::replace(&mut self.audition, on) == on {
            return;
        }
        let channel = self.shared.base_channel.load(Relaxed);
        for note in CHORD {
            let message = if on {
                [0x90 | channel, note, 100]
            } else {
                [0x80 | channel, note, 0]
            };
            self.shared.send(Control::Midi(message));
        }
    }

    fn save_settings(&mut self) {
        if let Err(e) = self.shared.store.save_settings(&self.settings) {
            self.say(e);
        }
    }

    fn say(&self, text: impl Into<String>) {
        self.shared.view().message = Some(text.into());
    }

    fn status_line(&mut self, now: f64) -> String {
        let status = self.shared.status();
        if status != Status::Running {
            self.status.1 = f64::MIN;
            return match status {
                Status::Idle => "STOPPED",
                Status::NoOs => "OS FILE NEEDED",
                Status::Booting => "BOOTING",
                Status::Failed => "NOT RUNNING",
                Status::Running => "",
            }
            .into();
        }
        if now - self.status.1 >= 1.0 {
            let speed = self.shared.speed.load(Relaxed) as f32 / 100.0;
            if speed == 0.0 {
                return "RUNNING".into();
            }
            self.status = (format!("RUNNING · {speed:.1}× RT"), now);
        }
        self.status.0.clone()
    }

    fn header(&mut self, ui: &mut Ui) {
        let status = self.status_line(ui.input(|i| i.time));
        let running = self.ready();
        let program = format!("P{}", self.browser.label().1);
        let voices = self.shared.voices.load(Relaxed).to_string();
        let color = if running { SKIN.ink_2() } else { SKIN.accent };
        let header = Header::new("GIZMO").status(&status).status_color(color);
        let mut fx = running
            && (self.patch.get(Target::Setting(FX_MIX as u8)) > 0
                || self.patch.get(Target::Setting(REVERB_MIX as u8)) > 0);
        let mut audition = self.audition;
        let [mut panic, mut init] = [false; 2];
        let was = fx;
        at(ui, metrics::header_rect(ui.max_rect()), |ui| {
            header.show(
                ui,
                |ui| {
                    ui.add(Readout::new("PROG", if running { &program } else { "--" }));
                    ui.add(Readout::new("VOICES", if running { &voices } else { "--" }));
                },
                |ui| {
                    panic = ui.add(Button::new("PANIC")).clicked();
                    ui.add(Capsule::new(&mut fx, "FX RACK"));
                    ui.add(Capsule::new(&mut audition, "AUDITION"));
                    init = ui.add(Button::new("INIT")).clicked();
                },
            );
        });
        if !running {
            return;
        }
        self.set_audition(audition);
        if panic {
            self.audition = false;
            self.shared.send(Control::Panic);
        }
        if init {
            self.replace(self.patch.init());
        }
        if fx != was {
            let mixes = [FX_MIX, REVERB_MIX].map(|i| Target::Setting(i as u8));
            let to = if fx {
                self.dry.take().unwrap_or([64, 64])
            } else {
                self.dry = Some(mixes.map(|t| self.patch.get(t)));
                [0, 0]
            };
            for (t, v) in mixes.into_iter().zip(to) {
                self.edit(t, v.into());
            }
        }
    }

    fn frame(&mut self, ctx: &egui::Context, setter: Option<&ParamSetter>) {
        self.sync();
        self.poll_dialog(ctx);
        let state = Arc::clone(&self.params.window);
        scale::apply_zoom(ctx, &state);
        self.bg.look(self.page.view());
        let cutoff = Target::Osc {
            sound: self.sound as u8,
            osc: self.osc as u8,
            id: CUTOFF,
        };
        let filtering = self.page == Page::Filter && self.ready();
        self.bg
            .cutoff(filtering.then(|| f32::from(self.patch.get(cutoff)) / 127.0));
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(SKIN.ground))
            .show(ctx, |ui| {
                let index = self.page as usize;
                let _ = zerosize_ui::faceplate_with(ui, index, &mut [&mut self.bg]);
                self.header(ui);
                let files = matches!(self.page, Page::Rom | Page::Setup | Page::Analyzer);
                match self.page {
                    _ if !files && !self.ready() => self.onboarding(ui),
                    Page::Home => self.home(ui, setter),
                    Page::Presets => self.presets(ui),
                    Page::Wave => self.wave(ui),
                    Page::Filter => self.filter(ui),
                    Page::Env => self.env(ui),
                    Page::Mod => self.modulation(ui),
                    Page::Mix => self.mix(ui),
                    Page::Fx => self.effects(ui),
                    Page::Arp => self.arp(ui),
                    Page::System => self.system(ui),
                    Page::Analyzer => {
                        let plate = metrics::plate_rect(ui.max_rect());
                        self.analyzer.show(ui, plate, &self.shared.analyzer);
                    }
                    Page::Rom => self.rom(ui),
                    Page::Setup => self.setup(ui),
                }
                let mut page = index;
                let bar = metrics::tabbar_rect(ui.max_rect());
                at(ui, bar, |ui| {
                    ui.add(TabBar::new(&mut page, &Page::LABELS).spread(zerosize_ui::Spread::Edges))
                });
                self.page = Page::ALL[page];
                scale::grip(ui, &state);
            });
        let wait = if self.page == Page::Analyzer { 16 } else { 50 };
        ctx.request_repaint_after(Duration::from_millis(wait));
    }

    // ---- controls shared by the pages

    /// Value of `t` with a control for it, centred in `cell`.
    fn control(
        &mut self,
        ui: &mut Ui,
        cell: Rect,
        t: Target,
        name: &str,
        range: (i16, i16),
        text: Text,
    ) {
        let old = i32::from(self.patch.get(t));
        let stored = i32::from(self.reference.get(t));
        let range = i32::from(range.0)..=i32::from(range.1);
        let mut v = old;
        let caption = name.to_uppercase();
        match text {
            Text::Number | Text::Note => {
                let mut knob = Knob::new(&mut v, range.clone())
                    .size(KnobSize::Medium)
                    .label(&caption)
                    .default(stored.clamp(*range.start(), *range.end()))
                    .stored(stored)
                    .signed(*range.start() < -1)
                    .origin(0.clamp(*range.start(), *range.end()))
                    .id_salt(t);
                if matches!(text, Text::Note) {
                    knob = knob.format(&note_name);
                }
                let size = knob.desired_size(ui);
                let place = Rect::from_center_size(cell.center(), size);
                let _ = knob.show_at(ui, place);
            }
            Text::Names(name) => {
                let format = |v: i32| name(v as i16).to_uppercase();
                let place = Rect::from_center_size(cell.center(), vec2(cell.width() - 6.0, 62.0));
                at(ui, place, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add(
                            Stepper::new(&mut v, range)
                                .format(&format)
                                .default(stored)
                                .style(Type::VALUE_SM)
                                .accent(old != stored)
                                .fit_value(true)
                                .list(14)
                                .id_salt(t),
                        );
                        ui.add_space(6.0);
                        ui.add(Label::caption(&caption).style(Type::SUBLABEL));
                    });
                });
            }
        }
        if v != old {
            self.edit(t, v);
        }
    }

    /// Controls for oscillator parameters of the chosen sound, row by row.
    fn grid(&mut self, ui: &mut Ui, x: f32, y: f32, columns: usize, params: &[Param]) {
        for (i, p) in params.iter().enumerate() {
            let t = Target::Osc {
                sound: self.sound as u8,
                osc: self.osc as u8,
                id: p.id,
            };
            let text = match p.labels {
                Labels::Names(_) => Text::Names(&|v| p.text(v)),
                Labels::Number if is_key(p.name) => Text::Note,
                Labels::Number => Text::Number,
            };
            self.control(ui, cell(x, y, columns, i), t, p.name, (p.min, p.max), text);
        }
    }

    /// Controls for panel settings.
    fn settings_grid(
        &mut self,
        ui: &mut Ui,
        x: f32,
        y: f32,
        columns: usize,
        which: std::ops::Range<usize>,
    ) {
        for (cell_at, i) in which.enumerate() {
            let s = &SETTINGS[i];
            let mut range = (s.min, s.max);
            if i == VARIATION {
                let effect = self.patch.get(Target::Setting(0)).clamp(0, 40);
                range.1 = VARIATIONS[effect as usize];
            }
            let named = !s.labels.is_empty() || s.min == -1;
            let text = if named {
                Text::Names(&|v| s.text(v))
            } else if s.name.ends_with("Note") {
                Text::Note
            } else {
                Text::Number
            };
            let place = cell(x, y, columns, cell_at);
            self.control(ui, place, Target::Setting(i as u8), s.name, range, text);
        }
    }

    /// Host parameter as a big knob.
    fn dial(
        ui: &mut Ui,
        center: egui::Pos2,
        slot: &str,
        p: &IntParam,
        rest: u8,
        setter: Option<&ParamSetter>,
    ) {
        use nih_plug::prelude::Param as _;
        let mut v = p.value();
        let label = p.name().to_uppercase();
        let knob = Knob::new(&mut v, 0..=127)
            .label(&label)
            .slot(slot)
            .default(rest.into())
            .origin(if rest == 64 { 64 } else { 0 })
            .id_salt(slot);
        let size = knob.desired_size(ui);
        let _ = knob.show_at(ui, Rect::from_center_size(center, size));
        if v != p.value()
            && let Some(setter) = setter
        {
            setter.begin_set_parameter(p);
            setter.set_parameter(p, v);
            setter.end_set_parameter(p);
        }
    }

    /// Sound and oscillator that the page edits.
    fn selector(&mut self, ui: &mut Ui, title: &str) {
        at(ui, area(LEFT, 84.0, 400.0, 70.0), |ui| {
            ui.add(Label::title(title).style(Type::TITLE.sized(36.0)));
        });
        let sounds = [0, 1, 2, 3].map(|s| {
            let name = self.patch.sounds[s].name.trim().to_uppercase();
            format!("{} {name}", s + 1)
        });
        at(ui, area(LEFT, 140.0, 760.0, 40.0), |ui| {
            ui.add(zerosize_ui::Segment::new(&mut self.sound, &sounds));
        });
        at(ui, area(RIGHT - 420.0, 92.0, 420.0, 40.0), |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut on = self.patch.sounds[self.sound].on;
                let was = on;
                ui.add(Capsule::new(&mut on, "SOUND ON"));
                if on != was {
                    self.edit(Target::Enable(self.sound as u8), on.into());
                }
                ui.add_space(16.0);
                ui.add(
                    zerosize_ui::Switch::new(&mut self.osc, &["OSC 1", "OSC 2"]).size(170.0, 34.0),
                );
            });
        });
    }

    fn section(ui: &mut Ui, x: f32, y: f32, text: &str) {
        at(ui, area(x, y, 500.0, 20.0), |ui| {
            ui.add(Label::section(text))
        });
    }
}

/// How a control shows its value.
enum Text<'a> {
    Number,
    Note,
    Names(&'a dyn Fn(i16) -> String),
}

fn is_key(name: &str) -> bool {
    matches!(name, "Key Low" | "Key High" | "Rolloff Key" | "Track Break")
}

const CELL: Vec2 = vec2(146.0, 148.0);

fn cell(x: f32, y: f32, columns: usize, i: usize) -> Rect {
    let step = vec2((i % columns) as f32 * CELL.x, (i / columns) as f32 * CELL.y);
    Rect::from_min_size(pos2(x, y) + step, CELL)
}

fn prepare(ctx: &egui::Context) {
    zerosize_ui::install(ctx, SKIN);
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
}

pub fn create(params: Arc<GizmoParams>, shared: Arc<Shared>) -> Option<Box<dyn Editor>> {
    let state = Arc::clone(&params.window);
    create_egui_editor(
        state,
        Gui::new(params, shared),
        |ctx, gui| {
            prepare(ctx);
            scale::apply_zoom(ctx, &gui.params.window);
            gui.bg.reset_gl_context();
        },
        |ctx, setter, gui| gui.frame(ctx, Some(setter)),
    )
}

/// Runs the editor without a window, for tests and screenshots.
pub struct Headless {
    gui: Gui,
    ctx: egui::Context,
    time: f64,
}

impl Headless {
    #[must_use]
    pub fn new(params: Arc<GizmoParams>, shared: Arc<Shared>) -> Self {
        let ctx = egui::Context::default();
        prepare(&ctx);
        Self {
            gui: Gui::new(params, shared),
            ctx,
            time: 0.0,
        }
    }

    pub const fn show(&mut self, page: Page) {
        self.gui.page = page;
        self.gui.bg.jump(page.view());
    }

    #[must_use]
    pub const fn page(&self) -> Page {
        self.gui.page
    }

    pub const fn show_backdrop(&mut self, on: bool) {
        self.gui.bg.visible = on;
    }

    /// Whether the backdrop holds OpenGL objects.
    #[must_use]
    pub fn backdrop_loaded(&self) -> bool {
        self.gui.bg.has_gl_resources()
    }

    /// As when the editor's window is opened again.
    pub fn reopen(&mut self) {
        self.ctx = egui::Context::default();
        prepare(&self.ctx);
        self.gui.bg.reset_gl_context();
    }

    pub const fn ctx(&self) -> &egui::Context {
        &self.ctx
    }

    /// One frame; positions in `events` are canvas points.
    pub fn frame(&mut self, native_ppp: f32, events: Vec<egui::Event>) -> egui::FullOutput {
        let (w, _) = self.gui.params.window.size();
        let zoom = w as f32 / metrics::CANVAS_W;
        self.time += 1.0 / 30.0;
        let viewport = egui::ViewportInfo {
            native_pixels_per_point: Some(native_ppp),
            focused: Some(true),
            ..Default::default()
        };
        let modifiers = events.iter().rev().find_map(|e| match e {
            egui::Event::PointerButton { modifiers, .. } | egui::Event::Key { modifiers, .. } => {
                Some(*modifiers)
            }
            _ => None,
        });
        let input = egui::RawInput {
            modifiers: modifiers.unwrap_or_default(),
            screen_rect: Some(area(0.0, 0.0, metrics::CANVAS_W, metrics::CANVAS_H)),
            time: Some(self.time),
            focused: true,
            events,
            viewports: std::iter::once((egui::ViewportId::ROOT, viewport)).collect(),
            ..Default::default()
        };
        self.ctx.set_zoom_factor(zoom);
        self.ctx.run(input, |ctx| self.gui.frame(ctx, None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_skin_can_be_read() {
        let on_ground = |c| Skin::contrast(c, SKIN.ground);
        assert!(on_ground(SKIN.ink) >= 7.0);
        assert!(
            on_ground(SKIN.ink_3()) >= 4.5,
            "{}",
            on_ground(SKIN.ink_3())
        );
        assert!(
            on_ground(SKIN.line_hi()) >= 3.0,
            "{}",
            on_ground(SKIN.line_hi())
        );
        assert!(on_ground(SKIN.accent) >= 3.0);
    }

    #[test]
    fn every_page_has_a_label_and_its_place() {
        for (i, p) in Page::ALL.into_iter().enumerate() {
            assert_eq!(p as usize, i);
        }
    }

    #[test]
    fn notes_are_named_like_on_the_display() {
        assert_eq!(note_name(0), "C-1");
        assert_eq!(note_name(60), "C4");
        assert_eq!(note_name(127), "G9");
    }
}
