//! Ensoniq ESP2 (ES5511) audio signal processor.
//!
//! Written from the *ESP2 Programmer's/Hardware Specification*: 96-bit
//! microinstructions driving a 24x24 MAC, an ALU and an address generator in
//! parallel, with the documented inter-unit latencies, saturation rules and
//! condition codes. Host accesses use the same byte-wide register window the
//! MC68340 sees on the real board.

mod trace;

use trace::Traces;

pub const N_INST: usize = 300;
/// Instructions available in one 44.1 kHz period (33.8688 MHz / 4 / 44100).
pub const LINES_PER_SAMPLE: u32 = 192;

/// Samples to wait after a microcode change before compiling it again.
const SETTLE: u8 = 64;

const M24: i32 = 0xFF_FFFF;
const MAX24: i32 = 0x7F_FFFF;
const MIN24: i32 = -0x80_0000;

/// Destination index for writes that have no architectural effect.
const TRASH: u16 = 1024;
/// The register file proper has 1024 locations; compiled traces rename results
/// into the space above. Spanning the whole index type removes every bounds
/// check, and the untouched remainder costs no memory traffic.
const REGS: usize = 1 << 16;

#[inline(always)]
const fn at(a: u16) -> usize {
    a as usize
}

mod spr {
    pub const HOST_CNTL: u16 = 0x1CE;
    pub const HOST_GPR_DATA: u16 = 0x1CF;
    pub const HOST_ESP_FACE: u16 = 0x1C8;
    pub const MINUS1: u16 = 0x1CB;
    pub const ONE: u16 = 0x1CC;
    pub const HALF: u16 = 0x1CD;
    pub const MACP_LS: u16 = 0x1D0;
    pub const MACL: u16 = 0x1D1;
    pub const MACP_HC: u16 = 0x1D2;
    pub const MACH: u16 = 0x1D3;
    pub const MACRL: u16 = 0x1D4;
    pub const ALU_SHIFT: u16 = 0x1D5;
    pub const REPT_CNT: u16 = 0x1D6;
    pub const REPT_END: u16 = 0x1D7;
    pub const REPT_ST: u16 = 0x1D8;
    pub const STACK3: u16 = 0x1D9;
    pub const STACK0: u16 = 0x1DC;
    pub const PC: u16 = 0x1DD;
    pub const CMR: u16 = 0x1DE;
    pub const CCR: u16 = 0x1DF;
    pub const DOL0: u16 = 0x1EF;
    pub const DIL0: u16 = 0x1FF;
    pub const INDIRG: u16 = 0x3C4;
    pub const INDIRF: u16 = 0x3C5;
    pub const INDIRE: u16 = 0x3C6;
    pub const INDIRD: u16 = 0x3C7;
    pub const BASE0: u16 = 0x3DF;
    pub const SER0L: u16 = 0x3EF;
    pub const INDIRDEC: u16 = 0x3F0;
    pub const REF: u16 = 0x3F1;
    pub const SER_CONF: u16 = 0x3F2;
    pub const HARD_CONF: u16 = 0x3F3;
    pub const INDIRINC: u16 = 0x3F8;
    pub const INDIRECT: u16 = 0x3F9;
    pub const INDIRC: u16 = 0x3FA;
    pub const INDIRB: u16 = 0x3FB;
    pub const INDIRA: u16 = 0x3FC;
    pub const ZERO: u16 = 0x3FF;
}

mod ccr {
    pub const Z: u16 = 1;
    pub const LT: u16 = 2;
    pub const V: u16 = 4;
    pub const C: u16 = 8;
    pub const N: u16 = 0x10;
    pub const NA: u16 = 0x20;
    pub const NB: u16 = 0x40;
    /// Mask bit for the IOZ flag, which lives in the control register.
    pub const IOZ: u16 = 0x100;
    pub const NOT: u16 = 0x200;
}

mod cntl {
    pub const ESP_HALT_EN: u8 = 1;
    pub const ESP_HALT: u8 = 2;
    pub const HOST_HALT: u8 = 4;
    pub const IOZ: u8 = 8;
    pub const IOZ_EN: u8 = 0x10;
    pub const BIOZ: u8 = 0x20;
}

#[inline]
const fn sx24(v: i32) -> i32 {
    v << 8 >> 8
}
#[inline]
const fn sx52(v: i64) -> i64 {
    v << 12 >> 12
}
#[inline]
fn sat24(v: i32) -> i32 {
    v.clamp(MIN24, MAX24)
}
#[inline]
fn sat48(v: i64) -> i64 {
    v.clamp(-(1 << 47), (1 << 47) - 1)
}

/// Operand needs more than a plain register-file access.
const fn special_read(a: u16) -> bool {
    matches!(
        a,
        spr::MACL
            | spr::MACH
            | spr::PC
            | spr::CMR
            | spr::CCR
            | spr::HOST_CNTL
            | spr::REF
            | spr::INDIRECT
            | spr::INDIRINC
            | spr::INDIRDEC
    )
}
const fn special_write(a: u16) -> bool {
    matches!(
        a,
        spr::MACP_LS
            ..=spr::MACH
                | spr::PC
                | spr::CMR
                | spr::CCR
                | spr::HOST_CNTL
                | spr::INDIRECT
                | spr::INDIRINC
                | spr::INDIRDEC
    )
}
const fn sink(a: u16) -> u16 {
    match a {
        spr::ZERO | spr::REF | spr::ONE | spr::HALF | spr::MINUS1 | spr::MACRL => TRASH,
        a => a,
    }
}

/// Predecoded microinstruction.
#[derive(Clone, Copy, Default, Debug)]
struct Line {
    a: u16,
    b: u16,
    c: u16,
    d: u16,
    e: u16,
    f: u16,
    g: u16,
    alu: u8,
    mac: u8,
    shift: i8,
    agen: u8,
    /// Index of the region BASE register; SIZEM1 and END follow downwards.
    base: u16,
    latch: u16,
    flags: u16,
}

mod fl {
    pub const ALU_SKIP: u16 = 1;
    pub const MAC_SKIP: u16 = 2;
    pub const AGEN_SKIP: u16 = 4;
    pub const SP_A: u16 = 8;
    pub const SP_B: u16 = 0x10;
    pub const SP_C: u16 = 0x20;
    pub const SP_D: u16 = 0x40;
    pub const SP_E: u16 = 0x80;
    pub const SP_F: u16 = 0x100;
    pub const SP_G: u16 = 0x200;
    pub const MAC_NOP: u16 = 0x400;
    pub const ALU_NOP: u16 = 0x800;
    pub const SKIPS: u16 = ALU_SKIP | MAC_SKIP | AGEN_SKIP;
}

fn decode(w: &[u8; 12]) -> Line {
    let v = w.iter().fold(0u128, |v, &b| v << 8 | u128::from(b));
    let f = |lo: u32, n: u32| (v >> lo & ((1 << n) - 1)) as u16;
    let (a, b, c) = (f(86, 10), f(76, 10), f(66, 10));
    let (d, e, ff) = (f(50, 10), f(40, 10), f(30, 10));
    let g = f(11, 9) | 0x200;
    let (alu, mac) = (f(61, 5) as u8, f(25, 5) as u8);
    let agen = f(8, 3) as u8;
    let mut flags = 0;
    let mut set = |on: bool, bit: u16| {
        if on {
            flags |= bit;
        }
    };
    set(f(60, 1) != 0, fl::ALU_SKIP);
    set(f(20, 1) != 0, fl::MAC_SKIP);
    set(f(0, 1) != 0, fl::AGEN_SKIP);
    // The cc-class instructions and REPT use A (and REPT's B) as literals.
    set(alu < 0x1B && special_read(a), fl::SP_A);
    set(special_read(b), fl::SP_B);
    set(special_write(c), fl::SP_C);
    set(special_read(d), fl::SP_D);
    set(special_read(e), fl::SP_E);
    set(special_write(ff), fl::SP_F);
    set(special_read(g), fl::SP_G);
    set(
        d == spr::MACRL && e == spr::ONE && ff == spr::ZERO && mac == 2,
        fl::MAC_NOP,
    );
    let discard = c == spr::ZERO || c == spr::REF && b == spr::REF;
    set(alu == 0x0B && discard, fl::ALU_NOP);
    Line {
        a,
        b,
        c: sink(c),
        d,
        e,
        f: sink(ff),
        g,
        alu,
        mac,
        shift: f(21, 4) as i8 - 7,
        agen,
        base: spr::BASE0 - 3 * f(5, 3),
        latch: if matches!(agen, 1 | 3 | 5) {
            spr::DOL0
        } else {
            spr::DIL0
        } - f(1, 4),
        flags,
    }
}

/// ALU result alone, for operations whose condition codes are not needed.
#[inline(always)]
fn quick(op: u8, a: i32, b: i32) -> Option<i32> {
    Some(match op {
        0x0B => b,
        0x00 => sat24(a + b),
        0x01 => sx24(a + b),
        0x03 => sat24(b - a),
        0x04 => sx24(b - a),
        0x06 => a.max(b),
        0x07 => a.min(b),
        0x08 => a & b,
        0x09 => a | b,
        0x0A => a ^ b,
        0x0F => {
            let n = (a << 27 >> 27).clamp(-8, 8);
            if n >= 0 {
                (i64::from(b) << n).clamp(MIN24.into(), MAX24.into()) as i32
            } else {
                b >> -n
            }
        }
        _ => return None,
    })
}

/// Emulated ES5511.
#[derive(Clone)]
pub struct Esp2 {
    regs: Box<[i32; REGS]>,
    code: Box<[Line]>,
    traces: Traces,
    /// Set when microcode changed since the last flag analysis.
    stale: bool,
    /// Samples since then; traces are compiled once an upload has settled.
    settled: u8,
    raw: Box<[[u8; 12]; N_INST]>,
    /// Delay memory: 64K words of 16-bit DRAM at external address 0x600000.
    dram: Box<[i32; 0x1_0000]>,
    /// OTTO48 mix busses, seen by the program at external address 0xC00000.
    pub mix: [i32; 32],
    mac: i64,
    macp: i64,
    ccr: u16,
    cmr: u16,
    pc: u16,
    npc: u16,
    alu_dst: u16,
    alu_val: i32,
    rd_dst: u16,
    rd_val: i32,
    /// BIOZ/HALT have one line of latency; counts down to suspension.
    bioz_delay: u8,
    halt_delay: u8,
    cntl: u8,
    inst_buf: [u8; 12],
    inst_addr: u16,
    gpr_addr: u16,
    gpr_pend: Option<bool>,
    /// Double-buffered serial data: `[left, right]` for each of the 8 lines.
    pub ser_in: [[i32; 2]; 8],
    pub ser_out: [[i32; 2]; 8],
    /// Peak instruction lines executed in one sample period.
    pub peak_lines: u32,
    pub lines: u64,
}

impl Esp2 {
    #[must_use]
    #[expect(
        clippy::new_without_default,
        reason = "a powered-up chip is not a default value"
    )]
    pub fn new() -> Self {
        let mut s = Self {
            regs: vec![0; REGS]
                .into_boxed_slice()
                .try_into()
                .expect("length matches"),
            code: vec![decode(&[0; 12]); 1024].into_boxed_slice(),
            stale: true,
            settled: 0,
            traces: Traces::new(),
            raw: Box::new([[0; 12]; N_INST]),
            dram: vec![0; 0x1_0000]
                .into_boxed_slice()
                .try_into()
                .expect("length matches"),
            mix: [0; 32],
            mac: 0,
            macp: 0,
            ccr: 0,
            cmr: 0,
            pc: 0,
            npc: 1,
            alu_dst: TRASH,
            alu_val: 0,
            rd_dst: TRASH,
            rd_val: 0,
            bioz_delay: 0,
            halt_delay: 0,
            cntl: cntl::HOST_HALT,
            inst_buf: [0; 12],
            inst_addr: 0,
            gpr_addr: 0,
            gpr_pend: None,
            ser_in: [[0; 2]; 8],
            ser_out: [[0; 2]; 8],
            peak_lines: 0,
            lines: 0,
        };
        s.regs[usize::from(spr::HALF)] = 0x40_0000;
        s.regs[usize::from(spr::ONE)] = 1;
        s.regs[usize::from(spr::MINUS1)] = MIN24;
        s.regs[usize::from(spr::SER_CONF)] = 0xFFFF;
        s
    }

    /// Direct register view for diagnostics and tests.
    #[must_use]
    pub fn reg(&self, a: u16) -> i32 {
        self.regs[at(a & 0x3FF)]
    }

    #[must_use]
    pub const fn pc(&self) -> u16 {
        self.pc
    }

    #[must_use]
    pub const fn host_cntl(&self) -> u8 {
        self.cntl
    }

    /// Raw 96-bit microinstruction as loaded by the host.
    #[must_use]
    pub fn instruction(&self, addr: usize) -> [u8; 12] {
        self.raw[addr]
    }

    /// Contents of general register `n`.
    #[must_use]
    pub fn gpr(&self, n: u8) -> i32 {
        self.regs[at(n.into())]
    }

    /// The compiled form of the running program, for diagnostics.
    #[must_use]
    pub fn trace_listing(&self) -> String {
        self.traces.listing()
    }

    fn halted(&self) -> bool {
        self.cntl & cntl::HOST_HALT != 0
            || self.cntl & (cntl::ESP_HALT | cntl::ESP_HALT_EN)
                == cntl::ESP_HALT | cntl::ESP_HALT_EN
                && self.halt_delay == 0
    }

    fn suspended(&self) -> bool {
        self.cntl & cntl::BIOZ != 0 && self.bioz_delay == 0
    }

    // ---- host interface ------------------------------------------------

    pub fn host_read(&mut self, a: u32) -> u8 {
        let byte = |v: i32, i: u32| (v >> (16 - 8 * i)) as u8;
        match a & 0x1F {
            i @ 0..=0xB => self.inst_buf[i as usize],
            0xC => (self.inst_addr >> 8) as u8,
            0xD => self.inst_addr as u8,
            0xF => 2 << 1,
            i @ 0x11..=0x13 => byte(self.regs[at(spr::HOST_GPR_DATA)], i - 0x11),
            0x14 => (self.gpr_addr >> 8) as u8,
            0x15 => self.gpr_addr as u8,
            0x17 => match self.gpr_pend {
                Some(rd) => 0x80 | u8::from(rd),
                None => 0,
            },
            0x19 => self.cntl,
            i @ 0x1B..=0x1D => byte(self.regs[at(spr::HOST_ESP_FACE)], i - 0x1B),
            _ => 0,
        }
    }

    pub fn host_write(&mut self, a: u32, v: u8) {
        let set = |r: &mut i32, i: u32| {
            let sh = 16 - 8 * i;
            *r = sx24(*r & !(0xFF << sh) | i32::from(v) << sh);
        };
        match a & 0x1F {
            i @ 0..=0xB => self.inst_buf[i as usize] = v,
            0xC => self.inst_addr = self.inst_addr & 0xFF | u16::from(v & 3) << 8,
            0xD => self.inst_addr = self.inst_addr & 0x300 | u16::from(v),
            0xF if v & 0x80 != 0 => {
                let i = usize::from(self.inst_addr);
                if i < N_INST {
                    if v & 1 != 0 {
                        self.inst_buf = self.raw[i];
                    } else {
                        self.raw[i] = self.inst_buf;
                        self.code[i] = decode(&self.inst_buf);
                        self.stale = true;
                    }
                }
            }
            i @ 0x11..=0x13 => set(&mut self.regs[at(spr::HOST_GPR_DATA)], i - 0x11),
            0x14 => self.gpr_addr = self.gpr_addr & 0xFF | u16::from(v & 3) << 8,
            0x15 => self.gpr_addr = self.gpr_addr & 0x300 | u16::from(v),
            0x17 if v & 0x80 != 0 => {
                self.gpr_pend = Some(v & 1 != 0);
                if self.halted() || self.suspended() {
                    self.service_host();
                }
            }
            0x19 => {
                self.cntl = v & 0x7F;
                // IOZ and BIOZ high together reset each other.
                if self.cntl & (cntl::IOZ | cntl::BIOZ) == cntl::IOZ | cntl::BIOZ {
                    self.cntl &= !(cntl::IOZ | cntl::BIOZ);
                }
                if self.halted() {
                    self.flush();
                    self.service_host();
                }
            }
            i @ 0x1B..=0x1D => set(&mut self.regs[at(spr::HOST_ESP_FACE)], i - 0x1B),
            _ => {}
        }
    }

    /// Executes a pending host register transfer (the ALU `HOST` operation).
    fn service_host(&mut self) {
        let Some(read) = self.gpr_pend.take() else {
            return;
        };
        let a = self.gpr_addr;
        if read {
            let v = if special_read(a) {
                self.read_special(a, spr::INDIRB, false)
            } else {
                self.regs[at(a)]
            };
            self.regs[at(spr::HOST_GPR_DATA)] = v;
        } else {
            let v = self.regs[at(spr::HOST_GPR_DATA)];
            if a == spr::PC {
                self.pc = v as u16 & 0x3FF;
                self.npc = (self.pc + 1) & 0x3FF;
            } else {
                self.write_reg(a, v);
            }
        }
    }

    // ---- register file -------------------------------------------------

    #[cold]
    fn read_special(&mut self, a: u16, ptr: u16, step: bool) -> i32 {
        match a {
            spr::MACH => sx24((self.mac >> 24) as i32),
            spr::MACL => sx24(self.mac as i32),
            spr::PC => i32::from(self.pc),
            spr::CMR => i32::from(self.cmr),
            spr::CCR => i32::from(self.ccr) | i32::from(self.cntl & cntl::IOZ) << 5,
            spr::HOST_CNTL => i32::from(self.cntl),
            spr::INDIRECT | spr::INDIRINC | spr::INDIRDEC => {
                let t = self.deref(a, ptr, step);
                if special_read(t) && !matches!(t, spr::INDIRECT | spr::INDIRINC | spr::INDIRDEC) {
                    self.read_special(t, ptr, false)
                } else {
                    self.regs[at(t)]
                }
            }
            _ => 0,
        }
    }

    /// Resolves an indirect operand through pointer register `ptr`.
    fn deref(&mut self, a: u16, ptr: u16, step: bool) -> u16 {
        let p = &mut self.regs[at(ptr)];
        let t = *p as u16 & 0x3FF;
        if step {
            match a {
                spr::INDIRINC => *p = i32::from((t + 1) & 0x3FF),
                spr::INDIRDEC => *p = i32::from(t.wrapping_sub(1) & 0x3FF),
                _ => {}
            }
        }
        t
    }

    fn write_reg(&mut self, a: u16, v: i32) {
        match a {
            spr::MACP_LS..=spr::MACH => self.macp = preload(self.macp, a, v),
            spr::CCR => self.ccr = v as u16 & 0x7F,
            spr::CMR => self.cmr = v as u16 & 0x3FF,
            spr::PC => self.npc = v as u16 & 0x3FF,
            spr::HOST_CNTL => {
                let w = v as u8;
                if w & !self.cntl & cntl::ESP_HALT != 0 {
                    self.halt_delay = 1;
                }
                self.cntl =
                    self.cntl & !(cntl::ESP_HALT | cntl::IOZ) | w & (cntl::ESP_HALT | cntl::IOZ);
            }
            _ => self.regs[at(sink(a))] = v,
        }
    }

    /// Lets in-flight results land; there is ample time during suspension.
    fn flush(&mut self) {
        let (dst, v) = (core::mem::replace(&mut self.alu_dst, TRASH), self.alu_val);
        if dst != TRASH {
            self.write_reg(dst, v);
        }
        self.regs[at(self.rd_dst)] = self.rd_val;
        self.rd_dst = TRASH;
    }

    // ---- execution -----------------------------------------------------

    /// Runs one 44.1 kHz period: exchanges serial data, raises IOZ and executes
    /// until the program suspends on `BIOZ` or the instruction budget runs out.
    pub fn sample(&mut self) {
        let conf = self.regs[at(spr::SER_CONF)] as u32;
        for line in 0..8u16 {
            let l = usize::from(spr::SER0L - 2 * line);
            let i = usize::from(line);
            if conf >> (8 + line) & 1 == 0 {
                self.ser_out[i] = [self.regs[l], self.regs[l - 1]];
            } else {
                self.ser_out[i] = [0; 2];
                [self.regs[l], self.regs[l - 1]] = self.ser_in[i];
            }
        }
        if self.cntl & cntl::IOZ_EN != 0 {
            self.cntl |= cntl::IOZ;
        }
        if self.halted() {
            self.service_host();
            return;
        }
        if self.suspended() {
            if self.cntl & cntl::IOZ == 0 {
                return;
            }
            self.cntl &= !(cntl::IOZ | cntl::BIOZ);
        }
        if self.stale {
            self.traces.clear();
            self.stale = false;
            self.settled = 0;
        }
        self.settled = self.settled.saturating_add(1);
        let compiled = self.settled > SETTLE && self.gpr_pend.is_none();
        let mut n = 0;
        let code = core::mem::take(&mut self.code);
        let mut traces = core::mem::replace(&mut self.traces, Traces::idle());
        while n < LINES_PER_SAMPLE {
            if compiled
                && self.npc == self.pc + 1
                && self.bioz_delay | self.halt_delay == 0
                && self.regs[at(spr::REPT_CNT)] == 0
                && let Some(t) = traces.get(&code, self.pc, (self.alu_dst, self.rd_dst))
                && n + u32::from(t.lines) <= LINES_PER_SAMPLE
            {
                self.run_trace(&t, &mut traces);
                n += u32::from(t.lines);
                continue;
            }
            self.line(&code[usize::from(self.pc & 0x3FF)]);
            n += 1;
            if self.halt_delay | self.bioz_delay != 0 && self.check_suspend() {
                break;
            }
        }
        self.code = code;
        self.traces = traces;
        self.lines += u64::from(n);
        self.peak_lines = self.peak_lines.max(n);
    }

    #[cold]
    fn check_suspend(&mut self) -> bool {
        // Delay counts 2 -> 1 on the issuing line, 1 -> 0 on the latent line.
        if self.halt_delay > 0 {
            self.halt_delay -= 1;
            if self.halt_delay == 0 && self.halted() {
                self.flush();
                self.service_host();
                return true;
            }
        }
        if self.bioz_delay > 0 {
            self.bioz_delay -= 1;
            if self.bioz_delay == 0 {
                if self.cntl & cntl::IOZ != 0 {
                    self.cntl &= !(cntl::IOZ | cntl::BIOZ);
                } else if self.cntl & cntl::BIOZ != 0 {
                    self.flush();
                    self.service_host();
                    return true;
                }
            }
        }
        false
    }

    #[inline]
    fn skip(&self, cond: bool) -> bool {
        cond && skips(self.ccr, self.cntl, self.cmr)
    }

    #[inline(always)]
    fn line(&mut self, l: &Line) {
        let here = self.pc;
        let next = self.npc;
        let mut after = (next + 1) & 0x3FF;
        let has = |b: u16| l.flags & b != 0;
        if l.alu >= 0x1B && l.alu != 0x1F {
            self.cmr = l.a; // cc-class: unconditional, effective on this line
        }

        // MAC and AGEN operands are fetched before the previous ALU result lands.
        // Their skip decision, however, uses condition codes already committed.
        let nop_mac = has(fl::MAC_NOP);
        let (d, e) = if nop_mac {
            (0, 0)
        } else {
            let step = !self.skip(has(fl::MAC_SKIP));
            let d = if has(fl::SP_D) {
                self.read_special(l.d, spr::INDIRD, step)
            } else {
                self.regs[at(l.d)]
            };
            let e = if has(fl::SP_E) {
                self.read_special(l.e, spr::INDIRE, step)
            } else {
                self.regs[at(l.e)]
            };
            (d, e)
        };
        let macp = self.macp;
        let aor = if l.agen == 6 {
            0
        } else if has(fl::SP_G) {
            let step = !self.skip(has(fl::AGEN_SKIP));
            self.read_special(l.g, spr::INDIRG, step)
        } else {
            self.regs[at(l.g)]
        };

        // Previous line's ALU result.
        if self.alu_dst != TRASH {
            let (dst, v) = (self.alu_dst, self.alu_val);
            self.alu_dst = TRASH;
            if special_write(dst) {
                self.write_reg(dst, v);
            } else {
                self.regs[at(dst)] = v;
            }
        }

        let (skip_alu, skip_mac, skip_agen) = if l.flags & fl::SKIPS == 0 {
            (false, false, false)
        } else {
            let no = self.skip(true);
            (
                no && has(fl::ALU_SKIP),
                no && has(fl::MAC_SKIP),
                no && has(fl::AGEN_SKIP),
            )
        };

        // ALU.
        if !has(fl::ALU_NOP) {
            after = self.alu(l, next, after, skip_alu);
        }

        // MAC result.
        if !nop_mac && !skip_mac {
            self.mac_op(l, d, e, macp);
        }

        // AGEN: the bus cycle completes one line later, so reads are visible
        // two lines after issue.
        let (rd_dst, rd_val) = (self.rd_dst, self.rd_val);
        self.rd_dst = TRASH;
        if l.agen != 6 && !skip_agen {
            self.agen(l, aor);
        }
        self.regs[at(rd_dst)] = rd_val;

        // Sequencing, including the zero-overhead REPT loop.
        let cnt = self.regs[at(spr::REPT_CNT)];
        if cnt != 0 && i32::from(here) == self.regs[at(spr::REPT_END)] {
            self.regs[at(spr::REPT_CNT)] = sx24(cnt - 1);
            self.pc = self.regs[at(spr::REPT_ST)] as u16 & 0x3FF;
            self.npc = (self.pc + 1) & 0x3FF;
        } else {
            self.pc = next;
            self.npc = after;
        }
    }

    #[inline(always)]
    fn mac_op(&mut self, l: &Line, d: i32, e: i32, macp: i64) {
        let Some((sum, out)) = multiply(l.mac, l.shift, d, e, self.mac, macp) else {
            return;
        };
        if l.mac & 2 == 0 {
            self.mac = sum;
        }
        self.regs[at(spr::MACRL)] = sx24(out as i32);
        let hi = (out >> 24) as i32;
        if l.flags & fl::SP_F != 0 {
            let dst = if matches!(l.f, spr::INDIRECT | spr::INDIRINC | spr::INDIRDEC) {
                self.deref(l.f, spr::INDIRF, true)
            } else {
                l.f
            };
            self.write_reg(dst, hi);
        } else {
            self.regs[at(l.f)] = hi;
        }
    }

    #[inline(always)]
    fn agen(&mut self, l: &Line, aor: i32) {
        let addr = Region::new(&self.regs, l.base, u8::from(matches!(l.agen, 4 | 5))).address(aor);
        match l.agen {
            0 | 2 | 4 => {
                (self.rd_dst, self.rd_val) = (l.latch, external(&self.dram, &self.mix, addr))
            }
            1 | 3 | 5 => {
                let v = rounded(self.regs[at(l.latch)], self.regs[at(spr::HARD_CONF)]);
                store(&mut self.dram, &mut self.mix, addr, v);
            }
            _ => {}
        }
        if matches!(l.agen, 2 | 3 | 7) {
            self.regs[at(l.base)] = sx24(addr as i32);
        }
    }

    /// Executes the ALU field and returns the PC of the second queued line.
    #[inline(always)]
    fn alu(&mut self, l: &Line, next: u16, after: u16, skip: bool) -> u16 {
        let a = if l.flags & fl::SP_A != 0 {
            self.read_special(l.a, spr::INDIRA, !skip)
        } else {
            self.regs[at(l.a)]
        };
        let b = if l.flags & fl::SP_B != 0 {
            self.read_special(l.b, spr::INDIRB, !skip)
        } else {
            self.regs[at(l.b)]
        };
        if skip {
            return after;
        }
        let mut goto = after;
        if l.alu < 0x18 || l.alu == 0x1A {
            (self.alu_val, self.ccr) =
                compute(l.alu, a, b, self.ccr, self.regs[at(spr::ALU_SHIFT)]);
        } else {
            self.alu_val = b;
            match l.alu {
                0x18 => self.service_host(),
                0x19 => {
                    if self.cntl & cntl::IOZ != 0 {
                        self.cntl &= !cntl::IOZ;
                    } else {
                        self.cntl |= cntl::BIOZ;
                    }
                    self.bioz_delay = 2;
                }
                0x1C => goto = l.b,
                0x1D => {
                    goto = l.b;
                    let (s3, s0) = (usize::from(spr::STACK3), usize::from(spr::STACK0));
                    self.regs.copy_within(s3 + 1..=s0, s3);
                    self.regs[s0] = i32::from(after);
                }
                0x1E => {
                    let (s3, s0) = (usize::from(spr::STACK3), usize::from(spr::STACK0));
                    goto = self.regs[s0] as u16 & 0x3FF;
                    self.regs.copy_within(s3..s0, s3 + 1);
                }
                0x1F => {
                    self.regs[at(spr::REPT_END)] = i32::from(l.a);
                    self.regs[at(spr::REPT_ST)] = i32::from(next);
                    self.regs[at(spr::REPT_CNT)] = i32::from(l.b);
                }
                _ => {}
            }
        }
        self.alu_dst = if l.flags & fl::SP_C != 0
            && matches!(l.c, spr::INDIRECT | spr::INDIRINC | spr::INDIRDEC)
        {
            sink(self.deref(l.c, spr::INDIRC, true))
        } else {
            l.c
        };
        goto
    }
}

/// Whether a conditional unit is skipped under condition mask `cmr`.
#[inline]
const fn skips(flags: u16, cntl: u8, cmr: u16) -> bool {
    let flags = if cntl & cntl::IOZ != 0 {
        flags | ccr::IOZ
    } else {
        flags
    };
    (flags & cmr & 0x1FF != 0) != (cmr & ccr::NOT != 0)
}

/// Multiplier operations that shift the 48-bit seed instead of the result.
fn shifted_seed(negate: bool, by: i8, d: i32, e: i32, seed: i64) -> (i64, i64) {
    let p = (i64::from(d) * i64::from(e)) << 1;
    let sum =
        sx52(sx52(if by >= 0 { seed << by } else { seed >> -by }) + if negate { -p } else { p });
    (sum, sat48(sum))
}

/// Runs the multiplier-accumulator. Returns the new sum and the shifted,
/// saturated 48-bit output, or `None` for reserved operations.
#[inline(always)]
fn multiply(code: u8, by: i8, d: i32, e: i32, mac: i64, macp: i64) -> Option<(i64, i64)> {
    let p = (i64::from(d) * i64::from(e)) << 1;
    let p = if code & 1 != 0 { -p } else { p };
    let shift = |v: i64| if by >= 0 { v << by } else { v >> -by };
    let seed = match code >> 2 {
        0 => 0,
        1 => macp,
        2 => mac,
        5 => return Some(shifted_seed(code & 1 != 0, by, d, e, macp)),
        6 => return Some(shifted_seed(code & 1 != 0, by, d, e, mac)),
        _ => return None,
    };
    let sum = sx52(seed + p);
    Some((sum, sat48(shift(sum))))
}

/// Accumulator preload value after writing `v` to one of its registers.
#[inline(always)]
fn preload(macp: i64, reg: u16, v: i32) -> i64 {
    let hi = i64::from(v) << 24;
    match reg {
        spr::MACH => hi | macp & 0xFF_FFFF,
        spr::MACP_HC => hi,
        spr::MACL => macp & !0xFF_FFFF | i64::from(v & M24),
        _ => i64::from(v),
    }
}

/// An external memory region: BASE, SIZEM1 and END, plus a constant offset.
struct Region {
    base: u32,
    size: u32,
    end: u32,
}

impl Region {
    #[inline(always)]
    fn new(regs: &[i32; REGS], base: u16, plus: u8) -> Self {
        let u = |r: u16| (regs[at(r)] & M24) as u32;
        Self {
            base: u(base) + u32::from(plus),
            size: u(base - 1) + 1,
            end: u(base - 2),
        }
    }

    /// External address of `offset`, wrapped once at the region end.
    #[inline(always)]
    const fn address(&self, offset: i32) -> u32 {
        let addr = (offset & M24) as u32 + self.base;
        (if addr > self.end {
            addr.wrapping_sub(self.size)
        } else {
            addr
        }) & M24 as u32
    }
}

#[inline(always)]
fn external(dram: &[i32; 0x1_0000], mix: &[i32; 32], addr: u32) -> i32 {
    let i = addr as usize & 0xFFFF;
    match addr >> 16 {
        0x60 => dram[i],
        0xC0 => mix[i & 31],
        _ => 0,
    }
}

#[inline(always)]
fn store(dram: &mut [i32; 0x1_0000], mix: &mut [i32; 32], addr: u32, v: i32) {
    let i = addr as usize & 0xFFFF;
    match addr >> 16 {
        0x60 => dram[i] = v,
        0xC0 => mix[i & 31] = v,
        _ => {}
    }
}

/// Memory write data in the width selected by the hardware configuration.
#[inline(always)]
const fn rounded(v: i32, conf: i32) -> i32 {
    match conf >> 11 & 3 {
        0 | 2 => v,
        // Magnitude truncation to 16 bits, then to 24 bits.
        1 if v < 0 => (v + 0x100) & !0xFF,
        1 => v & !0xFF,
        _ => v + (v < 0) as i32,
    }
}

/// ALU result and condition codes of a non-control operation.
#[inline(always)]
fn compute(op: u8, a: i32, b: i32, old: u16, shift: i32) -> (i32, u16) {
    let bit = |on: bool, f: u16| if on { f } else { 0 };
    let sign = |a: i32, b: i32| bit(a < 0, ccr::NA) | bit(b < 0, ccr::NB);
    let nz = |r: i32| bit(r < 0, ccr::N) | bit(r == 0, ccr::Z);
    // Flags of a 25-bit adder result: LT is the true sign, V is overflow.
    let vlt = |s: i32| bit(s != sx24(s), ccr::V) | bit(s < 0, ccr::LT);
    let cy = |c: bool| bit(c, ccr::C);
    let uns = |v: i32| v as u32 & M24 as u32;
    let carry = i32::from(old & ccr::C != 0);
    let amount = |v: i32| (v << 27 >> 27).clamp(-8, 8);
    match op {
        0x00..=0x02 => {
            let ci = if op == 2 { carry } else { 0 };
            let s = a + b + ci;
            let r = if op == 1 { sx24(s) } else { sat24(s) };
            let c = uns(a) + uns(b) + ci as u32 > M24 as u32;
            (r, sign(a, b) | nz(r) | vlt(s) | cy(c))
        }
        0x03 | 0x04 | 0x05 | 0x1A => {
            let (x, y) = if op == 0x1A { (a, b) } else { (b, a) };
            let bi = if op == 5 { carry } else { 0 };
            let s = x - y - bi;
            let r = if op == 4 { sx24(s) } else { sat24(s) };
            (
                r,
                sign(a, b) | nz(r) | vlt(s) | cy(uns(x) < uns(y) + bi as u32),
            )
        }
        0x06 | 0x07 | 0x17 => {
            let s = a - b;
            let min = if op == 0x17 {
                old & ccr::NA == 0
            } else {
                op == 7
            };
            let r = if min { a.min(b) } else { a.max(b) };
            let ab = if op == 0x17 {
                old & (ccr::NA | ccr::NB)
            } else {
                sign(a, b)
            };
            let f = vlt(s) | cy(uns(a) < uns(b)) | bit(s == 0, ccr::Z);
            (r, ab | f | bit(r < 0, ccr::N))
        }
        0x08..=0x0A => {
            let r = match op {
                8 => a & b,
                9 => a | b,
                _ => a ^ b,
            };
            (r, old & (ccr::C | ccr::V | ccr::LT) | sign(a, b) | nz(r))
        }
        0x0C => {
            let (r, f) = if b < 0 {
                (sat24(a - b), vlt(a - b))
            } else {
                (b, 0)
            };
            (r, old & ccr::C | sign(a, b) | nz(r) | f)
        }
        0x0D => {
            let s = a + b;
            let r = s >> 1;
            (
                r,
                old & (ccr::C | ccr::LT) | sign(a, b) | nz(r) | vlt(s) & ccr::V,
            )
        }
        0x0E => {
            let s = b - a;
            let t = sat24(s);
            let r = if t < 0 { !t } else { t };
            let n = bit(sx24(s) < 0, ccr::N);
            (
                r,
                sign(a, b) | n | nz(r) & ccr::Z | vlt(s) | cy(uns(b) < uns(a)),
            )
        }
        0x0F | 0x11 => {
            let double = op == 0x11;
            let n = amount(if double { shift } else { a });
            let low = if double { i64::from(uns(a)) } else { 0 };
            let wide = i64::from(b) << 24 | low;
            let w = if n >= 0 { wide << n } else { wide >> -n };
            let out = sat48(w);
            let r = (out >> 24) as i32;
            let c = match n {
                0 => b < 0,
                1.. => b >> (24 - n) & 1 != 0,
                _ => b >> (-n - 1) & 1 != 0,
            };
            (
                r,
                old & ccr::LT | sign(a, b) | nz(r) | cy(c) | bit(out != w, ccr::V),
            )
        }
        0x10 | 0x12..=0x14 => {
            let double = op != 0x10;
            let n = amount(if double { shift } else { a });
            let wide = if double {
                i64::from(uns(b)) << 24 | i64::from(uns(a))
            } else {
                i64::from(uns(b)) << 24
            };
            let wide = if op == 0x12 { wide << 16 >> 16 } else { wide };
            let w = if n >= 0 { wide << n } else { wide >> -n };
            let high = matches!(op, 0x10 | 0x13);
            let mut r = sx24((if high { w >> 24 } else { w }) as i32);
            let src = if high { b } else { a };
            let c = match n {
                0 => !high && b & 1 != 0,
                1.. => src >> (24 - n) & 1 != 0,
                _ => src >> (-n - 1) & 1 != 0,
            };
            if op == 0x12 && old & ccr::V != 0 {
                r = if old & ccr::N != 0 { 0 } else { -1 };
            }
            (r, old & (ccr::V | ccr::LT) | sign(a, b) | nz(r) | cy(c))
        }
        0x15 | 0x16 => {
            let rev = uns(b).reverse_bits() >> 8;
            let rev = if op == 0x16 {
                rev >> 1 & 0x55_5555 | rev << 1 & 0xAA_AAAA
            } else {
                rev
            };
            let r = sx24(rev as i32);
            (r, old & (ccr::C | ccr::V | ccr::LT) | sign(a, b) | nz(r))
        }
        // MOV leaves the condition codes alone.
        _ => (b, old),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One instruction word against the field layout in the ESP2 specification.
    #[test]
    fn decodes_the_microinstruction_fields() {
        let l = decode(&[
            0xFF, 0xCF, 0x82, 0x09, 0x67, 0x51, 0xCC, 0xFF, 0xC4, 0xC7, 0xF8, 0x40,
        ]);
        assert_eq!((l.a, l.b, l.c, l.alu), (0x3FF, 0x0F8, 0x082, 0x0B));
        assert_eq!((l.d, l.e, l.mac), (0x1D4, 0x1CC, 0x02));
        assert_eq!((l.f, l.shift), (TRASH, -1), "$3FF is not writable");
        assert_eq!((l.g, l.agen), (0x2FF, 0));
        assert_eq!((l.base, l.latch), (spr::BASE0 - 6, spr::DIL0));
        assert_eq!(l.flags & fl::SKIPS, 0);
    }
}
