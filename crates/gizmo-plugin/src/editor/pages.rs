//! HOME, the preset list and the pages that edit a sound.

use gizmo_core::params::{
    ENVELOPES, FILTER_1, FILTER_2, KEYS, LEVEL, LFO, NOISE, PITCH, WAVE, WAVES,
};
use gizmo_core::settings::{EFFECT, EFFECTS, PRESET_SETTINGS, REVERB, TEMPO};
use nih_plug::prelude::ParamSetter;
use nih_plug_egui::egui::{Rect, Ui, pos2};
use zerosize_ui::{
    AmountSlider, Button, ChainHit, DotGraph, Icon, Label, Node, NodeState, Numeral, Segment,
    SignalChain, Step, TableRow, Type, patch_stepper, rule,
};

use super::{Gui, LEFT, Page, RIGHT, area, at};
use crate::params::REST;
use crate::patch::{Scope, Target};

fn wave_name(n: i16) -> &'static str {
    let index = usize::try_from(n).ok().and_then(|n| n.checked_sub(1));
    index
        .and_then(|i| WAVES.get(i))
        .copied()
        .unwrap_or("NO WAVE")
}

impl Gui {
    pub(super) fn home(&mut self, ui: &mut Ui, setter: Option<&ParamSetter>) {
        let number = format!("{:02}", self.patch.preset + 1);
        let bank = if self.patch.preset < 32 { 1 } else { 2 };
        at(ui, area(LEFT + 60.0, 92.0, 400.0, 20.0), |ui| {
            ui.add(Label::caption(&format!("BANK {bank} · PRESET")));
        });
        let step = at(ui, area(LEFT + 20.0, 112.0, 460.0, 150.0), |ui| {
            patch_stepper(ui, &number, 128.0)
        });
        match step {
            Some(Step::Next) => self.choose_preset(self.patch.preset + 1),
            Some(Step::Prev) => self.choose_preset(self.patch.preset + 63),
            None => {}
        }
        let changes = self.patch.changes_from(&self.reference).len();
        let sub = match changes {
            0 => "AS LOADED".to_owned(),
            1 => "1 VALUE CHANGED".to_owned(),
            n => format!("{n} VALUES CHANGED"),
        };
        let name = self.patch.name.trim().to_owned();
        at(ui, area(560.0, 96.0, RIGHT - 560.0, 210.0), |ui| {
            ui.spacing_mut().item_spacing.y = 18.0;
            ui.add(Label::title(&name));
            ui.add(Label::sub(&sub).style(Type::SUBLABEL));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 24.0;
                ui.add(AmountSlider::new(&mut self.amount));
                let random = Button::new("RANDOM")
                    .strong(true)
                    .icon(Icon::Dice)
                    .width(150.0);
                if ui.add(random).clicked() {
                    let scope = Scope::ALL[self.scope];
                    let patch = self.patch.randomized(scope, self.amount, &mut self.rng);
                    self.replace(patch);
                }
                if ui.add(Button::new("UNDO")).clicked()
                    && let Some(patch) = self.undo.pop()
                {
                    self.shared.apply(&patch);
                }
            });
            ui.add(Segment::new(&mut self.scope, &Scope::LABELS).caption("SCOPE"));
        });

        let details = [0, 1, 2, 3].map(|s| {
            let sound = &self.patch.sounds[s];
            (
                format!("SOUND {}", s + 1),
                sound.name.trim().to_uppercase(),
                sound.on,
            )
        });
        let on = |on: bool| if on { NodeState::On } else { NodeState::Off };
        let sources = details
            .each_ref()
            .map(|(n, d, playing)| Node::new(n).detail(d).state(on(*playing)));
        let get = |i: usize| self.patch.get(Target::Setting(i as u8));
        let wave = wave_name(self.patch.sounds[self.sound].osc[0].wave);
        let cutoff = self.patch.get(Target::Osc {
            sound: self.sound as u8,
            osc: 0,
            id: 32,
        });
        let filter = format!("CUTOFF {cutoff}");
        let level = self.patch.get(Target::Osc {
            sound: self.sound as u8,
            osc: 0,
            id: 12,
        });
        let level = format!("LEVEL {level}");
        let effect = EFFECTS[get(EFFECT).clamp(0, 40) as usize].to_uppercase();
        let reverb = match get(REVERB) {
            r if r < 0 => "PRESET".to_owned(),
            r => format!("TYPE {}", r + 1),
        };
        let chain = [
            Node::new("WAVE").detail(wave),
            Node::new("FILTER").detail(&filter),
            Node::new("AMP").detail(&level),
            Node::new("INSERT")
                .detail(&effect)
                .state(on(get(EFFECT + 3) > 0)),
            Node::new("REVERB")
                .detail(&reverb)
                .state(on(get(EFFECT + 4) > 0)),
        ];
        let hit = at(
            ui,
            area(LEFT + 10.0, 365.0, RIGHT - LEFT - 40.0, 170.0),
            |ui| {
                SignalChain::new(&chain)
                    .sources(&sources, 2)
                    .source_step(210.0, 96.0)
                    .spacing(136.0)
                    .show(ui)
            },
        );
        match hit {
            Some(ChainHit::Source(s)) => (self.sound, self.page) = (s, Page::Mix),
            Some(ChainHit::Node(n)) => {
                self.page = [Page::Wave, Page::Filter, Page::Env, Page::Fx, Page::Fx][n];
            }
            None => {}
        }
        at(
            ui,
            Rect::from_min_max(pos2(LEFT, 585.0), pos2(RIGHT, 587.0)),
            rule,
        );
        let span = (RIGHT - LEFT) / 8.0;
        for (i, p) in self.params.dials().into_iter().enumerate() {
            let center = pos2(LEFT + span * (i as f32 + 0.5), 725.0);
            Self::dial(ui, center, &format!("E{}", i + 1), p, REST[i], setter);
        }
    }

    pub(super) fn presets(&mut self, ui: &mut Ui) {
        at(ui, area(LEFT, 84.0, 700.0, 60.0), |ui| {
            ui.add(Label::title("Presets").style(Type::TITLE.sized(36.0)));
        });
        const ROW: f32 = 40.0;
        let width = (RIGHT - LEFT) / 4.0;
        let columns = [("", 0.0), ("NAME", 44.0)];
        for i in 0..self.names.len() {
            let place = area(
                LEFT + (i / 16) as f32 * width,
                160.0 + (i % 16) as f32 * ROW,
                width - 16.0,
                ROW,
            );
            let (number, name) = (format!("{:02}", i + 1), self.names[i].trim());
            let hit = at(ui, place, |ui| {
                ui.push_id(i, |ui| {
                    TableRow::new(&number, &[name], &columns)
                        .height(ROW)
                        .style(Type::VALUE_SM)
                        .selected(i == self.patch.preset)
                        .show(ui)
                })
                .inner
            });
            if hit.clicked {
                self.choose_preset(i);
            }
        }
    }

    pub(super) fn wave(&mut self, ui: &mut Ui) {
        self.selector(ui, "Wave and pitch");
        let (sound, osc) = (self.sound as u8, self.osc as u8);
        let t = Target::Wave { sound, osc };
        let old = i32::from(self.patch.get(t));
        let mut v = old.max(1);
        let name = |v: i32| wave_name(v as i16).to_owned();
        at(ui, area(LEFT, 205.0, 760.0, 110.0), |ui| {
            ui.add(Label::caption("TRANSWAVE"));
            ui.add(
                Numeral::new(&mut v, 1..=WAVES.len() as i32)
                    .size(44.0)
                    .default(self.reference.get(t).into())
                    .stored(self.reference.get(t).into())
                    .format(&name)
                    .list(20)
                    .id_salt(("wave", sound, osc)),
            );
        });
        if v != old.max(1) {
            self.edit(t, v);
        }
        Self::section(ui, LEFT, 330.0, "WAVE POSITION");
        self.grid(ui, LEFT, 350.0, 8, WAVE);
        Self::section(ui, LEFT, 520.0, "PITCH");
        self.grid(ui, LEFT, 540.0, 8, PITCH);
    }

    pub(super) fn filter(&mut self, ui: &mut Ui) {
        self.selector(ui, "Filter");
        Self::section(ui, LEFT, 205.0, "FILTER 1");
        self.grid(ui, LEFT, 225.0, 8, FILTER_1);
        Self::section(ui, LEFT, 545.0, "FILTER 2");
        self.grid(ui, LEFT, 570.0, 8, FILTER_2);
    }

    pub(super) fn env(&mut self, ui: &mut Ui) {
        self.selector(ui, "Envelopes");
        at(ui, area(LEFT, 200.0, 700.0, 40.0), |ui| {
            let names = ["ENV 1 · PITCH", "ENV 2 · FILTER", "ENV 3 · AMP"];
            ui.add(Segment::new(&mut self.envelope, &names));
        });
        let list = ENVELOPES[self.envelope];
        let get = |i: usize| {
            let (sound, osc) = (self.sound as u8, self.osc as u8);
            let id = list[i].id;
            f32::from(self.patch.get(Target::Osc { sound, osc, id }))
        };
        // Attack, times 2 and 3, decay, a held stretch, release.
        let times = [get(1), get(3), get(5), get(7), 40.0, get(9)].map(|t| t + 2.0);
        let levels = [get(2), get(4), get(6), get(8), get(8), 0.0];
        let total: f32 = times.iter().sum();
        let mut x = 0.0;
        let mut points = vec![[0.0, 0.0]];
        for (t, level) in times.into_iter().zip(levels) {
            x += t / total;
            points.push([x, level / 127.0]);
        }
        at(ui, area(LEFT, 250.0, RIGHT - LEFT, 230.0), |ui| {
            ui.add(
                DotGraph::new(&points)
                    .size(RIGHT - LEFT, 220.0)
                    .handles(true),
            );
        });
        // The panel's four knobs first, then the rest of the shape.
        let order = [1, 7, 8, 9, 2, 3, 4, 5, 6, 0, 10, 11, 12, 13, 14];
        let sorted = order.map(|i| list[i]);
        self.grid(ui, LEFT, 505.0, 8, &sorted);
    }

    pub(super) fn modulation(&mut self, ui: &mut Ui) {
        self.selector(ui, "Modulation");
        Self::section(ui, LEFT, 215.0, "LFO");
        self.grid(ui, LEFT, 240.0, 8, LFO);
        Self::section(ui, LEFT, 575.0, "NOISE GENERATOR");
        self.grid(ui, LEFT, 600.0, 8, NOISE);
    }

    pub(super) fn mix(&mut self, ui: &mut Ui) {
        self.selector(ui, "Mix and keys");
        Self::section(ui, LEFT, 195.0, "LEVEL AND OUTPUT");
        self.grid(ui, LEFT, 212.0, 8, LEVEL);
        Self::section(ui, LEFT, 525.0, "KEYS AND VELOCITY");
        self.grid(ui, LEFT, 542.0, 8, KEYS);
    }

    pub(super) fn effects(&mut self, ui: &mut Ui) {
        at(ui, area(LEFT, 84.0, 700.0, 60.0), |ui| {
            ui.add(Label::title("Effects").style(Type::TITLE.sized(36.0)));
        });
        let t = Target::Setting(EFFECT as u8);
        let old = i32::from(self.patch.get(t));
        let mut v = old;
        let name = |v: i32| EFFECTS[v.clamp(0, 40) as usize].to_uppercase();
        at(ui, area(LEFT, 180.0, 1100.0, 130.0), |ui| {
            ui.add(Label::caption("INSERT EFFECT"));
            ui.add(
                Numeral::new(&mut v, 0..=40)
                    .size(48.0)
                    .default(self.reference.get(t).into())
                    .stored(self.reference.get(t).into())
                    .format(&name)
                    .list(20)
                    .id_salt("effect"),
            );
        });
        if v != old {
            self.edit(t, v);
        }
        Self::section(ui, LEFT, 360.0, "SETTINGS");
        self.settings_grid(ui, LEFT, 390.0, 8, EFFECT + 1..TEMPO);
        at(ui, area(LEFT, 580.0, 900.0, 160.0), |ui| {
            zerosize_ui::note(
                ui,
                "Which sounds go through the insert effect, a reverb or neither is set per \
                 oscillator with FX BUS on the MIX page. A variation replaces the preset's own \
                 effect settings; loading the preset brings them back.",
            );
        });
    }

    pub(super) fn arp(&mut self, ui: &mut Ui) {
        at(ui, area(LEFT, 84.0, 700.0, 60.0), |ui| {
            ui.add(Label::title("Arpeggiator").style(Type::TITLE.sized(36.0)));
        });
        self.settings_grid(ui, LEFT, 190.0, 8, TEMPO..PRESET_SETTINGS);
    }
}
