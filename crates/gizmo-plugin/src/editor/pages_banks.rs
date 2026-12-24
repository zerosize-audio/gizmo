//! PRESETS: the banks, the presets in one of them, and what can be done with a bank.

use std::path::PathBuf;
use std::sync::Arc;

use nih_plug_egui::egui::{self, Color32, Rect, Stroke, StrokeKind, Ui, pos2};
use zerosize_ui::{Button, Field, Label, Step, Stepper, TableRow, Type, patch_stepper, text};

use super::pages_files::Pick;
use super::{Gui, LEFT, RIGHT, SKIN, area, at};
use crate::banks::{
    self, Bank, Id, Library, NAME_LEN, OWN_PRESETS, PRESET_NAME_LEN, SaveTo, count,
};
use crate::engine::Control;

/// A preset: its bank and its place there, from 0.
type Place = (Id, usize);

const LIST: f32 = 780.0;
const TOP: f32 = 176.0;
const PANEL: f32 = LEFT + LIST + 50.0;
const ROW: f32 = 40.0;
const ROWS: usize = 16;
const BANK_ROWS: usize = 13;
const BANK_ROW: f32 = 48.0;

/// What PRESETS shows.
#[derive(Default)]
pub(super) struct Browser {
    library: Library,
    /// The state of the library this copy is of.
    seen: u64,
    /// The preset that plays, unless its bank was removed.
    here: Option<Place>,
    /// The dump `here` was found for, and where the user took it from.
    dump: Option<Arc<Vec<u8>>>,
    from: Option<Place>,
    /// The bank shown, by its place in the library.
    bank: usize,
    page: usize,
    managing: bool,
    bank_page: usize,
    renaming: Option<String>,
    removing: bool,
    saving: Option<Saving>,
}

/// The form to save the preset to a bank.
struct Saving {
    name: String,
    /// An imported bank, or a new one.
    bank: Option<Id>,
    /// The field has not had the keyboard yet.
    fresh: bool,
}

impl Browser {
    /// Follows the preset that plays and the changes other editors make to the library.
    pub(super) fn sync(
        &mut self,
        store: &crate::files::Store,
        preset: usize,
        dump: Option<&Arc<Vec<u8>>>,
        saved: Option<Place>,
    ) {
        self.from = saved.or(self.from);
        let stale = self.seen != banks::changes();
        if stale {
            let shown = self.library.banks.get(self.bank).map(|b| b.id);
            self.seen = banks::changes();
            self.library = store.library();
            // With its bank gone, the one now in its place is shown.
            match shown.and_then(|id| self.library.position(id)) {
                Some(i) => self.bank = i,
                None => (self.bank, self.page) = (self.bank.min(self.last()), 0),
            }
        }
        let same = match (dump, &self.dump) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        let here = match dump {
            None => Some((Id::Own((preset / OWN_PRESETS) as u8), preset % OWN_PRESETS)),
            Some(_) if same && !stale => self.here,
            Some(d) => self.library.find(d, self.from),
        };
        self.dump = dump.cloned();
        if here != self.here {
            self.here = here;
            if let Some(here) = here {
                self.show(here);
            }
        }
    }

    fn last(&self) -> usize {
        self.library.banks.len().saturating_sub(1)
    }

    /// Turns the list to a preset.
    fn show(&mut self, (id, i): Place) {
        if let Some(bank) = self.library.position(id) {
            self.choose(bank);
            self.page = i / (2 * ROWS);
        }
    }

    fn choose(&mut self, bank: usize) {
        if bank != self.bank {
            (self.bank, self.page) = (bank, 0);
        }
        self.renaming = None;
        self.removing = false;
    }

    /// The bank to offer for saving: the one the preset is from, the one shown, or the last.
    fn save_bank(&self) -> Option<Id> {
        let imported =
            |id: &Id| matches!(id, Id::Imported(_)) && self.library.position(*id).is_some();
        let shown = self.library.banks.get(self.bank).map(|b| b.id);
        let last = self.library.banks.iter().rev().map(|b| b.id).find(imported);
        let here = self.here.map(|h| h.0);
        here.filter(imported).or(shown.filter(imported)).or(last)
    }

    /// The names of the bank and the number of the preset that plays.
    pub(super) fn label(&self) -> (String, String) {
        let Some((id, i)) = self.here else {
            return ("NOT IN A BANK".into(), "--".into());
        };
        let bank = self.library.position(id);
        let name = match (bank, id) {
            (Some(b), _) => self.library.banks[b].name.to_uppercase(),
            (None, Id::Own(n)) => format!("FIZMO {}", n + 1),
            (None, Id::Imported(_)) => String::new(),
        };
        (name, format!("{:02}", number(id, i)))
    }
}

/// The number of a preset as the instrument or the list counts.
fn number(id: Id, i: usize) -> usize {
    match id {
        Id::Own(n) => usize::from(n) * OWN_PRESETS + i + 1,
        Id::Imported(_) => i + 1,
    }
}

const fn source(id: Id) -> &'static str {
    match id {
        Id::Own(_) => "INSTRUMENT",
        Id::Imported(_) => "YOURS",
    }
}

impl Gui {
    /// Plays a preset of the library.
    fn load_preset(&mut self, (id, i): Place) {
        if !self.ready() {
            return;
        }
        match id {
            Id::Own(n) => self.choose_preset(usize::from(n) * OWN_PRESETS + i),
            Id::Imported(_) => {
                let library = &self.browser.library;
                let bank = library.position(id).map(|b| &library.banks[b]);
                if let Some(dump) = bank.and_then(|b| b.dumps.get(i)) {
                    self.shared.send(Control::Load(Arc::clone(&dump.bytes)));
                    self.browser.from = Some((id, i));
                    self.undo.clear();
                    self.dry = None;
                }
            }
        }
    }

    /// The number with its arrows, which go through all banks.
    pub(super) fn preset_stepper(&mut self, ui: &mut Ui, x: f32, y: f32) {
        let (bank, number) = self.browser.label();
        at(ui, area(x + 40.0, y, 420.0, 20.0), |ui| {
            ui.add(Label::caption(&format!("{bank} · PRESET")));
        });
        let step = at(ui, area(x, y + 20.0, 460.0, 150.0), |ui| {
            patch_stepper(ui, &number, 128.0)
        });
        let by = match step {
            Some(Step::Next) => 1,
            Some(Step::Prev) => -1,
            None => return,
        };
        if let Some(place) = self.browser.library.step(self.browser.here, by) {
            self.load_preset(place);
        }
    }

    pub(super) fn import_presets(&mut self, picked: &[PathBuf]) {
        let store = &self.shared.store;
        let report = store.import_banks(picked);
        self.browser.seen = banks::changes();
        self.browser.library = store.library();
        if let Some(place) = report.show {
            self.browser.managing = false;
            self.browser.show(place);
            self.page = super::Page::Presets;
        }
        // One preset is taken to be heard, a bank to choose from.
        if let Some(place) = report.single() {
            self.load_preset(place);
        }
        self.say(report.summary());
    }

    fn change_banks(&mut self, done: String, result: Result<(), String>) {
        self.say(result.err().unwrap_or(done));
        self.browser.renaming = None;
        self.browser.removing = false;
    }

    pub(super) fn presets(&mut self, ui: &mut Ui) {
        self.bank_bar(ui);
        ui.painter().vline(
            LEFT + LIST + 25.0,
            egui::Rangef::new(92.0, 816.0),
            Stroke::new(1.0_f32, SKIN.line()),
        );
        if self.browser.managing {
            self.bank_list(ui);
            self.bank_panel(ui);
        } else {
            self.preset_list(ui);
            self.preset_panel(ui);
        }
        self.message_line(ui, 832.0);
    }

    /// The bank shown, MANAGE and IMPORT.
    fn bank_bar(&mut self, ui: &mut Ui) {
        let b = &mut self.browser;
        let managing = b.managing;
        let mut import = false;
        at(ui, area(LEFT + LIST - 336.0, 92.0, 336.0, 40.0), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                let label = if managing { "DONE" } else { "MANAGE" };
                let manage = Button::new(label).strong(managing).width(160.0);
                if ui.add(manage).clicked() {
                    b.managing = !managing;
                    b.bank_page = b.bank / BANK_ROWS;
                    b.renaming = None;
                    b.removing = false;
                }
                import = ui.add(Button::new("IMPORT .SYX").width(160.0)).clicked();
            });
        });
        if managing || b.library.banks.is_empty() {
            at(ui, area(LEFT, 84.0, 400.0, 60.0), |ui| {
                ui.add(Label::title("Banks").style(Type::TITLE.sized(36.0)));
            });
        } else {
            let names = |v: i32| {
                let bank = usize::try_from(v).ok().and_then(|v| b.library.banks.get(v));
                bank.map_or_else(String::new, |b| b.name.to_uppercase())
            };
            let mut v = b.bank as i32;
            at(ui, area(LEFT, 92.0, 420.0, 40.0), |ui| {
                ui.add(
                    Stepper::new(&mut v, 0..=b.last() as i32)
                        .caption("BANK")
                        .format(&names)
                        .fit_value(true)
                        .list(14)
                        .id_salt("bank"),
                )
            });
            let v = usize::try_from(v).unwrap_or(0);
            if v != b.bank {
                b.choose(v);
            }
        }
        if import {
            self.ask(Pick::Import);
        }
    }

    fn preset_list(&mut self, ui: &mut Ui) {
        let b = &mut self.browser;
        let Some(bank) = b.library.banks.get(b.bank) else {
            at(ui, area(LEFT, TOP, LIST, 80.0), |ui| {
                zerosize_ui::note(
                    ui,
                    "No banks. IMPORT .SYX adds them, and MANAGE brings the Fizmo's own back.",
                );
            });
            return;
        };
        let pages = bank.len().div_ceil(2 * ROWS);
        b.page = b.page.min(pages.saturating_sub(1));
        if pages > 1 {
            turn(ui, &mut b.page, pages);
        }
        let columns = [("", 10.0), ("NAME", 60.0)];
        let width = LIST / 2.0;
        let mut clicked = None;
        for (row, i) in (b.page * 2 * ROWS..bank.len()).take(2 * ROWS).enumerate() {
            let name = match bank.id {
                Id::Own(n) => {
                    let name = self.names.get(usize::from(n) * OWN_PRESETS + i);
                    name.map_or("", |n| n.trim())
                }
                Id::Imported(_) => &bank.dumps[i].name,
            };
            let place = area(
                LEFT + (row / ROWS) as f32 * width,
                TOP + (row % ROWS) as f32 * ROW,
                width - 20.0,
                ROW,
            );
            let index = format!("{:02}", number(bank.id, i));
            let hit = at(ui, place, |ui| {
                ui.push_id((bank.id, i), |ui| {
                    TableRow::new(&index, &[name], &columns)
                        .height(ROW)
                        .style(Type::VALUE_SM)
                        .selected(b.here == Some((bank.id, i)))
                        .show(ui)
                })
                .inner
            });
            if hit.clicked {
                clicked = Some((bank.id, i));
            }
        }
        if let Some(place) = clicked {
            self.load_preset(place);
        }
    }

    /// The preset that plays.
    fn preset_panel(&mut self, ui: &mut Ui) {
        self.preset_stepper(ui, PANEL - 12.0, 92.0);
        let name = self.patch.name.trim().to_owned();
        let changes = self.patch.changes_from(&self.reference).len();
        at(ui, area(PANEL, 290.0, RIGHT - PANEL, 80.0), |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.add(Label::title(&name).style(Type::TITLE.sized(26.0)));
            ui.add(Label::caption(&changed(changes)));
        });
        if self.browser.saving.is_some() {
            return self.save_form(ui);
        }
        let width = (RIGHT - PANEL - 16.0) / 2.0;
        let (mut revert, mut export) = (false, false);
        at(ui, area(PANEL, 390.0, RIGHT - PANEL, 40.0), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                revert = ui.add(Button::new("REVERT").width(width)).clicked();
                export = ui.add(Button::new("EXPORT .SYX").width(width)).clicked();
            });
        });
        if revert && changes > 0 {
            self.replace(self.reference.clone());
        }
        if export {
            self.ask(Pick::Export);
        }
        let save = Button::new("SAVE TO BANK").width(RIGHT - PANEL);
        if at(ui, area(PANEL, 444.0, RIGHT - PANEL, 40.0), |ui| {
            ui.add(save)
        })
        .clicked()
            && self.ready()
        {
            self.browser.saving = Some(Saving {
                name,
                bank: self.browser.save_bank(),
                fresh: true,
            });
        }
        at(ui, area(PANEL, 660.0, RIGHT - PANEL, 150.0), |ui| {
            let note = format!(
                "A click loads a preset. SAVE TO BANK keeps it with your edits in a bank here, \
                 EXPORT writes it to a file. SAVE on the PANEL page stores it in the instrument \
                 as preset {:02}.",
                self.patch.preset + 1,
            );
            zerosize_ui::note(ui, &note);
        });
    }

    /// Asks for the name and the bank to save the preset under. Escape cancels.
    fn save_form(&mut self, ui: &mut Ui) {
        let width = RIGHT - PANEL;
        let half = (width - 16.0) / 2.0;
        let b = &mut self.browser;
        let Some(form) = &mut b.saving else { return };
        at(ui, area(PANEL, 380.0, width, 20.0), |ui| {
            ui.add(Label::caption("SAVE AS"));
        });
        let field = at(ui, area(PANEL, 402.0, width, 40.0), |ui| {
            ui.add(
                Field::editable(&mut form.name)
                    .font(text::sans(22.0))
                    .hint("NAME")
                    .char_limit(PRESET_NAME_LEN)
                    .width(width),
            )
        });
        if std::mem::take(&mut form.fresh) {
            field.request_focus();
        }
        // What the instrument's display and dumps can hold.
        form.name.retain(|c| c == ' ' || c.is_ascii_graphic());

        // The imported banks, then a new one.
        let banks: Vec<&Bank> = b
            .library
            .banks
            .iter()
            .filter(|b| !b.dumps.is_empty())
            .collect();
        let last = banks.len();
        let chosen = banks.iter().position(|b| Some(b.id) == form.bank);
        let mut v = chosen.unwrap_or(last) as i32;
        let names = |v: i32| {
            let bank = usize::try_from(v).ok().and_then(|v| banks.get(v));
            bank.map_or_else(|| "NEW BANK".to_owned(), |b| b.name.to_uppercase())
        };
        at(ui, area(PANEL, 456.0, width, 40.0), |ui| {
            ui.add(
                Stepper::new(&mut v, 0..=last as i32)
                    .caption("BANK")
                    .format(&names)
                    .fit_value(true)
                    .list(10)
                    .id_salt("save bank"),
            )
        });
        form.bank = usize::try_from(v)
            .ok()
            .and_then(|v| banks.get(v))
            .map(|b| b.id);

        // The preset it was made from can be replaced.
        let over = b
            .here
            .filter(|h| Some(h.0) == form.bank)
            .and_then(|(id, i)| {
                let bank = banks.iter().find(|b| b.id == id)?;
                Some((id, i, bank.dumps.get(i)?))
            });
        let mut to = None;
        let mut close = ui.input(|i| i.key_pressed(egui::Key::Escape));
        at(ui, area(PANEL, 510.0, width, 42.0), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                let label = if form.bank.is_some() {
                    "ADD TO BANK"
                } else {
                    "SAVE"
                };
                if ui
                    .add(Button::new(label).strong(true).width(half))
                    .clicked()
                {
                    to = Some(form.bank.map_or(SaveTo::NewBank, SaveTo::EndOf));
                }
                close |= ui.add(Button::new("CANCEL").width(half)).clicked();
            });
        });
        if let Some((id, i, dump)) = over {
            let label = format!("REPLACE {:02}", i + 1);
            let replace = Button::new(&label).width(width);
            if at(ui, area(PANEL, 564.0, width, 42.0), |ui| ui.add(replace)).clicked() {
                to = Some(SaveTo::Over(id, i, Arc::clone(&dump.bytes)));
            }
        }
        if let Some(to) = to {
            let name = form.name.trim();
            let name = if name.is_empty() {
                self.patch.name.trim()
            } else {
                name
            };
            self.shared.send(Control::SaveTo(to, name.to_owned()));
            close = true;
        }
        if close {
            b.saving = None;
        }
    }

    fn bank_list(&mut self, ui: &mut Ui) {
        let b = &mut self.browser;
        let pages = b.library.banks.len().div_ceil(BANK_ROWS).max(1);
        b.bank_page = b.bank_page.min(pages - 1);
        if pages > 1 {
            turn(ui, &mut b.bank_page, pages);
        }
        let columns = [("", 10.0), ("NAME", 60.0), ("", 400.0), ("", 540.0)];
        let playing = b.here.map(|h| h.0);
        let total = b.library.banks.len();
        let (mut chosen, mut open, mut moved) = (None, false, None);
        let first = b.bank_page * BANK_ROWS;
        let shown = b.library.banks.iter().enumerate().skip(first);
        for (row, (i, bank)) in shown.take(BANK_ROWS).enumerate() {
            let place = area(LEFT, TOP + row as f32 * BANK_ROW, LIST - 20.0, BANK_ROW);
            let size = count(bank.len(), "PRESET");
            let index = format!("{:02}", i + 1);
            let event = at(ui, place, |ui| {
                ui.push_id(bank.id, |ui| {
                    TableRow::new(&index, &[&bank.name, &size, source(bank.id)], &columns)
                        .height(BANK_ROW)
                        .small_from(1)
                        .selected(i == b.bank)
                        .marked(playing == Some(bank.id))
                        .reorder(i > 0, i + 1 < total)
                        .show(ui)
                })
                .inner
            });
            if let Some(d) = event.moved {
                moved = Some((bank.id, d < 0));
            } else if event.clicked || event.double_clicked {
                chosen = Some(i);
                open |= event.double_clicked;
            }
        }
        if let Some(i) = chosen {
            if i != b.bank {
                b.choose(i);
            }
            b.managing = !open;
        }
        if let Some((id, up)) = moved {
            let result = self.shared.store.move_bank(id, up);
            self.change_banks(String::new(), result);
        }
    }

    /// What can be done with the bank selected in the list.
    fn bank_panel(&mut self, ui: &mut Ui) {
        let width = RIGHT - PANEL;
        let half = (width - 16.0) / 2.0;
        let total = self.browser.library.banks.len();
        if let Some(bank) = self.browser.library.banks.get(self.browser.bank).cloned() {
            let id = bank.id;
            at(ui, area(PANEL, 96.0, width, 20.0), |ui| {
                let place = format!("BANK {} OF {total}", self.browser.bank + 1);
                ui.add(Label::caption(&place));
            });
            let name = at(ui, area(PANEL, 124.0, width, 40.0), |ui| {
                let Some(typed) = &mut self.browser.renaming else {
                    ui.add(Label::title(&bank.name).style(Type::TITLE.sized(26.0)));
                    return None;
                };
                let field = ui.add(
                    Field::editable(typed)
                        .font(text::sans(22.0))
                        .hint(&bank.name)
                        .char_limit(NAME_LEN)
                        .width(width),
                );
                if !field.has_focus() && !field.lost_focus() {
                    field.request_focus();
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    self.browser.renaming = None;
                } else if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    return self.browser.renaming.take();
                }
                None
            });
            at(ui, area(PANEL, 172.0, width, 20.0), |ui| {
                let size = count(bank.len(), "PRESET");
                ui.add(Label::caption(&format!("{size} · {}", source(id))));
            });
            let name = name.or_else(|| {
                if self.browser.removing {
                    self.confirm_removal(ui, &bank);
                    return None;
                }
                self.bank_buttons(ui, &bank, half)
            });
            if let Some(name) = name {
                let result = self.shared.store.rename_bank(id, &name);
                self.change_banks(String::new(), result);
            }
        }
        if self.browser.library.hides_own() && !self.browser.removing {
            let restore = Button::new("RESTORE FIZMO BANKS").width(width);
            if at(ui, area(PANEL, 370.0, width, 40.0), |ui| ui.add(restore)).clicked() {
                let result = self.shared.store.restore_own_banks();
                self.change_banks("FIZMO BANKS RESTORED".into(), result);
            }
        }
        at(ui, area(PANEL, 640.0, width, 170.0), |ui| {
            zerosize_ui::note(
                ui,
                "Your banks are kept on this computer and are there in every project. \
                 Removing one changes no sound that plays or is saved in a project. A Fizmo \
                 takes the presets of a file one after another without storing them.",
            );
        });
    }

    /// OPEN, RENAME, EXPORT and REMOVE; gives the name typed when it is to be saved.
    fn bank_buttons(&mut self, ui: &mut Ui, bank: &Bank, width: f32) -> Option<String> {
        let mut button = |x: usize, y: usize, label: &str, strong: bool| {
            let x = PANEL + x as f32 * (width + 16.0);
            at(ui, area(x, 214.0 + y as f32 * 54.0, width, 42.0), |ui| {
                ui.add(Button::new(label).strong(strong).width(width))
                    .clicked()
            })
        };
        let editing = self.browser.renaming.is_some();
        if button(0, 0, "OPEN", !editing) {
            self.browser.managing = false;
            self.browser.renaming = None;
        }
        let rename = if editing { "SAVE NAME" } else { "RENAME" };
        let mut name = None;
        if button(1, 0, rename, editing) {
            name = self.browser.renaming.take();
            if !editing {
                self.browser.renaming = Some(bank.name.clone());
            }
        }
        if button(0, 1, "EXPORT .SYX", false) {
            self.ask(Pick::ExportBank(bank.id));
        }
        if button(1, 1, "REMOVE", false) {
            self.browser.renaming = None;
            self.browser.removing = true;
        }
        name
    }

    /// Asks before a bank goes, in place of its buttons. Escape cancels.
    fn confirm_removal(&mut self, ui: &mut Ui, bank: &Bank) {
        let own = matches!(bank.id, Id::Own(_));
        let (question, note, label) = if own {
            (
                "Take this bank off the list?".to_owned(),
                "RESTORE FIZMO BANKS puts it back.",
                "REMOVE BANK",
            )
        } else {
            let presets = count(bank.len(), "PRESET").to_lowercase();
            (
                format!("Delete this bank and its {presets}?"),
                "This cannot be undone.",
                "DELETE BANK",
            )
        };
        // The instrument's come back, so only deleting is drawn as a danger.
        let color: Color32 = if own { SKIN.ink } else { SKIN.danger };
        let frame = area(PANEL, 208.0, RIGHT - PANEL, 142.0);
        ui.painter()
            .rect_stroke(frame, 3.0, Stroke::new(1.0_f32, color), StrokeKind::Inside);
        let inner = frame.shrink(14.0);
        let width = (inner.width() - 12.0) / 2.0;
        let (mut confirmed, mut cancelled) = (false, false);
        at(ui, inner, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            zerosize_ui::body(ui, &question);
            ui.add(Label::caption(&note.to_uppercase()));
            let row = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 40.0), inner.max);
            at(ui, row, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    confirmed = ui.add(Button::new(label).width(width)).clicked();
                    let cancel = Button::new("CANCEL").strong(true).width(width);
                    cancelled = ui.add(cancel).clicked();
                });
            });
        });
        if confirmed {
            let done = if own { "REMOVED" } else { "DELETED" };
            let result = self.shared.store.remove_bank(bank.id);
            self.change_banks(format!("{done} {}", bank.name), result);
        } else if cancelled || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.browser.removing = false;
        }
    }

    /// Writes a bank to the file chosen for it.
    pub(super) fn export_bank(&self, id: Id, path: PathBuf) -> Result<(), String> {
        let library = &self.browser.library;
        match id {
            Id::Own(n) => self.shared.send(Control::ExportBank(n, path)),
            Id::Imported(_) => {
                let bank = library.position(id).ok_or("The bank is gone")?;
                std::fs::write(&path, banks::syx(&library.banks[bank].dumps))
                    .map_err(|e| format!("Cannot write the file: {e}"))?;
                self.say(format!("Saved {}", path.display()));
            }
        }
        Ok(())
    }

    /// The name of a bank, for its file.
    pub(super) fn bank_name(&self, id: Id) -> &str {
        let library = &self.browser.library;
        let bank = library.position(id);
        bank.map_or("Bank", |b| &library.banks[b].name)
    }
}

/// How far the edited preset is from the one loaded.
pub(super) fn changed(values: usize) -> String {
    match values {
        0 => "AS LOADED".to_owned(),
        n => format!("{} CHANGED", count(n, "VALUE")),
    }
}

/// Arrows to turn the pages of a list.
fn turn(ui: &mut Ui, page: &mut usize, pages: usize) {
    let mut v = *page as i32 + 1;
    let of = |v: i32| format!("{v} OF {pages}");
    let read = |t: &str| t.trim().parse().ok();
    at(ui, area(LEFT + LIST - 220.0, 140.0, 200.0, 30.0), |ui| {
        let stepper = Stepper::new(&mut v, 1..=pages as i32).caption("PAGE");
        ui.add(stepper.format(&of).parse(&read).id_salt("page"))
    });
    *page = usize::try_from(v - 1).unwrap_or(0);
}
