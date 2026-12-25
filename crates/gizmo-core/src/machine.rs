//! The Fizmo mainboard: address decoding, flash, RAM and the audio clock.

use crate::cpu32::{Bus, Cpu};
use crate::esp2::Esp2;
use crate::otto48::{BUSSES, Otto48};
use crate::panel::{Panel, button_message};
use crate::periph::{CPU_HZ, Dma, Duart, MIDI, PANEL, Timer};

pub const SAMPLE_RATE: u32 = 44_100;
pub const FLASH_SIZE: usize = 0x10_0000;
pub const OS_START: usize = 0x4000;

const RAM_BASE: u32 = 0x0BE0_0000;
const RAM_SIZE: usize = 0x4_0000;
const STACK_TOP: u32 = 0x0BE3_0000;
const OTTO_BASE: u32 = 0x0040_0000;
const ESP_BASE: u32 = 0x0080_0000;
const IO_BASE: u32 = 0x00F0_0000;

/// Unmapped or unexpected access, recorded for diagnostics.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stray {
    pub addr: u32,
    pub pc: u32,
    pub write: bool,
}

#[derive(Clone)]
pub struct Board {
    pub flash: Box<[u8; FLASH_SIZE]>,
    pub ram: Box<[u8; RAM_SIZE]>,
    pub otto: Otto48,
    pub esp: Esp2,
    busses: [[f32; 2]; BUSSES],
    /// The block being rendered: audio input ahead of `done`, output before it.
    block: Vec<[f32; 2]>,
    done: usize,
    /// Sample periods that have elapsed but are not rendered yet.
    due: usize,
    /// Most periods that may be left unrendered; see [`Board::catch_up`].
    horizon: usize,
    pub duart: Duart,
    pub timer: Timer,
    dma: Dma,
    pub sim: [u8; 0x80],
    now: u64,
    next_event: u64,
    irq: (u8, u8),
    /// Set when the interrupt lines or the next event time changed.
    wake: bool,
    pc: u32,
    pub strays: std::collections::BTreeMap<Stray, u32>,
    pub otto_log: Option<Vec<(u32, u32, u32)>>,
    flash_state: FlashState,
    pub flash_dirty: bool,
}

/// JEDEC command sequencer of the flash device.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
enum FlashState {
    #[default]
    Read,
    Unlock1,
    Unlock2,
    Program,
    Erase,
    Erase1,
    Erase2,
    Id,
}

impl Board {
    fn flash_write(&mut self, a: u32, v: u16) {
        use FlashState as F;
        let i = a as usize & (FLASH_SIZE - 1) & !1;
        let cmd = v as u8;
        self.flash_state = match (self.flash_state, cmd) {
            (F::Program, _) => {
                if i >= OS_START {
                    let old = u16::from_be_bytes([self.flash[i], self.flash[i + 1]]);
                    self.flash[i..i + 2].copy_from_slice(&(old & v).to_be_bytes());
                    self.flash_dirty = true;
                }
                F::Read
            }
            (_, 0xF0) => F::Read,
            (F::Read | F::Id, 0xAA) => F::Unlock1,
            (F::Unlock1, 0x55) => F::Unlock2,
            (F::Unlock2, 0xA0) => F::Program,
            (F::Unlock2, 0x80) => F::Erase,
            (F::Unlock2, 0x90) => F::Id,
            (F::Erase, 0xAA) => F::Erase1,
            (F::Erase1, 0x55) => F::Erase2,
            (F::Erase2, 0x30) => {
                // Uniform 64 KB sectors; the boot sector stays protected.
                let s = i & !0xFFFF;
                self.flash[s.max(OS_START)..s + 0x1_0000].fill(0xFF);
                self.flash_dirty = true;
                F::Read
            }
            _ => F::Read,
        };
    }

    fn update_irq(&mut self) {
        let mut best = (0, 0);
        let mut offer = |on: bool, level: u8, vector: u8| {
            if on && level > best.0 {
                best = (level, vector);
            }
        };
        offer(self.otto.irq(), 5, 29);
        offer(
            self.timer.irq(),
            (self.timer.ir >> 8 & 7) as u8,
            self.timer.ir as u8,
        );
        offer(self.duart.irq(self.now), self.duart.ilr & 7, self.duart.ivr);
        self.wake |= self.irq != best;
        self.irq = best;
    }

    /// Renders the sample periods that have elapsed since the last call.
    ///
    /// The audio chips run in batches rather than once per sample, which keeps
    /// the host's caches warm. This is exact: the CPU can only observe or change
    /// them through their registers, and every register access catches up first;
    /// interrupts are covered by never deferring past the earliest possible one.
    fn catch_up(&mut self) {
        for frame in &mut self.block[self.done..self.done + self.due] {
            self.esp.ser_in[0] =
                frame.map(|x| (x * FULL_SCALE).clamp(-FULL_SCALE, FULL_SCALE - 1.0) as i32);
            self.otto.sample(&mut self.busses);
            for (out, bus) in self
                .esp
                .mix
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip(&self.busses)
                .take(MIXED)
            {
                *out = bus.map(|x| (x * BUS_GAIN).clamp(-FULL_SCALE, FULL_SCALE - 1.0) as i32);
            }
            self.esp.sample();
            *frame = self.esp.ser_out[1].map(|v| v as f32 / FULL_SCALE);
        }
        self.done += core::mem::take(&mut self.due);
        if self.otto.irq() {
            self.update_irq();
        }
    }

    /// Brings the audio chips up to date before the CPU touches them.
    #[inline]
    fn sync(&mut self) {
        if self.due != 0 {
            self.catch_up();
        }
        // The access may change when the next interrupt is due.
        self.horizon = 1;
    }

    /// Accounts for one elapsed sample period.
    fn period(&mut self) {
        self.due += 1;
        if self.due >= self.horizon {
            self.catch_up();
            self.horizon = self.otto.quiet_periods().min(MAX_BLOCK as u64) as usize;
        }
    }

    #[cold]
    fn events(&mut self) {
        self.timer.advance(self.now);
        self.duart.advance(self.now);
        self.update_irq();
        self.next_event = self.timer.next_event().min(self.duart.next_event(self.now));
        self.wake = true;
    }

    #[cold]
    fn stray(&mut self, addr: u32, write: bool) {
        *self
            .strays
            .entry(Stray {
                addr,
                pc: self.pc,
                write,
            })
            .or_default() += 1;
    }

    fn io_r8(&mut self, a: u32) -> u8 {
        match a & 0xFFF {
            o @ 0..=0x7F => self.sim[o as usize],
            o @ 0x600..=0x613 => {
                (self.timer.read((o - 0x600) & !1, self.now) >> (8 * (!o & 1))) as u8
            }
            o @ 0x700..=0x721 => {
                let v = self.duart.read(o - 0x700, self.now);
                self.events();
                v
            }
            o @ 0x780..=0x79F => (self.dma.regs[(o - 0x780) as usize / 2] >> (8 * (!o & 1))) as u8,
            _ => {
                self.stray(a, false);
                0
            }
        }
    }

    fn io_w8(&mut self, a: u32, v: u8) {
        match a & 0xFFF {
            o @ 0..=0x7F => self.sim[o as usize] = v,
            0x608 => {
                self.timer.write(8, u16::from(v) << 8, self.now);
                self.events();
            }
            o @ 0x600..=0x613 => {
                let r = (o - 0x600) & !1;
                let sh = 8 * (!o & 1);
                let w = self.timer.read(r, self.now) & !(0xFF << sh) | u16::from(v) << sh;
                self.timer.write(r, w, self.now);
                self.events();
            }
            o @ 0x700..=0x721 => {
                self.duart.write(o - 0x700, v, self.now);
                self.events();
            }
            o @ 0x780..=0x79F => {
                let sh = 8 * (!o & 1);
                let r = &mut self.dma.regs[(o - 0x780) as usize / 2];
                *r = *r & !(0xFF << sh) | u16::from(v) << sh;
            }
            _ => self.stray(a, true),
        }
    }

    fn io_w16(&mut self, a: u32, v: u16) {
        match a & 0xFFF {
            o @ 0x600..=0x613 => {
                self.timer.write(o - 0x600, v, self.now);
                self.events();
            }
            o @ 0x780..=0x79F => {
                self.dma.regs[(o - 0x780) as usize / 2] = v;
                if let Some((src, dst, n)) = self.dma.take() {
                    for i in 0..n {
                        let b = self.r8(src + i);
                        self.w8(dst + i, b);
                    }
                }
            }
            _ => {
                self.io_w8(a, (v >> 8) as u8);
                self.io_w8(a + 1, v as u8);
            }
        }
    }

    #[inline(always)]
    fn ram_at(a: u32) -> Option<usize> {
        let i = a.wrapping_sub(RAM_BASE) as usize;
        (i < RAM_SIZE).then_some(i)
    }

    fn slow_r8(&mut self, a: u32) -> u8 {
        match a {
            ESP_BASE..=0x0080_001F => {
                self.sync();
                self.esp.host_read(a)
            }
            IO_BASE..=0x00F0_0FFF => self.io_r8(a),
            _ => {
                self.stray(a, false);
                0xFF
            }
        }
    }

    fn slow_w8(&mut self, a: u32, v: u8) {
        match a {
            ESP_BASE..=0x0080_001F => {
                self.sync();
                self.esp.host_write(a, v);
            }
            IO_BASE..=0x00F0_0FFF => self.io_w8(a, v),
            _ => self.stray(a, true),
        }
    }
}

impl Bus for Board {
    #[inline(always)]
    fn fetch(&mut self, a: u32) -> u16 {
        if let Some(&[h, l]) = self.flash.get(a as usize..a as usize + 2) {
            return u16::from_be_bytes([h, l]);
        }
        self.r16(a)
    }

    #[inline]
    fn r8(&mut self, a: u32) -> u8 {
        if let Some(i) = Self::ram_at(a) {
            return self.ram[i];
        }
        if let Some(&v) = self.flash.get(a as usize) {
            return v;
        }
        self.slow_r8(a)
    }

    #[inline]
    fn r16(&mut self, a: u32) -> u16 {
        if let Some(i) = Self::ram_at(a)
            && let Some(&[h, l]) = self.ram.get(i..i + 2)
        {
            return u16::from_be_bytes([h, l]);
        }
        if let Some(&[h, l]) = self.flash.get(a as usize..a as usize + 2) {
            return u16::from_be_bytes([h, l]);
        }
        u16::from_be_bytes([self.r8(a), self.r8(a.wrapping_add(1))])
    }

    #[inline]
    fn r32(&mut self, a: u32) -> u32 {
        if let Some(i) = Self::ram_at(a)
            && let Some(&w) = self.ram.get(i..).and_then(|s| s.first_chunk::<4>())
        {
            return u32::from_be_bytes(w);
        }
        if a & !0x7F == OTTO_BASE {
            self.sync();
            let v = self.otto.read(a & 0x7F);
            self.update_irq();
            return v;
        }
        u32::from(self.r16(a)) << 16 | u32::from(self.r16(a.wrapping_add(2)))
    }

    #[inline]
    fn w8(&mut self, a: u32, v: u8) {
        if let Some(i) = Self::ram_at(a) {
            self.ram[i] = v;
        } else {
            self.slow_w8(a, v);
        }
    }

    #[inline]
    fn w16(&mut self, a: u32, v: u16) {
        if let Some(i) = Self::ram_at(a)
            && let Some(s) = self.ram.get_mut(i..i + 2)
        {
            s.copy_from_slice(&v.to_be_bytes());
            return;
        }
        match a {
            0..=0xF_FFFF => self.flash_write(a, v),
            IO_BASE..=0x00F0_0FFF => self.io_w16(a, v),
            _ => {
                let [h, l] = v.to_be_bytes();
                self.w8(a, h);
                self.w8(a.wrapping_add(1), l);
            }
        }
    }

    #[inline]
    fn w32(&mut self, a: u32, v: u32) {
        if let Some(i) = Self::ram_at(a)
            && let Some(s) = self.ram.get_mut(i..i + 4)
        {
            s.copy_from_slice(&v.to_be_bytes());
            return;
        }
        if a & !0x7F == OTTO_BASE {
            if let Some(log) = &mut self.otto_log {
                log.push((self.pc, a & 0x7F, v));
            }
            self.sync();
            self.otto.write(a & 0x7F, v);
            return;
        }
        self.w16(a, (v >> 16) as u16);
        self.w16(a.wrapping_add(2), v as u16);
    }
}

/// Complete instrument: CPU, board and sample clock.
#[derive(Clone)]
pub struct Machine {
    pub cpu: Cpu,
    pub board: Board,
    pub panel: Panel,
    /// Cycle debt scaled by the sample rate, for an exact 16 MHz : 44.1 kHz ratio.
    phase: u64,
}

/// Longest block rendered in one piece.
const MAX_BLOCK: usize = 512;

/// Busses the OTTO48 delivers; the last window word is a flag owned by the ESP2.
const MIXED: usize = 15;
/// Set by the firmware while no effect is being loaded.
const EFFECT_LOADED: usize = 0x7236;
/// Milliseconds until the firmware loads an effect it had to put off.
const EFFECT_COUNTDOWN: usize = 0x7174;

/// Full scale of the ESP2's 24-bit samples.
const FULL_SCALE: f32 = 8_388_608.0;

/// Scale from a voice's output to the ESP2's 24-bit words. Measured by the noise
/// that the effects' rounding leaves under quiet notes: recorded notes have a
/// floor that fits 64 to 128 and neither half nor double of that. At this scale
/// chords of six loud notes still stay below full scale in nearly every preset.
pub const BUS_GAIN: f32 = 128.0;

impl Machine {
    /// Builds a machine from an unpacked 1 MB flash image and sample memory.
    #[must_use]
    pub fn new(mut flash: Box<[u8]>, rom: Box<[i16]>) -> Self {
        assert_eq!(flash.len(), FLASH_SIZE, "flash image must be 1 MB");
        crate::boot::install(&mut flash, STACK_TOP);
        let flash = flash.try_into().expect("length checked above");
        let mut m = Self {
            cpu: Cpu::new(),
            board: Board {
                flash,
                ram: vec![0; RAM_SIZE]
                    .into_boxed_slice()
                    .try_into()
                    .expect("length matches"),
                otto: Otto48::new(rom),
                esp: Esp2::new(),
                busses: [[0.0; 2]; BUSSES],
                block: Vec::with_capacity(MAX_BLOCK),
                done: 0,
                due: 0,
                horizon: 1,
                duart: Duart::default(),
                timer: Timer::default(),
                dma: Dma::default(),
                sim: [0; 0x80],
                now: 0,
                next_event: 0,
                irq: (0, 0),
                wake: true,
                pc: 0,
                strays: Default::default(),
                otto_log: None,
                flash_state: FlashState::Read,
                flash_dirty: false,
            },
            panel: Panel::default(),
            phase: 0,
        };
        m.cpu.reset(&mut m.board);
        m
    }

    /// Executes a single CPU instruction and services due peripherals.
    pub fn step(&mut self) {
        self.run(self.cpu.cycles + 1);
    }

    /// Executes instructions until the CPU has reached cycle `until`.
    #[inline]
    fn run(&mut self, until: u64) {
        let b = &mut self.board;
        let mut limit = until.min(b.next_event);
        loop {
            if self.cpu.cycles >= limit {
                if self.cpu.cycles >= until {
                    return;
                }
                b.now = self.cpu.cycles;
                b.events();
            }
            if b.wake {
                b.wake = false;
                self.cpu.request(b.irq.0, b.irq.1);
                limit = until.min(b.next_event);
            }
            b.now = self.cpu.cycles;
            b.pc = self.cpu.pc;
            self.cpu.step(b);
        }
    }

    /// Runs the instrument for `audio.len()` sample periods. On entry `audio`
    /// holds the stereo audio input, on return the main output.
    pub fn render(&mut self, audio: &mut [[f32; 2]]) {
        for part in audio.chunks_mut(MAX_BLOCK) {
            self.board.block.clear();
            self.board.block.extend_from_slice(part);
            self.board.done = 0;
            for _ in 0..part.len() {
                self.phase += u64::from(CPU_HZ);
                self.run(self.phase / u64::from(SAMPLE_RATE));
                if self.board.duart.has_sent(PANEL) {
                    self.panel_traffic();
                }
                self.board.period();
            }
            self.board.catch_up();
            part.copy_from_slice(&self.board.block);
        }
    }

    /// Advances one sample period with a silent input.
    pub fn frame(&mut self) -> [f32; 2] {
        let mut audio = [[0.0; 2]];
        self.render(&mut audio);
        audio[0]
    }

    /// Advances `n` sample periods and discards the audio.
    pub fn skip(&mut self, n: usize) {
        let mut audio = [[0.0; 2]; 64];
        for from in (0..n).step_by(64) {
            let len = (n - from).min(64);
            audio[..len].fill([0.0; 2]);
            self.render(&mut audio[..len]);
        }
    }

    /// Runs until the OS shows a preset number. Returns false if it never does.
    pub fn boot(&mut self) -> bool {
        let on = (0..8 * SAMPLE_RATE / 64).any(|_| {
            self.skip(64);
            self.panel.text().starts_with("P ")
        });
        // Let the display settle and the first preset finish loading.
        self.skip(SAMPLE_RATE as usize / 5);
        for _ in 0..SAMPLE_RATE / 64 {
            if self.takes_effects() {
                break;
            }
            self.skip(64);
        }
        on
    }

    /// Whether a preset chosen now gets its own effect.
    ///
    /// Loading an effect into the ESP2 takes the firmware about 0.4 s. When it
    /// is done it writes the settings it loaded back over the requested ones,
    /// so a preset chosen meanwhile plays on through the previous effect.
    #[must_use]
    pub fn takes_effects(&self) -> bool {
        let ram = &self.board.ram;
        let countdown = u32::from_be_bytes([0, 1, 2, 3].map(|i| ram[EFFECT_COUNTDOWN + i]));
        // Near its end the countdown would load a half-written request.
        ram[EFFECT_LOADED] != 0 && (countdown == 0 || countdown > 100)
    }

    /// Voices that can be heard. The firmware leaves finished voices running at
    /// zero volume until it needs them again, so those do not count.
    #[must_use]
    pub fn voices(&self) -> usize {
        self.board.otto.audible()
    }

    /// Queues MIDI bytes; they arrive at the DUART at 31250 baud.
    pub fn midi(&mut self, bytes: &[u8]) {
        self.board.duart.feed(MIDI, bytes);
        self.board.next_event = 0;
    }

    #[cold]
    fn panel_traffic(&mut self) {
        let sent = self.board.duart.take_sent(PANEL);
        for reply in sent
            .into_iter()
            .map(|b| self.panel.receive(b))
            .collect::<Vec<_>>()
        {
            self.panel_bytes(&reply);
        }
    }

    /// Presses or releases a front-panel button.
    pub fn button(&mut self, n: u8, down: bool) {
        self.panel_bytes(&button_message(n, down));
    }

    /// Moves a front-panel knob to a 10-bit position.
    pub fn knob(&mut self, n: usize, position: u16) {
        let msg = self.panel.turn(n, position);
        self.panel_bytes(&msg);
    }

    /// The operating system, and the wave ROM it plays from.
    #[must_use]
    pub fn memory(&self) -> (&[u8], &[i16]) {
        (&self.board.flash[..], &self.board.otto.rom)
    }

    /// Takes the MIDI the instrument has transmitted.
    pub fn midi_out(&mut self) -> Vec<u8> {
        self.board.duart.take_sent(MIDI)
    }

    /// Exports the edited preset as System Exclusive, by pressing Save and then
    /// MIDI Dump on a copy of this machine; the firmware only dumps presets
    /// that have been saved. Returns `None` if the firmware sends nothing.
    #[must_use]
    pub fn export(&self) -> Option<Vec<u8>> {
        const SAVE: u8 = 0x0B;
        const DUMP: u8 = 0x0C;
        let mut copy = self.clone();
        copy.midi_out();
        let mut sent = vec![];
        for button in [SAVE, SAVE, DUMP, DUMP] {
            copy.button(button, true);
            copy.skip(400);
            copy.button(button, false);
            let rest = if button == SAVE { 11_025 } else { 4000 };
            copy.skip(rest);
        }
        // MIDI carries 3125 bytes a second, and an effect may load first.
        for _ in 0..80 {
            sent.extend(copy.midi_out());
            if sent.last() == Some(&0xF7) {
                break;
            }
            copy.skip(2205);
        }
        let start = sent.iter().position(|&b| b == 0xF0)?;
        let end = sent.iter().rposition(|&b| b == 0xF7)?;
        (start < end).then(|| sent[start..=end].to_vec())
    }

    /// Queues bytes from the front-panel controller.
    fn panel_bytes(&mut self, bytes: &[u8]) {
        self.board.duart.feed(PANEL, bytes);
        self.board.next_event = 0;
    }
}
