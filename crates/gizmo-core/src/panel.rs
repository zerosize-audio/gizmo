//! Front-panel controller: the serial protocol between the panel's own
//! microcontroller and the main CPU, plus display and LED state.
//!
//! CPU to panel: `90 n` LED off, `91 n` LED on, `92 n` LED flash, `93..96 s`
//! display digit segments (right to left), `97 b` punctuation, `F0 33` hello,
//! `F4` request for every knob position.
//! Panel to CPU: `8d n` button, `9h kk vl` key, `Bh nn vl` knob (10-bit).

pub const KNOBS: usize = 26;
pub const BUTTONS: usize = 34;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Led {
    #[default]
    Off,
    On,
    Flash,
}

#[derive(Clone, Debug)]
pub struct Panel {
    /// Segment patterns, left to right (bit 6 = a ... bit 0 = g).
    pub digits: [u8; 4],
    /// Bit 3 is the colon, bit 2 the decimal point.
    pub punctuation: u8,
    pub leds: [Led; 32],
    knobs: [u16; KNOBS],
    pending: u8,
}

impl Default for Panel {
    fn default() -> Self {
        let mut knobs = [512; KNOBS];
        // Mod wheel and channel pressure rest at the bottom of their travel.
        knobs[24] = 0;
        knobs[25] = 0;
        Self {
            digits: [0; 4],
            punctuation: 0,
            leds: [Led::Off; 32],
            knobs,
            pending: 0,
        }
    }
}

impl Panel {
    /// Handles one byte from the CPU and returns the controller's answer.
    pub fn receive(&mut self, b: u8) -> Vec<u8> {
        if b >= 0x80 {
            self.pending = b;
            return match b {
                0xF4 => (0..KNOBS)
                    .flat_map(|n| knob_message(n, self.knobs[n]))
                    .collect(),
                _ => Vec::new(),
            };
        }
        match self.pending {
            0xF0 if b == 0x33 => return vec![0xF0, 0x33],
            cmd @ 0x90..=0x92 => {
                if let Some(led) = self.leds.get_mut(usize::from(b)) {
                    *led = [Led::Off, Led::On, Led::Flash][usize::from(cmd - 0x90)];
                }
            }
            cmd @ 0x93..=0x96 => self.digits[usize::from(0x96 - cmd)] = b,
            0x97 => self.punctuation = b,
            _ => {}
        }
        Vec::new()
    }

    /// Moves a knob and returns the message the controller sends.
    pub fn turn(&mut self, n: usize, position: u16) -> [u8; 3] {
        self.knobs[n] = position.min(1023);
        knob_message(n, self.knobs[n])
    }

    #[must_use]
    pub const fn knob(&self, n: usize) -> u16 {
        self.knobs[n]
    }

    /// Best-effort text of the seven-segment display.
    #[must_use]
    pub fn text(&self) -> String {
        const GLYPHS: &[(u8, char)] = &[
            (0x00, ' '),
            (0x01, '-'),
            (0x7E, '0'),
            (0x06, '1'),
            (0x6D, '2'),
            (0x4F, '3'),
            (0x17, '4'),
            (0x5B, '5'),
            (0x7B, '6'),
            (0x0E, '7'),
            (0x7F, '8'),
            (0x5F, '9'),
            (0x3F, 'A'),
            (0x67, 'P'),
            (0x79, 'E'),
            (0x39, 'F'),
            (0x7A, 'G'),
            (0x37, 'H'),
            (0x30, 'I'),
            (0x46, 'J'),
            (0x70, 'L'),
            (0x23, 'n'),
            (0x3D, 'P'),
            (0x1F, 'q'),
            (0x21, 'r'),
            (0x71, 't'),
            (0x76, 'U'),
            (0x57, 'Y'),
            (0x6F, 'a'),
            (0x73, 'b'),
            (0x61, 'c'),
            (0x78, 'C'),
            (0x33, 'h'),
            (0x20, 'i'),
            (0x63, 'o'),
            (0x62, 'u'),
        ];
        let mut s = String::new();
        for (i, d) in self.digits.iter().enumerate() {
            s.push(GLYPHS.iter().find(|g| g.0 == *d).map_or('?', |g| g.1));
            if i == 2 && self.punctuation & 8 != 0 {
                s.push(':');
            }
            if i == 3 && self.punctuation & 4 != 0 {
                s.push('.');
            }
        }
        s
    }
}

const fn knob_message(n: usize, v: u16) -> [u8; 3] {
    [0xB0 | (v >> 7) as u8, n as u8, v as u8 & 0x7F]
}

/// Message for a button going down or up.
#[must_use]
pub const fn button_message(n: u8, down: bool) -> [u8; 2] {
    [0x80 | down as u8, n]
}
