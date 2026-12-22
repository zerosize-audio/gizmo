//! Settings that only the front panel can change: effect, reverb, tempo,
//! arpeggiator and the MIDI Edit menu.
//!
//! None of these is reachable by NRPN, so [`Machine::set`] works the panel the
//! way a player would. It opens the setting's menu with its button, then steps
//! with -/No and +/Yes until the firmware's own copy of the value matches.
//! Addresses were found by pressing the buttons and watching which byte moved
//! with the display.

use crate::machine::Machine;
use crate::panel::Led;

const NO: u8 = 0x0E;
const YES: u8 = 0x0D;
const TEMPO_BUTTON: u8 = 0x1E;
const ARP_MENU: u8 = 0x21;
const MIDI_MENU: u8 = 0x08;
/// The arpeggiator's Value knob.
const VALUE_KNOB: usize = 14;
const MIX_KNOB: usize = 15;
/// Sample periods a button is held, and left alone after.
const PRESS: usize = 220;
/// Time the display needs to follow a button.
const SETTLE: usize = 2200;

/// How the firmware stores a setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Store {
    /// Unsigned byte, shifted so that the first choice reads as `min`.
    Byte(usize),
    /// Byte whose 0xFF stands for the choice below zero.
    OrOff(usize),
    /// Big-endian word.
    Word(usize),
    /// 256ths, shown as a percentage.
    Percent(usize),
    /// Signed 256ths of a semitone, shown in cents.
    Cents(usize),
    /// Zero means on.
    Inverted(usize),
    /// Bit 7 of a byte shared with something else.
    TopBit(usize),
    /// Panel LED.
    Lit(usize),
    /// The insert effect's mix: a word that belongs to the preset, or another
    /// one while a variation replaces the preset's own effect settings.
    Mix,
}

/// The edited preset's record and the fields the firmware fills in late. A
/// choice made on the panel arrives there after 220 to 270 ms, and is dropped
/// if another button is pressed first.
const EFFECT_CODE: usize = 0xDA20 + 0x14A;
const VARIATION_KEPT: usize = 0xDA20 + 0x14C;
const REVERB_KEPT: usize = 0xDA20 + 0x14D;
const PRESET_MIX: usize = 0xDA20 + 0x88;
const VARIATION_MIX: usize = 0xDA20 + 0x124;
/// Longest wait for a choice to be taken over, and how often to look.
const TAKEN: usize = 26_000;
const LOOK: usize = 441;

const EFFECT_SHOWN: Store = Store::Byte(0x6F17);
const VARIATION_SHOWN: Store = Store::OrOff(0x6F19);
const REVERB_SHOWN: Store = Store::OrOff(0x6F1B);

/// Algorithm and program that the preset stores for each insert effect.
const EFFECT_CODES: [u16; 41] = [
    0x1205, 0x0102, 0x0104, 0x0105, 0x0106, 0x0107, 0x0108, 0x0109, 0x010A, 0x0401, 0x0402, 0x1E0C,
    0x1E0D, 0x1E0E, 0x1E04, 0x1E05, 0x1E06, 0x1E08, 0x1E07, 0x1E00, 0x1E02, 0x1E03, 0x1E01, 0x0300,
    0x1E09, 0x1E0A, 0x1E0B, 0x0E00, 0x1304, 0x1301, 0x1600, 0x1302, 0x1303, 0x1000, 0x0F00, 0x1103,
    0x1101, 0x1102, 0x0A02, 0x1100, 0x1700,
];

/// How the panel reaches a setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    /// Button that opens it, then -/+.
    Direct(u8),
    /// Button that opens it, then its own pair of step buttons (down, up).
    Steps(u8, u8, u8),
    /// Menu button, pressed until the display shows this name.
    Menu(u8, &'static str),
    /// Button that toggles it.
    Toggle(u8),
    /// Button that points the Mix knob at an effect.
    Mix(u8),
}

/// One panel setting.
#[derive(Clone, Copy, Debug)]
pub struct Setting {
    pub name: &'static str,
    pub min: i16,
    pub max: i16,
    /// Names of the choices starting at `min`, empty for plain numbers.
    pub labels: &'static [&'static str],
    store: Store,
    /// Stored value of the choice `min`, for [`Store::Byte`].
    base: i16,
    reach: Reach,
}

const fn setting(
    name: &'static str,
    (min, max): (i16, i16),
    labels: &'static [&'static str],
    (store, base): (Store, i16),
    reach: Reach,
) -> Setting {
    Setting {
        name,
        min,
        max,
        labels,
        store,
        base,
        reach,
    }
}
const fn arp(
    name: &'static str,
    shown: &'static str,
    max: i16,
    labels: &'static [&'static str],
    store: Store,
) -> Setting {
    let min = if matches!(store, Store::OrOff(_)) {
        -1
    } else {
        0
    };
    setting(
        name,
        (min, max),
        labels,
        (store, 0),
        Reach::Menu(ARP_MENU, shown),
    )
}
const fn midi(
    name: &'static str,
    shown: &'static str,
    range: (i16, i16),
    labels: &'static [&'static str],
    store: (Store, i16),
) -> Setting {
    setting(name, range, labels, store, Reach::Menu(MIDI_MENU, shown))
}

const SWITCH: &[&str] = &["Off", "On"];
/// Insert effects, in the firmware's order.
pub const EFFECTS: [&str; 41] = [
    "Parametric EQ",
    "Hall Reverb",
    "Large Room",
    "Small Room",
    "Large Plate",
    "Small Plate",
    "Non Linear 1",
    "Non Linear 2",
    "Gated Reverb",
    "Stereo Chorus",
    "8 Voice Chorus",
    "Reverb > Chorus",
    "Reverb > Flanger",
    "Reverb > Phaser",
    "Chorus > Reverb",
    "Flanger > Reverb",
    "Phaser > Reverb",
    "EQ > Reverb",
    "Spinner > Reverb",
    "DDL > Chorus",
    "DDL > Flanger",
    "DDL > Phaser",
    "DDL > EQ",
    "Multi-tap DDL",
    "Dist > Chorus",
    "Dist > Flanger",
    "Dist > Phaser",
    "Dist > Autowah",
    "ResVCF > DDL",
    "Dist > VCF > DDL",
    "Pitch Detune",
    "Chatter Box",
    "Formant Morph",
    "Rotary Speaker",
    "Tunable Speaker",
    "Guitar Amp",
    "Dist > DDL > Trem",
    "Comp > DDL > Trem",
    "EQ > Comp > Gate",
    "EQ Chorus DDL",
    "Vocoder",
];
const NOTE_VALUES: &[&str] = &[
    "1/1", "1/2", "1/4", "1/8", "1/16", "1/32", "1/32T", "1/16T", "1/8T", "1/4T", "1/2T", "1/1T",
];
const PEDALS: &[&str] = &[
    "Off",
    "Sustain",
    "Sostenuto",
    "SYS1",
    "SYS2",
    "SYS3",
    "SYS4",
    "Arp On",
    "Arp Keys",
    "Tap",
    "Next",
    "Previous",
];

pub const EFFECT: usize = 0;
pub const VARIATION: usize = 1;
pub const REVERB: usize = 2;
pub const FX_MIX: usize = 3;
pub const REVERB_MIX: usize = 4;
pub const TEMPO: usize = 5;
/// Highest variation of each insert effect, counting from 0.
pub const VARIATIONS: [i16; 41] = [
    5, 8, 6, 8, 5, 5, 4, 6, 4, 7, 6, 4, 6, 3, 5, 5, 6, 5, 5, 6, 6, 6, 4, 9, 7, 4, 4, 12, 5, 6, 7,
    11, 7, 6, 4, 4, 9, 4, 4, 6, 5,
];
/// Settings that belong to a preset and so to a saved project.
pub const PRESET_SETTINGS: usize = 24;
/// MIDI channel the instrument plays presets on, less one.
pub const BASE_CHANNEL: usize = PRESET_SETTINGS;

/// Every panel-only setting. The first [`PRESET_SETTINGS`] belong to the
/// preset, the rest are the instrument-wide MIDI Edit menu.
pub const SETTINGS: [Setting; 43] = [
    setting(
        "Insert Effect",
        (0, 40),
        &EFFECTS,
        (EFFECT_SHOWN, 0),
        Reach::Direct(0x04),
    ),
    setting(
        "Variation",
        (-1, 12),
        &[],
        (VARIATION_SHOWN, 0),
        Reach::Steps(0x04, 0x16, 0x1D),
    ),
    setting(
        "Reverb",
        (-1, 7),
        &[],
        (REVERB_SHOWN, 0),
        Reach::Steps(0x01, 0x16, 0x1D),
    ),
    setting(
        "Effect Mix",
        (0, 127),
        &[],
        (Store::Mix, 0),
        Reach::Mix(0x04),
    ),
    setting(
        "Reverb Mix",
        (0, 127),
        &[],
        (Store::Word(0xDAC4), 0),
        Reach::Mix(0x01),
    ),
    setting(
        "Tempo",
        (25, 320),
        &[],
        (Store::Word(0x1870), 0),
        Reach::Direct(TEMPO_BUTTON),
    ),
    setting(
        "Arpeggiator",
        (0, 1),
        SWITCH,
        (Store::Lit(26), 0),
        Reach::Toggle(0x05),
    ),
    setting(
        "Keyboard",
        (0, 1),
        SWITCH,
        (Store::Lit(24), 0),
        Reach::Toggle(0x06),
    ),
    setting(
        "Range",
        (0, 4),
        &["0 oct", "1 oct", "2 oct", "3 oct", "4 oct"],
        (Store::Byte(0x1885), 0),
        Reach::Direct(0x03),
    ),
    arp("Pattern", "Pr5t", 117, &[], Store::OrOff(0x1883)),
    arp("Resolution", "nrE5", 11, NOTE_VALUES, Store::Byte(0x1884)),
    arp("Duration", "nPur", 99, &[], Store::Percent(0x93F3)),
    arp("Feel", "FEEL", 59, &[], Store::OrOff(0x93FB)),
    arp("Minor 3rds", "-3rP", 1, SWITCH, Store::Byte(0x93DB)),
    arp("Major 3rds", "3rP ", 1, SWITCH, Store::Byte(0x93DC)),
    arp("4ths", "4th ", 1, SWITCH, Store::Byte(0x93DD)),
    arp("5ths", "5th ", 1, SWITCH, Store::Byte(0x93DE)),
    arp("Octaves", "0ct ", 1, SWITCH, Store::Byte(0x93DF)),
    arp("Low Note", "Lo n", 127, &[], Store::Byte(0x93E4)),
    arp("High Note", "Hi n", 127, &[], Store::Byte(0x93E5)),
    arp("Touch", "tch ", 1, SWITCH, Store::Inverted(0x93F2)),
    arp("Center Range", "CEnt", 1, SWITCH, Store::Byte(0x93F0)),
    arp("Note Limit", "ntLt", 99, &[], Store::Byte(0x93F5)),
    arp("Held Notes", "HELP", 1, SWITCH, Store::Byte(0x93D1)),
    midi(
        "Base Channel",
        "bChn",
        (1, 16),
        &[],
        (Store::Byte(0x78EC), 0),
    ),
    midi("SysEx ID", "  iP", (0, 127), &[], (Store::Byte(0x78DA), 0)),
    midi("Touch Curve", " tch", (1, 6), &[], (Store::Byte(0x78DE), 0)),
    midi(
        "Foot Switch 1",
        "Ft 1",
        (0, 11),
        PEDALS,
        (Store::Byte(0x78E1), 0),
    ),
    midi(
        "Foot Switch 2",
        "Ft 2",
        (0, 11),
        PEDALS,
        (Store::Byte(0x78E2), 0),
    ),
    midi("Pitch Bend", "bEnP", (0, 12), &[], (Store::Byte(0x78C9), 0)),
    midi(
        "Held Bend",
        "PhLP",
        (0, 1),
        SWITCH,
        (Store::Byte(0x78DC), 1),
    ),
    midi("Tuning", "tunE", (-50, 49), &[], (Store::Cents(0x78CB), 0)),
    midi(
        "Keyboard Out",
        " brP",
        (0, 2),
        &["Local", "Both", "MIDI"],
        (Store::Byte(0x78EB), 0),
    ),
    midi("SYS1", "5Y51", (0, 119), &[], (Store::Byte(0x78D5), 0)),
    midi("SYS2", "5Y52", (0, 119), &[], (Store::Byte(0x78D6), 0)),
    midi("SYS3", "5Y53", (0, 119), &[], (Store::Byte(0x78D7), 0)),
    midi("SYS4", "5Y54", (0, 119), &[], (Store::Byte(0x78D8), 0)),
    midi(
        "Send NRPN",
        "nrPn",
        (0, 1),
        SWITCH,
        (Store::TopBit(0x78D9), 0),
    ),
    midi(
        "Arp MIDI Out",
        "Aout",
        (0, 2),
        &["Local", "Both", "MIDI"],
        (Store::Byte(0x78ED), 0),
    ),
    midi(
        "Arp Bypass",
        "bPA5",
        (0, 4),
        &["Off", "On", "Preset", "Panel", "Arp"],
        (Store::Byte(0x78EE), 0),
    ),
    midi(
        "Tempo Source",
        "AtP0",
        (0, 1),
        &["Preset", "Panel"],
        (Store::Byte(0x78EF), 0),
    ),
    midi("Dump Delay", "PLAY", (0, 3), &[], (Store::Byte(0x78CD), 0)),
    midi(
        "Line Input",
        "LnIn",
        (0, 1),
        SWITCH,
        (Store::Byte(0x78D1), 0),
    ),
];

impl Setting {
    /// The value as text.
    #[must_use]
    pub fn text(&self, value: i16) -> String {
        usize::try_from(value - self.min)
            .ok()
            .and_then(|i| self.labels.get(i))
            .map_or_else(
                || {
                    if value < 0 && self.min == -1 {
                        "Preset".into()
                    } else {
                        value.to_string()
                    }
                },
                |&s| s.into(),
            )
    }
}

type Advance<'a> = dyn FnMut(&mut Machine, usize) + 'a;

fn press(m: &mut Machine, advance: &mut Advance, button: u8, rest: usize) {
    m.button(button, true);
    advance(m, PRESS);
    m.button(button, false);
    advance(m, rest);
}

impl Machine {
    /// Current value of a panel setting, as the edited preset has it.
    #[must_use]
    pub fn setting(&self, s: &Setting) -> i16 {
        let ram = &self.board.ram;
        match s.store {
            EFFECT_SHOWN => {
                let code = u16::from_be_bytes([ram[EFFECT_CODE], ram[EFFECT_CODE + 1]]);
                let known = EFFECT_CODES.iter().position(|&c| c == code);
                known.map_or_else(|| self.shown(s), |i| i as i16)
            }
            VARIATION_SHOWN => i16::from(ram[VARIATION_KEPT] as i8),
            REVERB_SHOWN => i16::from(ram[REVERB_KEPT] as i8),
            _ => self.shown(s),
        }
    }

    /// The value as the panel's menus have it, which may be ahead.
    fn shown(&self, s: &Setting) -> i16 {
        let ram = &self.board.ram;
        match s.store {
            Store::Mix => {
                let own = ram[VARIATION_KEPT] == 0xFF;
                let at = if own { PRESET_MIX } else { VARIATION_MIX };
                i16::from_be_bytes([ram[at], ram[at + 1]])
            }
            Store::Byte(a) => i16::from(ram[a]) - s.base + s.min,
            Store::OrOff(a) => i16::from(ram[a] as i8),
            Store::Word(a) => i16::from_be_bytes([ram[a], ram[a + 1]]),
            Store::Percent(a) => (u16::from(ram[a]) * 25 / 64) as i16,
            Store::Cents(a) => (f32::from(ram[a] as i8) * 100.0 / 256.0).round() as i16,
            Store::Inverted(a) => i16::from(ram[a] == 0),
            Store::TopBit(a) => i16::from(ram[a] >> 7),
            Store::Lit(n) => i16::from(self.panel.leds[n] != Led::Off),
        }
    }

    /// Works the panel until a setting reads `value`, running the instrument
    /// through `advance`. Returns whether it got there.
    pub fn set(&mut self, s: &Setting, value: i16, advance: &mut Advance) -> bool {
        let value = value.clamp(s.min, s.max);
        if self.setting(s) == value {
            return true;
        }
        let (down, up) = match s.reach {
            Reach::Toggle(b) => {
                press(self, advance, b, SETTLE);
                return self.setting(s) == value;
            }
            Reach::Mix(b) => {
                press(self, advance, b, SETTLE);
                // A knob that has not moved says nothing, so move it twice.
                for v in [value ^ 64, value] {
                    self.knob(MIX_KNOB, (v * 8 + 4) as u16);
                    advance(self, SETTLE);
                }
                return self.setting(s) == value;
            }
            Reach::Direct(TEMPO_BUTTON) => {
                // Holding Tempo turns the Value knob into a tempo dial.
                self.button(TEMPO_BUTTON, true);
                advance(self, SETTLE);
                self.knob(VALUE_KNOB, (i32::from(value - s.min) * 1024 / 296) as u16);
                advance(self, SETTLE);
                self.button(TEMPO_BUTTON, false);
                advance(self, SETTLE);
                (NO, YES)
            }
            Reach::Direct(b) => {
                press(self, advance, b, SETTLE);
                (NO, YES)
            }
            Reach::Steps(b, down, up) => {
                press(self, advance, b, SETTLE);
                (down, up)
            }
            Reach::Menu(b, name) => {
                let found = (0..24).any(|_| {
                    press(self, advance, b, SETTLE);
                    self.panel.text() == name
                });
                if !found {
                    return false;
                }
                (NO, YES)
            }
        };
        for _ in 0..2 {
            // The first press may only bring up the value; watch what it does.
            let mut stuck = 0;
            while self.shown(s) != value && stuck < 4 {
                let from = self.shown(s);
                let steps = (value - from).unsigned_abs().min(8);
                for _ in 0..steps {
                    press(self, advance, if value < from { down } else { up }, PRESS);
                }
                advance(self, SETTLE);
                stuck = if self.shown(s) == from { stuck + 1 } else { 0 };
            }
        }
        let mut waited = 0;
        while self.setting(s) != value && self.shown(s) == value && waited < TAKEN {
            advance(self, LOOK);
            waited += LOOK;
        }
        self.setting(s) == value
    }
}
