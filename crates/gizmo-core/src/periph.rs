//! MC68340 on-chip peripherals used by the Fizmo: timer 1, the dual UART and
//! DMA channel 1.

use std::collections::VecDeque;

/// CPU clock. Timer 1 is programmed for 8000 counts of clock/2 per 1 ms tick.
pub const CPU_HZ: u32 = 16_000_000;
/// CPU cycles per byte at 31250 baud (10 bits).
const BYTE_CYCLES: u64 = CPU_HZ as u64 / 3125;

/// Timer module 1 in output-compare mode, clocked from the system clock / 2.
#[derive(Clone, Default)]
pub struct Timer {
    pub ir: u16,
    pub cr: u16,
    timeout: bool,
    preload: u16,
    pub reg610: u16,
    /// Cycle at which the current countdown expires (0 = stopped).
    deadline: u64,
}

impl Timer {
    const ENABLE: u16 = 0x8200; // SWR | CPE

    const fn running(&self) -> bool {
        self.cr & Self::ENABLE == Self::ENABLE
    }

    pub const fn irq(&self) -> bool {
        self.timeout && self.cr & 0x4000 != 0
    }

    /// Next cycle at which the timer needs attention.
    pub const fn next_event(&self) -> u64 {
        if self.running() {
            self.deadline
        } else {
            u64::MAX
        }
    }

    const fn period(&self) -> u64 {
        2 * (if self.preload == 0 {
            0x1_0000
        } else {
            self.preload as u64
        })
    }

    pub fn advance(&mut self, now: u64) {
        while self.running() && now >= self.deadline {
            self.timeout = true;
            self.deadline += self.period();
        }
    }

    pub fn read(&self, off: u32, now: u64) -> u16 {
        match off {
            4 => self.ir,
            6 => self.cr,
            8 => {
                let to = if self.timeout { 0x4000 } else { 0 };
                to | if self.irq() { 0x8000 } else { 0 } | if self.running() { 0x400 } else { 0 }
            }
            0xA if self.running() => (self.deadline.saturating_sub(now) / 2) as u16,
            0xC => self.preload,
            0x10 => self.reg610,
            _ => 0,
        }
    }

    pub fn write(&mut self, off: u32, v: u16, now: u64) {
        match off {
            4 => self.ir = v,
            6 => {
                let was = self.running();
                self.cr = v;
                if self.running() && !was {
                    self.deadline = now + self.period();
                }
            }
            8 if v & 0x4000 != 0 => self.timeout = false,
            0xC => self.preload = v,
            0x10 => self.reg610 = v,
            _ => {}
        }
    }
}

/// One DUART channel with a three-byte receive FIFO and paced shift registers.
#[derive(Clone, Default)]
struct Channel {
    mr1: u8,
    mr2: u8,
    csr: u8,
    rx_on: bool,
    tx_on: bool,
    fifo: VecDeque<u8>,
    /// Bytes on the wire towards this channel.
    wire: VecDeque<u8>,
    rx_at: u64,
    tx_until: u64,
    sent: Vec<u8>,
}

impl Channel {
    fn status(&self, now: u64) -> u8 {
        let rx = u8::from(!self.fifo.is_empty()) | u8::from(self.fifo.len() >= 3) << 1;
        let tx = if self.tx_ready(now) { 0xC } else { 0 };
        rx | tx
    }

    const fn tx_ready(&self, now: u64) -> bool {
        self.tx_on && now >= self.tx_until
    }

    fn command(&mut self, v: u8) {
        match v >> 4 & 7 {
            2 => {
                self.rx_on = false;
                self.fifo.clear();
            }
            3 => self.tx_on = false,
            _ => {}
        }
        match v & 3 {
            1 => self.rx_on = true,
            2 => self.rx_on = false,
            _ => {}
        }
        match v >> 2 & 3 {
            1 => self.tx_on = true,
            2 => self.tx_on = false,
            _ => {}
        }
    }

    fn advance(&mut self, now: u64) {
        while now >= self.rx_at && self.fifo.len() < 3 && self.rx_on {
            let Some(b) = self.wire.pop_front() else {
                break;
            };
            self.fifo.push_back(b);
            self.rx_at = self.rx_at.max(now) + BYTE_CYCLES;
        }
    }

    fn next_event(&self, now: u64) -> u64 {
        let rx = if self.wire.is_empty() || !self.rx_on || self.fifo.len() >= 3 {
            u64::MAX
        } else {
            self.rx_at
        };
        let tx = if self.tx_until > now {
            self.tx_until
        } else {
            u64::MAX
        };
        rx.min(tx)
    }
}

/// MC68681-compatible serial module: channel A is the panel, B is MIDI.
#[derive(Clone, Default)]
pub struct Duart {
    pub mcr: u8,
    pub ilr: u8,
    pub ivr: u8,
    acr: u8,
    ier: u8,
    pub op: u8,
    ch: [Channel; 2],
}

pub const PANEL: usize = 0;
pub const MIDI: usize = 1;

impl Duart {
    pub fn isr(&self, now: u64) -> u8 {
        let bits = |c: &Channel| u8::from(c.tx_ready(now)) | u8::from(!c.fifo.is_empty()) << 1;
        bits(&self.ch[0]) | bits(&self.ch[1]) << 4
    }

    pub fn irq(&self, now: u64) -> bool {
        self.ier & self.isr(now) != 0
    }

    pub fn advance(&mut self, now: u64) {
        self.ch.iter_mut().for_each(|c| c.advance(now));
    }

    pub fn next_event(&self, now: u64) -> u64 {
        self.ch[0].next_event(now).min(self.ch[1].next_event(now))
    }

    /// Queues bytes to arrive on channel `ch` at line rate.
    pub fn feed(&mut self, ch: usize, bytes: &[u8]) {
        self.ch[ch].wire.extend(bytes);
    }

    /// Bytes still waiting on the wire towards channel `ch`.
    pub fn pending(&self, ch: usize) -> usize {
        self.ch[ch].wire.len()
    }

    /// Drains what the CPU has transmitted on channel `ch`.
    pub fn take_sent(&mut self, ch: usize) -> Vec<u8> {
        core::mem::take(&mut self.ch[ch].sent)
    }

    pub fn has_sent(&self, ch: usize) -> bool {
        !self.ch[ch].sent.is_empty()
    }

    pub fn read(&mut self, off: u32, now: u64) -> u8 {
        let c = usize::from(off & 8 != 0);
        match off {
            0x01 => self.mcr,
            0x04 => self.ilr,
            0x05 => self.ivr,
            0x10 | 0x18 => self.ch[c].mr1,
            0x11 | 0x19 => self.ch[c].status(now),
            0x13 | 0x1B => self.ch[c].fifo.pop_front().unwrap_or(0),
            0x15 => self.isr(now),
            0x20 | 0x21 => self.ch[(off & 1) as usize].mr2,
            _ => 0,
        }
    }

    pub fn write(&mut self, off: u32, v: u8, now: u64) {
        let c = usize::from(off & 8 != 0);
        match off {
            0x01 => self.mcr = v,
            0x04 => self.ilr = v,
            0x05 => self.ivr = v,
            0x10 | 0x18 => self.ch[c].mr1 = v,
            0x11 | 0x19 => self.ch[c].csr = v,
            0x12 | 0x1A => self.ch[c].command(v),
            0x13 | 0x1B => {
                let ch = &mut self.ch[c];
                ch.sent.push(v);
                ch.tx_until = now + BYTE_CYCLES;
            }
            0x14 => self.acr = v,
            0x15 => self.ier = v,
            0x1E => self.op |= v,
            0x1F => self.op &= !v,
            0x20 | 0x21 => self.ch[(off & 1) as usize].mr2 = v,
            _ => {}
        }
    }
}

/// DMA channel 1: internal-request, dual-address byte transfers.
#[derive(Clone, Copy, Default)]
pub struct Dma {
    pub regs: [u16; 16],
}

impl Dma {
    const CCR: usize = 4;
    const CSR: usize = 5;

    const fn long(&self, i: usize) -> u32 {
        (self.regs[i] as u32) << 16 | self.regs[i + 1] as u32
    }

    /// Takes a started transfer as `(source, destination, bytes)`.
    pub fn take(&mut self) -> Option<(u32, u32, u32)> {
        (self.regs[Self::CCR] & 1 != 0).then(|| {
            let t = (self.long(6), self.long(8), self.long(10));
            let done = t.2;
            for (i, v) in [(6, t.0 + done), (8, t.1 + done), (10, 0)] {
                self.regs[i] = (v >> 16) as u16;
                self.regs[i + 1] = v as u16;
            }
            self.regs[Self::CCR] &= !1;
            self.regs[Self::CSR] |= 0x4000; // DONE
            t
        })
    }
}
