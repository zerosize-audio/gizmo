//! The instrument's edit buffer: which parameters exist, how the firmware is
//! asked to change them, and where it keeps their current values.
//!
//! Nothing here alters sound data directly. Every change goes in through the
//! MIDI input as the firmware's own NRPN messages or, where MIDI cannot carry
//! the value, through a front-panel control. Current values are only read.

use crate::machine::Machine;

pub const SOUNDS: usize = 4;
pub const OSCILLATORS: usize = 2;
pub const PRESETS: usize = 64;

/// Time the firmware needs to take in one edit, in milliseconds.
pub const EDIT_MS: usize = 10;

/// How a value is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Labels {
    /// Plain number.
    Number,
    /// One name per value, starting at the minimum.
    Names(&'static [&'static str]),
}

/// One oscillator parameter.
#[derive(Clone, Copy, Debug)]
pub struct Param {
    /// Parameter number: seven low bits in NRPN LSB, the eighth in the MSB.
    pub id: u8,
    pub name: &'static str,
    pub min: i16,
    pub max: i16,
    pub labels: Labels,
}

pub const ON_OFF: &[&str] = &["Off", "On"];
/// Modulation sources, in the firmware's order.
pub const SOURCES: &[&str] = &[
    "Off",
    "Full",
    "LFO",
    "Noise",
    "Smooth Noise",
    "Env 1",
    "Env 2",
    "Env 3",
    "Velocity",
    "Vel+Press",
    "MIDI Key",
    "Keyboard",
    "Pressure",
    "Pitch Wheel",
    "Mod Wheel",
    "Wheel+Press",
    "Foot Pedal",
    "Sustain",
    "Sostenuto",
    "Sys Ctrl 1",
    "Sys Ctrl 2",
    "Sys Ctrl 3",
    "Sys Ctrl 4",
    "Source 23",
    "Source 24",
];
const SYNC: &[&str] = &[
    "Free", "1/1", "1/1T", "1/2", "1/2T", "1/4", "1/4T", "1/8", "1/8T", "1/16", "1/16T", "1/32",
];
const SHAPES: &[&str] = &[
    "Triangle",
    "Sine+Tri",
    "Sine",
    "Pos Triangle",
    "Pos Sine",
    "Sawtooth",
    "Square",
    "Pos Saw",
    "Ramp",
];
const BUSES: &[&str] = &[
    "Insert",
    "Chorus",
    "Light Reverb",
    "Medium Reverb",
    "Wet Reverb",
    "Dry",
];

impl Param {
    /// The value as text.
    #[must_use]
    pub fn text(&self, value: i16) -> String {
        match self.labels {
            Labels::Names(names) => usize::try_from(value - self.min)
                .ok()
                .and_then(|i| names.get(i))
                .map_or_else(|| value.to_string(), |&n| n.into()),
            Labels::Number => value.to_string(),
        }
    }
}

const fn num(id: u8, name: &'static str, min: i16, max: i16) -> Param {
    Param {
        id,
        name,
        min,
        max,
        labels: Labels::Number,
    }
}
const fn list(id: u8, name: &'static str, names: &'static [&'static str]) -> Param {
    Param {
        id,
        name,
        min: 0,
        max: names.len() as i16 - 1,
        labels: Labels::Names(names),
    }
}
const fn source(id: u8, name: &'static str) -> Param {
    list(id, name, SOURCES)
}

/// The sixteen parameters of an envelope whose first number is `$at`.
macro_rules! envelope {
    ($at:expr) => {
        [
            num($at, "Vel > Release", -127, 127),
            num($at + 1, "Attack", 0, 99),
            num($at + 2, "Attack Level", 0, 127),
            num($at + 3, "Time 2", 0, 99),
            num($at + 4, "Level 2", 0, 127),
            num($at + 5, "Time 3", 0, 99),
            num($at + 6, "Level 3", 0, 127),
            num($at + 7, "Decay", 0, 99),
            num($at + 8, "Sustain", 0, 127),
            num($at + 9, "Release", 0, 99),
            num($at + 10, "Vel > Levels", 0, 127),
            num($at + 11, "Vel > Attack", 0, 99),
            num($at + 12, "Key Scaling", 0, 99),
            list($at + 13, "Mode", &["Normal", "Finish", "Repeat"]),
            num($at + 14, "Vel Curve", 0, 9),
        ]
    };
}

pub const LEVEL: &[Param] = &[
    list(1, "Oscillator", ON_OFF),
    num(12, "Volume", -72, 14),
    num(13, "Pan", -64, 63),
    list(20, "FX Bus", BUSES),
    source(61, "Vol Mod Source"),
    num(62, "Vol Mod Amount", -127, 127),
    source(63, "Pan Mod Source"),
    num(64, "Pan Mod Amount", -127, 127),
    list(67, "Rolloff Mode", &["Off", "Below", "Above"]),
    num(66, "Rolloff Key", 0, 127),
    num(65, "Rolloff Slope", 0, 127),
];
pub const KEYS: &[Param] = &[
    num(7, "Key Low", 0, 127),
    num(6, "Key High", 0, 127),
    num(9, "Velocity Low", 0, 127),
    num(8, "Velocity High", 0, 127),
    num(11, "Delay Low", 0, 127),
    num(10, "Delay High", 0, 127),
    num(2, "Trigger", 0, 120),
    num(4, "Trigger Low", 0, 127),
    num(3, "Trigger High", 0, 127),
    list(16, "Voice Mode", &["Poly", "Mono"]),
    num(19, "Key Group", 0, 16),
    list(74, "Pitch Bend", ON_OFF),
    list(75, "Sustain Pedal", ON_OFF),
];
pub const PITCH: &[Param] = &[
    num(14, "Semitone", -64, 63),
    num(15, "Fine", -127, 127),
    num(25, "Key Track", -16, 17),
    list(17, "Glide Mode", &["Mode 0", "Mode 1"]),
    num(18, "Glide Time", 0, 127),
    num(23, "Env 1 Amount", -127, 127),
    num(24, "LFO Amount", 0, 127),
    source(26, "Mod Source"),
    num(27, "Mod Amount", -127, 127),
    num(28, "Mod Range", 0, 64),
];
pub const WAVE: &[Param] = &[
    num(56, "Start", 0, 127),
    source(57, "Mod Source"),
    num(58, "Mod Amount", -127, 127),
    num(54, "Shift", -64, 63),
    num(55, "Shift Mode", 0, 4),
    num(53, "Play Mode", 0, 1),
];
pub const FILTER_1: &[Param] = &[
    num(30, "Mode", 0, 6),
    num(32, "Cutoff", 0, 127),
    num(33, "Resonance", 0, 50),
    num(34, "Env 2 Amount", 0, 127),
    source(35, "Mod Source"),
    num(36, "Mod Amount", -127, 127),
    num(37, "Key Track", -16, 16),
    num(38, "Track Break", 0, 127),
    list(31, "Link", ON_OFF),
];
pub const FILTER_2: &[Param] = &[
    num(41, "Cutoff", 0, 127),
    num(42, "Resonance", 0, 50),
    num(43, "Env 2 Amount", 0, 127),
    source(44, "Mod Source"),
    num(45, "Mod Amount", -127, 127),
    num(46, "Key Track", -16, 16),
    num(47, "Track Break", 0, 127),
];
pub const ENVELOPES: [&[Param]; 3] = [&envelope!(78), &envelope!(94), &envelope!(110)];
pub const LFO: &[Param] = &[
    list(126, "Shape", SHAPES),
    num(128, "Rate", 0, 99),
    list(136, "Sync", SYNC),
    num(127, "Depth", 0, 127),
    num(129, "Delay", 0, 99),
    num(130, "Start Phase", 0, 127),
    list(135, "Key Restart", ON_OFF),
    source(131, "Depth Source"),
    num(132, "Depth Amount", -127, 127),
    source(133, "Rate Source"),
    num(134, "Rate Amount", -127, 127),
];
pub const NOISE: &[Param] = &[num(70, "Noise Rate", 0, 127), list(77, "Noise Sync", SYNC)];

/// Every oscillator parameter the instrument exposes, wave number aside.
pub fn all() -> impl Iterator<Item = &'static Param> {
    [LEVEL, KEYS, PITCH, WAVE, FILTER_1, FILTER_2, LFO, NOISE]
        .into_iter()
        .chain(ENVELOPES)
        .flatten()
}

/// Names of the waves on the panel, whose numbers start at 1.
pub const WAVES: [&str; 58] = [
    "SAWTOOTH",
    "SQUARE WAVE",
    "FIZDRUMS",
    "LONG GONG 2",
    "CHIME-X",
    "MIRROR-X",
    "SPARKLERS",
    "TUBULAR-X",
    "BELL XWAVE 3",
    "BELL XWAVE 4",
    "MULTI BELL",
    "REZ LOOPS-2",
    "FAT SQUAREZ",
    "SAW REZ SWEEP",
    "TRANS BOY",
    "QUITE ODD",
    "STEPS REZ",
    "REZ SWEEP",
    "TINE XWAVE",
    "REZ POP ATAKS",
    "VOWELS",
    "SYLLABLES",
    "VODER-X",
    "TRANSWAVE AA",
    "TRANSWAVE AH",
    "TRANSWAVE EE",
    "TRANSWAVE OO",
    "HARMONIX",
    "BASS REZ 2",
    "CYBORG",
    "TRANS E.PIANO",
    "FRANKENWAVE",
    "TRANZGRUV 04",
    "LIGHT YEARS",
    "TRANZGRUV 05",
    "RAT BREATH X",
    "PULSEWAVEMOD",
    "SAMPLE & HOLD",
    "GREEN TRANCE",
    "YELLOW TRANCE",
    "COLOR WHEEL",
    "1K TEST SINE",
    "TRAN-REZ BASS",
    "ANA BS XWAVE",
    "TRANZGRUV 09",
    "TRANZGRUV 10",
    "STEPS",
    "CLAVINEX",
    "TRANZGRUV 02",
    "U B RANDOM",
    "STEP UP",
    "REZ SQUARE",
    "GET EVEN",
    "POLYMOD SWEEP",
    "ANALOG PAD X",
    "ORGAN XWAVE",
    "TRI SWEEP",
    "BRAINIAC",
];

/// Preset-level parameters, sent with NRPN MSB 1.
pub mod preset {
    /// Sound that the panel edits.
    pub const SOUND: u8 = 0;
    // 34 and 35 look like the two mix levels, but the firmware stores 34 in the
    // wrong half of a 16-bit word. The preset then holds an impossible mix and
    // the next effect change never finishes fading out. The panel's Mix knob
    // has no such fault, so `settings::{FX_MIX, REVERB_MIX}` use that.
    /// Whether sound `s` plays.
    #[must_use]
    pub const fn enable(s: u8) -> u8 {
        4 + 7 * s
    }
    /// Which of the sound's oscillators accept edits, as a bit mask.
    #[must_use]
    pub const fn focus(s: u8) -> u8 {
        5 + 7 * s
    }
}

// Edit buffer layout in RAM, established by sending each NRPN and watching
// which bytes follow it.
const SOUND: usize = 0x2A380;
const SOUND_SIZE: usize = 0x1F4;
const SOUND_NAME: usize = 0x28;
const OSCILLATOR_SIZE: usize = 0xB4;
const PRESET: usize = 0xDA20;
const PRESET_NAME: usize = 8;
/// First preset of each factory bank in flash, and the distance to the next.
const PRESET_TABLES: [usize; 2] = [0x2_7958, 0x3_BC08];
const PRESET_SIZE: usize = 0x200;
/// Where Save puts presets; blank until it is used.
const USER_PRESETS: usize = 0xF_0000;
/// Front-panel knob that selects the wave.
const WAVE_KNOB: usize = 10;
/// Checksums of the wave groups in flash; empty groups have 0.
const WAVE_CHECKSUMS: usize = 0x1_9D48;
const WAVE_GROUPS: usize = 72;
const CURRENT_PRESET: usize = 0x7281;

/// Distance from parameter number to offset in the sound record. The record
/// has a tagged header before the envelopes and the LFO, hence the steps.
const fn offset(id: u8) -> usize {
    id as usize
        + match id {
            0..=22 => 0x95,
            23..=50 => 0xA5,
            51 => 0xA6,
            52..=73 => 0xA7,
            74 => 0xA7,
            75..=77 => 0xA6,
            78..=93 => 0xAA,
            94..=109 => 0xAE,
            110..=125 => 0xB2,
            _ => 0xB6,
        }
}

const fn record(sound: usize, osc: usize) -> usize {
    SOUND + sound * SOUND_SIZE + osc * OSCILLATOR_SIZE
}

fn text(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| char::from(c))
        .collect::<String>()
        .trim_end()
        .into()
}

/// The four controllers of one NRPN message on MIDI channel 1.
#[must_use]
pub const fn nrpn(msb: u8, lsb: u8, value: i16) -> [u8; 12] {
    let v = value as u16 & 0x3FFF;
    [
        0xB0,
        0x63,
        msb,
        0xB0,
        0x62,
        lsb,
        0xB0,
        0x06,
        (v >> 7) as u8,
        0xB0,
        0x26,
        (v & 0x7F) as u8,
    ]
}

impl Machine {
    /// Asks the firmware to change an oscillator parameter. Edits sent faster
    /// than one every [`EDIT_MS`] pile up and are eventually lost.
    pub fn edit(&mut self, sound: usize, osc: usize, id: u8, value: i16) {
        self.focus(sound, 1 << osc);
        self.midi(&nrpn(
            (2 + 4 * sound + 2 * osc) as u8 + (id >> 7),
            id & 0x7F,
            value,
        ));
    }

    /// Asks the firmware to change a preset-level parameter.
    pub fn edit_preset(&mut self, id: u8, value: i16) {
        self.midi(&nrpn(1, id, value));
    }

    /// Edits are ignored for oscillators outside the panel's edit focus.
    fn focus(&mut self, sound: usize, oscillators: u8) {
        let now = self.preset_field(preset::focus(sound as u8));
        if now & oscillators != oscillators {
            self.edit_preset(preset::focus(sound as u8), i16::from(now | oscillators));
        }
    }

    /// Points the panel's wave controls at one oscillator. NRPN cannot select a
    /// wave, because the firmware identifies waves by a 16-bit checksum and
    /// data entry carries 14 bits, so the Wave knob has to do it; turn it with
    /// [`Machine::turn_wave`] once the firmware has taken these in.
    pub fn aim_wave(&mut self, sound: usize, osc: usize) {
        self.edit_preset(preset::SOUND, sound as i16);
        self.edit_preset(preset::focus(sound as u8), 1 << osc);
    }

    /// Turns the Wave knob to panel wave `number` (1 to 58).
    pub fn turn_wave(&mut self, number: usize) {
        let step = number.clamp(1, WAVES.len()) - 1;
        self.knob(WAVE_KNOB, ((step * 1024 + 512) / WAVES.len()) as u16);
    }

    /// Current value of an oscillator parameter.
    #[must_use]
    pub fn value(&self, sound: usize, osc: usize, p: &Param) -> i16 {
        let byte = self.board.ram[record(sound, osc) + offset(p.id)];
        match p.id {
            74 => i16::from(byte & 1),
            75 => i16::from(byte >> 1 & 1),
            _ if p.min < 0 => i16::from(byte as i8),
            _ => i16::from(byte),
        }
    }

    /// Panel number of the wave an oscillator plays, 0 if it has none.
    ///
    /// The firmware identifies a wave by the checksum of its wave group, low
    /// byte first, and lists those checksums in the panel's order.
    #[must_use]
    pub fn wave(&self, sound: usize, osc: usize) -> usize {
        let at = record(sound, osc) + offset(51) + 1;
        let own = [self.board.ram[at + 1], self.board.ram[at]];
        self.board.flash[WAVE_CHECKSUMS..]
            .as_chunks::<2>()
            .0
            .iter()
            .take(WAVE_GROUPS)
            .filter(|sum| **sum != [0; 2])
            .position(|sum| *sum == own)
            .map_or(0, |i| i + 1)
    }

    /// Number of the current preset, counting from 0.
    #[must_use]
    pub fn preset(&self) -> usize {
        usize::from(self.board.ram[CURRENT_PRESET])
    }

    /// Current value of a preset-level parameter; only those with a known
    /// place in the preset record can be read.
    #[must_use]
    pub fn preset_field(&self, id: u8) -> u8 {
        let at = match id {
            0 | 1 => 0x1A + usize::from(id),
            // Eight bytes per sound, the program number being two of them.
            2..=29 => {
                let (sound, field) = (usize::from(id - 2) / 7, usize::from(id - 2) % 7);
                0x1C + 8 * sound + field + usize::from(field > 3)
            }
            _ => return 0,
        };
        self.board.ram[PRESET + at]
    }

    #[must_use]
    pub fn sound_name(&self, sound: usize) -> String {
        text(&self.board.ram[record(sound, 0) + SOUND_NAME..][..11])
    }

    #[must_use]
    pub fn preset_name(&self) -> String {
        text(&self.board.ram[PRESET + PRESET_NAME..][..16])
    }

    /// Names of the presets, those the user saved in place of the factory's.
    #[must_use]
    pub fn preset_names(&self) -> Vec<String> {
        let flash = &self.board.flash;
        (0..PRESETS)
            .map(|i| {
                let saved = USER_PRESETS + i * PRESET_SIZE;
                let bank = PRESETS / 2;
                if flash[saved + 4..].starts_with(b"PST1") {
                    saved
                } else {
                    PRESET_TABLES[i / bank] + i % bank * PRESET_SIZE
                }
            })
            .map(|at| text(&flash[at + PRESET_NAME..][..16]))
            .collect()
    }
}
