//! The front panel as the instrument has it, and its MIDI menu.

use gizmo_core::panel::Led;
use gizmo_core::settings::{PRESET_SETTINGS, SETTINGS};
use nih_plug_egui::egui::{Rect, Stroke, Ui, pos2, vec2};
use zerosize_ui::{Button, Label, Type, led};

use super::{Gui, LEFT, RIGHT, SKIN, area, at};
use crate::engine::Control;

/// Every button of the panel with its number on the panel's serial line.
const BUTTONS: [(u8, &str); 34] = [
    (0x00, "SOUND 1"),
    (0x07, "SOUND 2"),
    (0x09, "SOUND 3"),
    (0x02, "SOUND 4"),
    (0x0F, "OSC 1"),
    (0x0A, "OSC 2"),
    (0x19, "BANK"),
    (0x0E, "- / NO"),
    (0x0D, "+ / YES"),
    (0x0B, "SAVE"),
    (0x0C, "DUMP"),
    (0x08, "MIDI"),
    (0x17, "PITCH MOD"),
    (0x15, "WAVE MOD"),
    (0x11, "CUT MOD"),
    (0x12, "FILTER"),
    (0x14, "KEY TRACK"),
    (0x10, "ENV SEL"),
    (0x18, "ENV MODE"),
    (0x1A, "ENV VEL"),
    (0x1B, "LFO SHAPE"),
    (0x1C, "NOISE"),
    (0x1F, "GLIDE"),
    (0x13, "FX BUS"),
    (0x04, "INSERT"),
    (0x01, "REVERB"),
    (0x16, "VAR DOWN"),
    (0x1D, "VAR UP"),
    (0x05, "ARP ON"),
    (0x06, "ARP KEYS"),
    (0x03, "ARP RANGE"),
    (0x21, "ARP MODE"),
    (0x1E, "TEMPO"),
    (0x20, "COMPARE"),
];

impl Gui {
    pub(super) fn system(&mut self, ui: &mut Ui) {
        at(ui, area(LEFT, 84.0, 700.0, 60.0), |ui| {
            ui.add(Label::title("Front panel").style(Type::TITLE.sized(36.0)));
        });
        self.display(ui, area(RIGHT - 230.0, 78.0, 230.0, 74.0));
        let step = vec2((RIGHT - LEFT) / 12.0, 44.0);
        let mut held = None;
        for (i, (n, name)) in BUTTONS.into_iter().enumerate() {
            let place = Rect::from_min_size(
                pos2(LEFT, 170.0) + vec2((i % 12) as f32 * step.x, (i / 12) as f32 * step.y),
                vec2(step.x - 6.0, 36.0),
            );
            let button = at(ui, place, |ui| {
                // Twelve to a row need smaller letters than a button has.
                ui.add(
                    Button::new("")
                        .width(place.width())
                        .active(self.held == Some(n)),
                )
            });
            let ink = if self.held == Some(n) {
                SKIN.accent
            } else {
                SKIN.ink
            };
            zerosize_ui::paint_tracked(
                ui.painter(),
                place.center(),
                nih_plug_egui::egui::Align2::CENTER_CENTER,
                name,
                Type::SUBLABEL.sized(10.0),
                ink,
            );
            if button.is_pointer_button_down_on() {
                held = Some(n);
            }
        }
        if held != self.held {
            if let Some(n) = self.held {
                self.shared.send(Control::Button(n, false));
            }
            if let Some(n) = held {
                self.shared.send(Control::Button(n, true));
            }
            self.held = held;
        }
        Self::section(
            ui,
            LEFT,
            318.0,
            "MIDI MENU · KEPT WITH THE INSTRUMENT, NOT THE PRESET",
        );
        self.settings_grid(ui, LEFT, 335.0, 8, PRESET_SETTINGS..SETTINGS.len());
        at(
            ui,
            area(LEFT + 3.0 * 146.0 + 20.0, 680.0, 660.0, 120.0),
            |ui| {
                zerosize_ui::note(
                    ui,
                    "These are the instrument's own buttons. SAVE twice stores the preset in the \
                 plugin's data folder, DUMP twice sends it as SysEx. Hold TEMPO to see \
                     the tempo. COMPARE answers only to changes made with these buttons; on the \
                     other pages use UNDO, or Alt-click a value.",
                );
            },
        );
    }

    /// Four seven-segment characters and the panel's lamps.
    fn display(&self, ui: &mut Ui, rect: Rect) {
        let Some(panel) = &self.panel else { return };
        let painter = ui.painter();
        painter.rect_filled(rect, 4.0, SKIN.well());
        let glyph = vec2(26.0, 42.0);
        for (i, &bits) in panel.digits.iter().enumerate() {
            let o = pos2(rect.left() + 22.0 + 50.0 * i as f32, rect.top() + 10.0);
            let (w, h) = (glyph.x, glyph.y / 2.0);
            // Ends of the segments g, c, b, a, f, e, d: bits 0 to 6.
            let ends = [
                [(0.0, h), (w, h)],
                [(w, h), (w, 2.0 * h)],
                [(w, 0.0), (w, h)],
                [(0.0, 0.0), (w, 0.0)],
                [(0.0, 0.0), (0.0, h)],
                [(0.0, h), (0.0, 2.0 * h)],
                [(0.0, 2.0 * h), (w, 2.0 * h)],
            ];
            for (bit, [a, b]) in ends.into_iter().enumerate() {
                let lit = bits >> bit & 1 != 0;
                let color = if lit { SKIN.accent } else { SKIN.press() };
                let [a, b] = [a, b].map(|(x, y)| o + vec2(x, y));
                let gap = (b - a).normalized() * 2.5;
                painter.line_segment([a + gap, b - gap], Stroke::new(3.5_f32, color));
            }
        }
        for (i, lamp) in panel.leds.iter().enumerate() {
            let c = pos2(rect.left() + 8.0 + 6.9 * i as f32, rect.bottom() - 9.0);
            let on = match lamp {
                Led::Off => 0,
                Led::On => 255,
                Led::Flash => (ui.input(|i| i.time * 4.0) as i64 % 2) as u8 * 255,
            };
            led(painter, c, 2.0, SKIN.accent, on);
        }
    }
}
