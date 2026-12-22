//! Motorola CPU32 core (the CPU inside the MC68340).
//!
//! Implements the 68010 instruction set plus the CPU32 additions the MC68340
//! provides: long branches, 32-bit multiply/divide, scaled and full-format
//! indexing, `extb`, `rtd`, `chk2`/`cmp2`, `trapcc`, `movec`/`moves` and the
//! `tbl` interpolation instructions. Unknown opcodes take the architectural
//! illegal-instruction exception and are counted in [`Cpu::illegal`].
//!
//! Cycle counts are approximate: they are derived from bus accesses and a small
//! number of internal-operation costs, not from the CPU32 overlap tables.

/// Memory and peripheral interface seen by the CPU.
pub trait Bus {
    fn fetch(&mut self, addr: u32) -> u16;
    fn r8(&mut self, addr: u32) -> u8;
    fn r16(&mut self, addr: u32) -> u16;
    fn r32(&mut self, addr: u32) -> u32;
    fn w8(&mut self, addr: u32, v: u8);
    fn w16(&mut self, addr: u32, v: u16);
    fn w32(&mut self, addr: u32, v: u32);
}

/// Clocks per 16-bit bus access: the MC68340's normal cycle without wait
/// states. Its two-clock "fast termination" needs memory far quicker than the
/// flash of the time. The chip-select setup that would settle this lives in the
/// boot sector, which Ensoniq's update file does not contain.
const BUS_CYCLE: u64 = 3;

const C: u16 = 1;
const V: u16 = 2;
const Z: u16 = 4;
const N: u16 = 8;
const X: u16 = 16;
const S: u16 = 0x2000;
const T: u16 = 0xC000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sz {
    B,
    W,
    L,
}

impl Sz {
    const fn bytes(self) -> u32 {
        match self {
            Sz::B => 1,
            Sz::W => 2,
            Sz::L => 4,
        }
    }
    const fn bits(self) -> u32 {
        self.bytes() * 8
    }
    const fn mask(self) -> u32 {
        match self {
            Sz::B => 0xFF,
            Sz::W => 0xFFFF,
            Sz::L => 0xFFFF_FFFF,
        }
    }
    const fn msb(self) -> u32 {
        1 << (self.bits() - 1)
    }
    const fn sext(self, v: u32) -> u32 {
        match self {
            Sz::B => v as u8 as i8 as i32 as u32,
            Sz::W => v as u16 as i16 as i32 as u32,
            Sz::L => v,
        }
    }
    /// Size field in bits 7:6 of most opcodes.
    const fn from_bits(b: u16) -> Option<Self> {
        match b & 3 {
            0 => Some(Sz::B),
            1 => Some(Sz::W),
            2 => Some(Sz::L),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Ea {
    D(usize),
    A(usize),
    M(u32),
    I(u32),
}

/// For each condition code, the set of NZVC values that satisfy it.
const CONDITIONS: [u16; 16] = {
    let mut t = [0; 16];
    let mut f = 0u16;
    while f < 16 {
        let (c, v, z, n) = (f & C != 0, f & V != 0, f & Z != 0, f & N != 0);
        let holds = [
            true,
            false,
            !c && !z,
            c || z,
            !c,
            c,
            !z,
            z,
            !v,
            v,
            !n,
            n,
            n == v,
            n != v,
            !z && n == v,
            z || n != v,
        ];
        let mut cc = 0;
        while cc < 16 {
            t[cc] |= (holds[cc] as u16) << f;
            cc += 1;
        }
        f += 1;
    }
    t
};

/// Instruction handlers, one per opcode class.
///
/// Each entry is the ordinary implementation compiled with the size, direction
/// and addressing-mode bits known. There is a single definition of every
/// instruction and hardly any decoding left to do at run time.
struct Handlers<B>(core::marker::PhantomData<B>);

type Handler<B> = fn(&mut Cpu, &mut B, u16) -> Option<()>;

/// Fixes the opcode bits a table index stands for: 8:6 and 5:3.
#[inline(always)]
const fn known(op: u16, i: u16) -> u16 {
    op & !0x1F8 | i << 3
}

/// One row of 64 handlers for an instruction group.
macro_rules! row {
    ($call:expr) => { row!(@cells $call,
        0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31
        32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63) };
    (@cells $call:expr, $($i:literal)*) => { [$({
        let f: Handler<B> = |cpu, bus, op| $call(cpu, bus, known(op, $i));
        f
    }),*] };
}

impl<B: Bus + 'static> Handlers<B> {
    const ROWS: [[Handler<B>; 64]; 16] = [
        [Cpu::group0; 64],
        row!(|c: &mut Cpu, b, op| c.mov(b, op, Sz::B)),
        row!(|c: &mut Cpu, b, op| c.mov(b, op, Sz::L)),
        row!(|c: &mut Cpu, b, op| c.mov(b, op, Sz::W)),
        row!(Cpu::group4_hot),
        row!(Cpu::group5),
        [Cpu::branch; 64],
        [Cpu::moveq; 64],
        row!(Cpu::group8),
        row!(Cpu::addsub),
        [|_, _, _| None; 64],
        row!(Cpu::group_b),
        row!(Cpu::group_c),
        row!(Cpu::addsub),
        [Cpu::shift; 64],
        [Cpu::group_f; 64],
    ];

    const fn flat() -> [Handler<B>; 1024] {
        let mut t = [Self::ROWS[0][0]; 1024];
        let mut i = 0;
        while i < 1024 {
            t[i] = Self::ROWS[i / 64][i % 64];
            i += 1;
        }
        t
    }

    #[inline(always)]
    fn find(op: u16) -> Handler<B> {
        (const { &Self::flat() as &'static [Handler<B>; 1024] })
            [usize::from(op >> 6 & 0x3C0 | op >> 3 & 0x3F)]
    }
}

/// Architectural state of the CPU32.
#[derive(Clone)]
pub struct Cpu {
    pub d: [u32; 8],
    pub a: [u32; 8],
    pub pc: u32,
    sr: u16,
    /// The inactive stack pointer (USP while in supervisor mode).
    other_sp: u32,
    pub vbr: u32,
    sfc: u32,
    dfc: u32,
    /// Set by `STOP`/`LPSTOP` until an interrupt arrives.
    pub stopped: bool,
    pub cycles: u64,
    /// Number of illegal/unimplemented opcodes executed, and the last PC.
    pub illegal: u64,
    pub last_illegal_pc: u32,
    /// Interrupt level currently requested by the peripherals, and its vector.
    pub irq_level: u8,
    pub irq_vector: u8,
    op_pc: u32,
    /// Set when the interrupt mask or the stop state may have changed.
    recheck: bool,
}

impl Default for Cpu {
    fn default() -> Self {
        Self::new()
    }
}

impl Cpu {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            d: [0; 8],
            a: [0; 8],
            pc: 0,
            sr: 0x2700,
            other_sp: 0,
            vbr: 0,
            sfc: 0,
            dfc: 0,
            stopped: false,
            cycles: 0,
            illegal: 0,
            last_illegal_pc: 0,
            irq_level: 0,
            irq_vector: 0,
            op_pc: 0,
            recheck: true,
        }
    }

    /// Hardware reset: loads SSP and PC from vectors 0 and 1.
    pub fn reset(&mut self, bus: &mut impl Bus) {
        *self = Self {
            cycles: self.cycles,
            ..Self::new()
        };
        self.a[7] = bus.r32(0);
        self.pc = bus.r32(4);
    }

    #[must_use]
    pub const fn sr(&self) -> u16 {
        self.sr
    }

    fn set_sr(&mut self, v: u16) {
        let v = v & 0xF71F;
        if (v ^ self.sr) & S != 0 {
            core::mem::swap(&mut self.a[7], &mut self.other_sp);
        }
        self.sr = v;
        self.recheck = true;
    }

    #[inline(always)]
    fn ext(&mut self, bus: &mut impl Bus) -> u16 {
        let w = bus.fetch(self.pc);
        self.pc = self.pc.wrapping_add(2);
        self.cycles += BUS_CYCLE;
        w
    }

    #[inline]
    fn ext32(&mut self, bus: &mut impl Bus) -> u32 {
        let h = u32::from(self.ext(bus));
        h << 16 | u32::from(self.ext(bus))
    }

    #[inline(always)]
    fn read(&mut self, bus: &mut impl Bus, addr: u32, sz: Sz) -> u32 {
        match sz {
            Sz::B => {
                self.cycles += BUS_CYCLE;
                u32::from(bus.r8(addr))
            }
            Sz::W => {
                self.cycles += BUS_CYCLE;
                u32::from(bus.r16(addr))
            }
            Sz::L => {
                self.cycles += 2 * BUS_CYCLE;
                bus.r32(addr)
            }
        }
    }

    #[inline(always)]
    fn write(&mut self, bus: &mut impl Bus, addr: u32, sz: Sz, v: u32) {
        match sz {
            Sz::B => {
                self.cycles += BUS_CYCLE;
                bus.w8(addr, v as u8);
            }
            Sz::W => {
                self.cycles += BUS_CYCLE;
                bus.w16(addr, v as u16);
            }
            Sz::L => {
                self.cycles += 2 * BUS_CYCLE;
                bus.w32(addr, v);
            }
        }
    }

    fn push32(&mut self, bus: &mut impl Bus, v: u32) {
        self.a[7] = self.a[7].wrapping_sub(4);
        self.write(bus, self.a[7], Sz::L, v);
    }

    fn push16(&mut self, bus: &mut impl Bus, v: u16) {
        self.a[7] = self.a[7].wrapping_sub(2);
        self.write(bus, self.a[7], Sz::W, u32::from(v));
    }

    fn pop32(&mut self, bus: &mut impl Bus) -> u32 {
        let v = self.read(bus, self.a[7], Sz::L);
        self.a[7] = self.a[7].wrapping_add(4);
        v
    }

    /// Indexed effective address (brief and full extension formats).
    fn index(&mut self, bus: &mut impl Bus, base: u32) -> u32 {
        let w = self.ext(bus);
        let r = usize::from(w >> 12 & 7);
        let reg = if w & 0x8000 != 0 {
            self.a[r]
        } else {
            self.d[r]
        };
        let idx = if w & 0x800 != 0 { reg } else { Sz::W.sext(reg) } << (w >> 9 & 3);
        self.cycles += 2;
        if w & 0x100 == 0 {
            return base
                .wrapping_add(idx)
                .wrapping_add(Sz::B.sext(u32::from(w)));
        }
        let base = if w & 0x80 != 0 { 0 } else { base };
        let idx = if w & 0x40 != 0 { 0 } else { idx };
        let bd = match w >> 4 & 3 {
            2 => Sz::W.sext(u32::from(self.ext(bus))),
            3 => self.ext32(bus),
            _ => 0,
        };
        base.wrapping_add(bd).wrapping_add(idx)
    }

    #[inline(always)]
    fn ea(&mut self, bus: &mut impl Bus, mode: u16, reg: u16, sz: Sz) -> Option<Ea> {
        let r = usize::from(reg & 7);
        let step = if r == 7 && sz == Sz::B { 2 } else { sz.bytes() };
        Some(match mode & 7 {
            0 => Ea::D(r),
            1 => Ea::A(r),
            2 => Ea::M(self.a[r]),
            3 => {
                let a = self.a[r];
                self.a[r] = a.wrapping_add(step);
                Ea::M(a)
            }
            4 => {
                self.a[r] = self.a[r].wrapping_sub(step);
                Ea::M(self.a[r])
            }
            5 => {
                let disp = Sz::W.sext(u32::from(self.ext(bus)));
                Ea::M(self.a[r].wrapping_add(disp))
            }
            6 => Ea::M(self.index(bus, self.a[r])),
            _ => match reg & 7 {
                0 => Ea::M(Sz::W.sext(u32::from(self.ext(bus)))),
                1 => Ea::M(self.ext32(bus)),
                2 => {
                    let base = self.pc;
                    Ea::M(base.wrapping_add(Sz::W.sext(u32::from(self.ext(bus)))))
                }
                3 => {
                    let base = self.pc;
                    Ea::M(self.index(bus, base))
                }
                4 => Ea::I(match sz {
                    Sz::L => self.ext32(bus),
                    _ => u32::from(self.ext(bus)) & sz.mask(),
                }),
                _ => return None,
            },
        })
    }

    /// Effective address restricted to control modes; yields the address only.
    #[inline(always)]
    fn ea_ctl(&mut self, bus: &mut impl Bus, op: u16) -> Option<u32> {
        if matches!(op >> 3 & 7, 0 | 1 | 3 | 4) {
            return None;
        }
        match self.ea(bus, op >> 3, op, Sz::L)? {
            Ea::M(a) => Some(a),
            _ => None,
        }
    }

    #[inline(always)]
    fn get(&mut self, bus: &mut impl Bus, ea: Ea, sz: Sz) -> u32 {
        match ea {
            Ea::D(r) => self.d[r] & sz.mask(),
            Ea::A(r) => self.a[r] & sz.mask(),
            Ea::M(a) => self.read(bus, a, sz),
            Ea::I(v) => v,
        }
    }

    #[inline(always)]
    fn put(&mut self, bus: &mut impl Bus, ea: Ea, sz: Sz, v: u32) {
        match ea {
            Ea::D(r) => self.d[r] = self.d[r] & !sz.mask() | v & sz.mask(),
            Ea::A(r) => self.a[r] = sz.sext(v),
            Ea::M(a) => self.write(bus, a, sz, v & sz.mask()),
            Ea::I(_) => {}
        }
    }

    #[inline(always)]
    fn flag(&mut self, f: u16, on: bool) {
        self.sr = if on { self.sr | f } else { self.sr & !f };
    }

    #[inline(always)]
    fn nz(&mut self, v: u32, sz: Sz) {
        self.sr &= !(N | Z | V | C);
        if v & sz.mask() == 0 {
            self.sr |= Z;
        }
        if v & sz.msb() != 0 {
            self.sr |= N;
        }
    }

    #[inline(always)]
    fn add(&mut self, a: u32, b: u32, x: u32, sz: Sz) -> u32 {
        let (a, b) = (a & sz.mask(), b & sz.mask());
        let full = u64::from(a) + u64::from(b) + u64::from(x);
        let r = full as u32 & sz.mask();
        self.nz(r, sz);
        self.flag(V, (a ^ r) & (b ^ r) & sz.msb() != 0);
        self.flag(C | X, full >> sz.bits() != 0);
        r
    }

    /// `d - s - x`, setting NZVC and X.
    #[inline(always)]
    fn sub(&mut self, d: u32, s: u32, x: u32, sz: Sz) -> u32 {
        let r = self.cmp(d, s, x, sz);
        self.flag(X, self.sr & C != 0);
        r
    }

    /// Like [`Self::sub`] but leaves X untouched.
    #[inline(always)]
    fn cmp(&mut self, d: u32, s: u32, x: u32, sz: Sz) -> u32 {
        let (d, s) = (d & sz.mask(), s & sz.mask());
        let r = d.wrapping_sub(s).wrapping_sub(x) & sz.mask();
        self.nz(r, sz);
        self.flag(V, (d ^ s) & (d ^ r) & sz.msb() != 0);
        self.flag(C, u64::from(d) < u64::from(s) + u64::from(x));
        r
    }

    #[inline(always)]
    fn cond(&self, cc: u16) -> bool {
        CONDITIONS[usize::from(cc & 15)] >> (self.sr & 15) & 1 != 0
    }

    /// Takes an exception with a format-0 (or format-2) stack frame.
    #[inline(never)]
    fn exception(&mut self, bus: &mut impl Bus, vector: u32, ret: u32, fmt2: bool) {
        let old = self.sr;
        self.set_sr((self.sr | S) & !T);
        if fmt2 {
            self.push32(bus, self.op_pc);
        }
        self.push16(bus, if fmt2 { 0x2000 } else { 0 } | (vector * 4) as u16);
        self.push32(bus, ret);
        self.push16(bus, old);
        self.pc = self.read(bus, self.vbr.wrapping_add(vector * 4), Sz::L);
        self.cycles += 12;
    }

    fn privileged(&mut self, bus: &mut impl Bus) -> bool {
        let ok = self.sr & S != 0;
        if !ok {
            self.exception(bus, 8, self.op_pc, false);
        }
        ok
    }

    /// Sets the interrupt request the peripherals present.
    #[inline]
    pub fn request(&mut self, level: u8, vector: u8) {
        if (level, vector) != (self.irq_level, self.irq_vector) {
            (self.irq_level, self.irq_vector) = (level, vector);
            self.recheck = true;
        }
    }

    /// Accepts a pending interrupt. Returns false while the CPU is stopped.
    #[cold]
    fn arbitrate(&mut self, bus: &mut impl Bus) -> bool {
        let level = u16::from(self.irq_level);
        if level != 0 && (level == 7 || level > self.sr >> 8 & 7) {
            self.stopped = false;
            self.op_pc = self.pc;
            self.exception(bus, u32::from(self.irq_vector), self.pc, false);
            self.set_sr(self.sr & !0x700 | level << 8);
        }
        self.recheck = self.stopped;
        !self.stopped
    }

    /// Executes one instruction, first accepting a pending interrupt.
    #[inline(always)]
    pub fn step<B: Bus + 'static>(&mut self, bus: &mut B) {
        if self.recheck && !self.arbitrate(bus) {
            self.cycles += 8;
            return;
        }
        self.op_pc = self.pc;
        let op = self.ext(bus);
        if Handlers::<B>::find(op)(self, bus, op).is_none() {
            self.illegal += 1;
            self.last_illegal_pc = self.op_pc;
            let vector = match op >> 12 {
                0xA => 10,
                0xF => 11,
                _ => 4,
            };
            self.exception(bus, vector, self.op_pc, false);
        }
    }

    fn moveq(&mut self, _: &mut impl Bus, op: u16) -> Option<()> {
        if op & 0x100 != 0 {
            return None;
        }
        let v = Sz::B.sext(u32::from(op));
        self.d[usize::from(op >> 9 & 7)] = v;
        self.nz(v, Sz::L);
        Some(())
    }

    /// The common group 4 instructions; everything else goes to [`Self::group4`].
    #[inline(always)]
    fn group4_hot(&mut self, bus: &mut impl Bus, op: u16) -> Option<()> {
        // Mode 0 of this pattern is EXTB.L, not LEA.
        if op & 0x1C0 == 0x1C0 && op & 0x38 != 0 {
            return self.lea(bus, op);
        }
        if op & 0x1C0 <= 0x80 && op & 0xE00 == 0xA00 && op & 0x3F < 0x3A {
            return self.tst(bus, op);
        }
        if op == 0x4E75 {
            self.pc = self.pop32(bus);
            return Some(());
        }
        self.group4(bus, op)
    }

    #[inline(always)]
    fn lea(&mut self, bus: &mut impl Bus, op: u16) -> Option<()> {
        self.a[usize::from(op >> 9 & 7)] = self.ea_ctl(bus, op)?;
        Some(())
    }

    #[inline(always)]
    fn tst(&mut self, bus: &mut impl Bus, op: u16) -> Option<()> {
        let sz = Sz::from_bits(op >> 6)?;
        let ea = self.ea(bus, op >> 3, op, sz)?;
        let v = self.get(bus, ea, sz);
        self.nz(v, sz);
        Some(())
    }

    #[inline(always)]
    fn mov(&mut self, bus: &mut impl Bus, op: u16, sz: Sz) -> Option<()> {
        let src = self.ea(bus, op >> 3, op, sz)?;
        let v = self.get(bus, src, sz);
        let dst = self.ea(bus, op >> 6, op >> 9, sz)?;
        match dst {
            Ea::A(r) => self.a[r] = sz.sext(v),
            Ea::I(_) => return None,
            _ => {
                self.nz(v, sz);
                self.put(bus, dst, sz, v);
            }
        }
        Some(())
    }

    fn group0(&mut self, bus: &mut impl Bus, op: u16) -> Option<()> {
        let dn = usize::from(op >> 9 & 7);
        if op & 0x138 == 0x108 {
            // MOVEP
            let disp = Sz::W.sext(u32::from(self.ext(bus)));
            let addr = self.a[usize::from(op & 7)].wrapping_add(disp);
            let n = if op & 0x40 != 0 { 4 } else { 2 };
            if op & 0x80 != 0 {
                for i in 0..n {
                    let v = self.d[dn] >> (8 * (n - 1 - i));
                    self.write(bus, addr.wrapping_add(i * 2), Sz::B, v & 0xFF);
                }
            } else {
                let v = (0..n).fold(0, |v, i| {
                    v << 8 | self.read(bus, addr.wrapping_add(i * 2), Sz::B)
                });
                self.d[dn] = if n == 4 {
                    v
                } else {
                    self.d[dn] & 0xFFFF_0000 | v
                };
            }
            return Some(());
        }
        if op & 0x100 != 0 {
            let bit = self.d[dn];
            return self.bitop(bus, op, bit);
        }
        if op & 0xF00 == 0x800 {
            let bit = u32::from(self.ext(bus));
            return self.bitop(bus, op, bit);
        }
        if op & 0xF9C0 == 0x00C0 {
            // CHK2 / CMP2
            let sz = Sz::from_bits(op >> 9)?;
            let w = self.ext(bus);
            let addr = self.ea_ctl(bus, op)?;
            let r = usize::from(w >> 12 & 7);
            let lo = sz.sext(self.read(bus, addr, sz));
            let hi = sz.sext(self.read(bus, addr.wrapping_add(sz.bytes()), sz));
            let v = if w & 0x8000 != 0 {
                self.a[r]
            } else {
                sz.sext(self.d[r])
            };
            let below = v.wrapping_sub(lo) > hi.wrapping_sub(lo);
            self.flag(Z, v == lo || v == hi);
            self.flag(C, below);
            if w & 0x800 != 0 && below {
                self.exception(bus, 6, self.pc, true);
            }
            return Some(());
        }
        if op & 0xF00 == 0xE00 {
            // MOVES: all function codes map to the same space here.
            let sz = Sz::from_bits(op >> 6)?;
            if !self.privileged(bus) {
                return Some(());
            }
            let w = self.ext(bus);
            let Ea::M(addr) = self.ea(bus, op >> 3, op, sz)? else {
                return None;
            };
            let r = usize::from(w >> 12 & 7);
            if w & 0x800 != 0 {
                let v = if w & 0x8000 != 0 {
                    self.a[r]
                } else {
                    self.d[r]
                };
                self.write(bus, addr, sz, v & sz.mask());
            } else {
                let v = self.read(bus, addr, sz);
                self.put(
                    bus,
                    if w & 0x8000 != 0 { Ea::A(r) } else { Ea::D(r) },
                    sz,
                    v,
                );
            }
            return Some(());
        }
        let sz = Sz::from_bits(op >> 6)?;
        let imm = match sz {
            Sz::L => self.ext32(bus),
            _ => u32::from(self.ext(bus)) & sz.mask(),
        };
        let kind = op >> 9 & 7;
        if op & 0x3F == 0x3C {
            // ORI/ANDI/EORI to CCR or SR
            if sz == Sz::W && !self.privileged(bus) {
                return Some(());
            }
            let cur = u32::from(if sz == Sz::B { self.sr & 0xFF } else { self.sr });
            let v = match kind {
                0 => cur | imm,
                1 => cur & imm,
                5 => cur ^ imm,
                _ => return None,
            } as u16;
            self.set_sr(if sz == Sz::B {
                self.sr & 0xFF00 | v & 0xFF
            } else {
                v
            });
            return Some(());
        }
        let ea = self.ea(bus, op >> 3, op, sz)?;
        if matches!(ea, Ea::A(_) | Ea::I(_)) {
            return None;
        }
        let v = self.get(bus, ea, sz);
        let r = match kind {
            0 => v | imm,
            1 => v & imm,
            5 => v ^ imm,
            2 => self.sub(v, imm, 0, sz),
            3 => self.add(v, imm, 0, sz),
            6 => {
                self.cmp(v, imm, 0, sz);
                return Some(());
            }
            _ => return None,
        };
        if matches!(kind, 0 | 1 | 5) {
            self.nz(r, sz);
        }
        self.put(bus, ea, sz, r);
        Some(())
    }

    #[inline(always)]
    fn bitop(&mut self, bus: &mut impl Bus, op: u16, bit: u32) -> Option<()> {
        let sz = if op & 0x38 == 0 { Sz::L } else { Sz::B };
        let ea = self.ea(bus, op >> 3, op, sz)?;
        if matches!(ea, Ea::A(_)) {
            return None;
        }
        let v = self.get(bus, ea, sz);
        let m = 1 << (bit & (sz.bits() - 1));
        self.flag(Z, v & m == 0);
        let r = match op >> 6 & 3 {
            0 => return Some(()),
            1 => v ^ m,
            2 => v & !m,
            _ => v | m,
        };
        self.put(bus, ea, sz, r);
        Some(())
    }

    fn group4(&mut self, bus: &mut impl Bus, op: u16) -> Option<()> {
        let r = usize::from(op & 7);
        match op {
            0x4AFC => return None,
            0x4E70 => return Some(()), // RESET: external reset line is not wired up
            0x4E71 => return Some(()),
            0x4E72 => {
                if self.privileged(bus) {
                    let v = self.ext(bus);
                    self.set_sr(v);
                    self.stopped = true;
                }
                return Some(());
            }
            0x4E73 => {
                if self.privileged(bus) {
                    let sr = self.read(bus, self.a[7], Sz::W) as u16;
                    let pc = self.read(bus, self.a[7].wrapping_add(2), Sz::L);
                    let fmt = self.read(bus, self.a[7].wrapping_add(6), Sz::W) >> 12;
                    let extra = if fmt == 2 { 12 } else { 8 };
                    self.a[7] = self.a[7].wrapping_add(extra);
                    self.pc = pc;
                    self.set_sr(sr);
                }
                return Some(());
            }
            0x4E74 => {
                let disp = Sz::W.sext(u32::from(self.ext(bus)));
                self.pc = self.pop32(bus);
                self.a[7] = self.a[7].wrapping_add(disp);
                return Some(());
            }
            0x4E75 => {
                self.pc = self.pop32(bus);
                return Some(());
            }
            0x4E76 => {
                if self.sr & V != 0 {
                    self.exception(bus, 7, self.pc, true);
                }
                return Some(());
            }
            0x4E77 => {
                let ccr = self.read(bus, self.a[7], Sz::W) as u16;
                self.a[7] = self.a[7].wrapping_add(2);
                self.sr = self.sr & 0xFF00 | ccr & 0x1F;
                self.pc = self.pop32(bus);
                return Some(());
            }
            0x4E7A | 0x4E7B => {
                if self.privileged(bus) {
                    let w = self.ext(bus);
                    let g = usize::from(w >> 12 & 7);
                    let slot = match w & 0xFFF {
                        0x000 => &mut self.sfc,
                        0x001 => &mut self.dfc,
                        0x800 => &mut self.other_sp,
                        0x801 => &mut self.vbr,
                        _ => return None,
                    };
                    let gpr = if w & 0x8000 != 0 {
                        &mut self.a[g]
                    } else {
                        &mut self.d[g]
                    };
                    if op & 1 != 0 {
                        *slot = *gpr;
                    } else {
                        *gpr = *slot;
                    }
                }
                return Some(());
            }
            _ => {}
        }
        match op >> 3 {
            0x9C8..=0x9C9 => {
                self.exception(bus, 32 + u32::from(op & 15), self.pc, false);
                return Some(());
            }
            0x9CA | 0x901 => {
                // LINK.W / LINK.L
                let disp = if op >> 3 == 0x901 {
                    self.ext32(bus)
                } else {
                    Sz::W.sext(u32::from(self.ext(bus)))
                };
                self.push32(bus, self.a[r]);
                self.a[r] = self.a[7];
                self.a[7] = self.a[7].wrapping_add(disp);
                return Some(());
            }
            0x9CB => {
                self.a[7] = self.a[r];
                self.a[r] = self.pop32(bus);
                return Some(());
            }
            0x9CC => {
                if self.privileged(bus) {
                    self.other_sp = self.a[r];
                }
                return Some(());
            }
            0x9CD => {
                if self.privileged(bus) {
                    self.a[r] = self.other_sp;
                }
                return Some(());
            }
            0x908 => {
                let v = self.d[r].rotate_left(16);
                self.d[r] = v;
                self.nz(v, Sz::L);
                return Some(());
            }
            0x909 => {
                self.exception(bus, 4, self.op_pc, false); // BKPT with no debugger attached
                return Some(());
            }
            0x910 => {
                let v = Sz::B.sext(self.d[r]);
                self.d[r] = self.d[r] & 0xFFFF_0000 | v & 0xFFFF;
                self.nz(v, Sz::W);
                return Some(());
            }
            0x918 => {
                self.d[r] = Sz::W.sext(self.d[r]);
                self.nz(self.d[r], Sz::L);
                return Some(());
            }
            0x938 => {
                self.d[r] = Sz::B.sext(self.d[r]);
                self.nz(self.d[r], Sz::L);
                return Some(());
            }
            _ => {}
        }
        match op & 0xFC0 {
            0x0C0 | 0x2C0 | 0x4C0 | 0x6C0 => return self.move_sr(bus, op),
            0x800 => {
                // NBCD
                let ea = self.ea(bus, op >> 3, op, Sz::B)?;
                let v = self.get(bus, ea, Sz::B);
                let r = self.sbcd(0, v);
                self.put(bus, ea, Sz::B, r);
                return Some(());
            }
            0x840 => {
                let a = self.ea_ctl(bus, op)?;
                self.push32(bus, a);
                return Some(());
            }
            0x880 | 0x8C0 | 0xC80 | 0xCC0 => return self.movem(bus, op),
            0xC00 => return self.mull(bus, op),
            0xC40 => return self.divl(bus, op),
            0xAC0 => {
                // TAS
                let ea = self.ea(bus, op >> 3, op, Sz::B)?;
                let v = self.get(bus, ea, Sz::B);
                self.nz(v, Sz::B);
                self.put(bus, ea, Sz::B, v | 0x80);
                return Some(());
            }
            0xE80 => {
                let a = self.ea_ctl(bus, op)?;
                self.push32(bus, self.pc);
                self.pc = a;
                return Some(());
            }
            0xEC0 => {
                self.pc = self.ea_ctl(bus, op)?;
                return Some(());
            }
            _ => {}
        }
        if op & 0x1C0 == 0x1C0 {
            return self.lea(bus, op);
        }
        if op & 0x140 == 0x100 {
            // CHK
            let sz = if op & 0x80 != 0 { Sz::W } else { Sz::L };
            let ea = self.ea(bus, op >> 3, op, sz)?;
            let bound = sz.sext(self.get(bus, ea, sz)) as i32;
            let v = sz.sext(self.d[usize::from(op >> 9 & 7)]) as i32;
            if v < 0 || v > bound {
                self.flag(N, v < 0);
                self.exception(bus, 6, self.pc, true);
            }
            return Some(());
        }
        let sz = Sz::from_bits(op >> 6)?;
        let ea = self.ea(bus, op >> 3, op, sz)?;
        match op >> 8 & 15 {
            0x0 => {
                let v = self.get(bus, ea, sz);
                let x = u32::from(self.sr & X != 0);
                let z = self.sr & Z;
                let r = self.sub(0, v, x, sz);
                if r == 0 {
                    self.sr = self.sr & !Z | z;
                }
                self.put(bus, ea, sz, r);
            }
            0x2 => {
                self.nz(0, sz);
                self.put(bus, ea, sz, 0);
            }
            0x4 => {
                let v = self.get(bus, ea, sz);
                let r = self.sub(0, v, 0, sz);
                self.put(bus, ea, sz, r);
            }
            0x6 => {
                let v = !self.get(bus, ea, sz);
                self.nz(v, sz);
                self.put(bus, ea, sz, v);
            }
            0xA => {
                let v = self.get(bus, ea, sz);
                self.nz(v, sz);
            }
            _ => return None,
        }
        Some(())
    }

    #[inline(never)]
    fn move_sr(&mut self, bus: &mut impl Bus, op: u16) -> Option<()> {
        let ea = self.ea(bus, op >> 3, op, Sz::W)?;
        match op & 0xFC0 {
            0x0C0 => {
                if self.privileged(bus) {
                    self.put(bus, ea, Sz::W, u32::from(self.sr));
                }
            }
            0x2C0 => self.put(bus, ea, Sz::W, u32::from(self.sr & 0x1F)),
            0x4C0 => {
                let v = self.get(bus, ea, Sz::W) as u16;
                self.sr = self.sr & 0xFF00 | v & 0x1F;
            }
            _ => {
                if self.privileged(bus) {
                    let v = self.get(bus, ea, Sz::W) as u16;
                    self.set_sr(v);
                }
            }
        }
        Some(())
    }

    #[inline(never)]
    fn movem(&mut self, bus: &mut impl Bus, op: u16) -> Option<()> {
        let sz = if op & 0x40 != 0 { Sz::L } else { Sz::W };
        let list = self.ext(bus);
        let r = usize::from(op & 7);
        let reg = |c: &Self, i: usize| if i < 8 { c.d[i] } else { c.a[i - 8] };
        if op & 0x400 == 0 {
            if op >> 3 & 7 == 4 {
                let mut a = self.a[r];
                for i in (0..16).filter(|i| list >> i & 1 != 0) {
                    a = a.wrapping_sub(sz.bytes());
                    let v = reg(self, 15 - i);
                    self.write(bus, a, sz, v & sz.mask());
                }
                self.a[r] = a;
            } else {
                let mut a = self.ea_ctl(bus, op)?;
                for i in (0..16).filter(|i| list >> i & 1 != 0) {
                    let v = reg(self, i);
                    self.write(bus, a, sz, v & sz.mask());
                    a = a.wrapping_add(sz.bytes());
                }
            }
        } else {
            let post = op >> 3 & 7 == 3;
            let mut a = if post {
                self.a[r]
            } else {
                self.ea_ctl(bus, op)?
            };
            for i in (0..16).filter(|i| list >> i & 1 != 0) {
                let v = sz.sext(self.read(bus, a, sz));
                if i < 8 {
                    self.d[i] = v;
                } else {
                    self.a[i - 8] = v;
                }
                a = a.wrapping_add(sz.bytes());
            }
            if post {
                self.a[r] = a;
            }
        }
        Some(())
    }

    #[inline(never)]
    fn mull(&mut self, bus: &mut impl Bus, op: u16) -> Option<()> {
        let w = self.ext(bus);
        let ea = self.ea(bus, op >> 3, op, Sz::L)?;
        let s = self.get(bus, ea, Sz::L);
        let (dl, dh) = (usize::from(w >> 12 & 7), usize::from(w & 7));
        let signed = w & 0x800 != 0;
        let p = if signed {
            (i64::from(self.d[dl] as i32) * i64::from(s as i32)) as u64
        } else {
            u64::from(self.d[dl]) * u64::from(s)
        };
        self.cycles += 40;
        if w & 0x400 != 0 {
            self.d[dh] = (p >> 32) as u32;
            self.d[dl] = p as u32;
            self.sr &= !(N | Z | V | C);
            self.flag(N, p >> 63 != 0);
            self.flag(Z, p == 0);
        } else {
            self.d[dl] = p as u32;
            self.nz(p as u32, Sz::L);
            let fits = if signed {
                p as i64 == i64::from(p as i32)
            } else {
                p >> 32 == 0
            };
            self.flag(V, !fits);
        }
        Some(())
    }

    #[inline(never)]
    fn divl(&mut self, bus: &mut impl Bus, op: u16) -> Option<()> {
        let w = self.ext(bus);
        let ea = self.ea(bus, op >> 3, op, Sz::L)?;
        let s = self.get(bus, ea, Sz::L);
        let (dq, dr) = (usize::from(w >> 12 & 7), usize::from(w & 7));
        self.cycles += 40;
        if s == 0 {
            self.exception(bus, 5, self.pc, true);
            return Some(());
        }
        let wide = w & 0x400 != 0;
        let (q, r, fits) = if w & 0x800 != 0 {
            let n = if wide {
                (u64::from(self.d[dr]) << 32 | u64::from(self.d[dq])) as i64
            } else {
                i64::from(self.d[dq] as i32)
            };
            let s = i64::from(s as i32);
            let q = n.wrapping_div(s);
            (q as u32, n.wrapping_rem(s) as u32, q == i64::from(q as i32))
        } else {
            let n = if wide { u64::from(self.d[dr]) << 32 } else { 0 } | u64::from(self.d[dq]);
            let q = n / u64::from(s);
            (q as u32, (n % u64::from(s)) as u32, q >> 32 == 0)
        };
        if fits {
            self.d[dr] = r;
            self.d[dq] = q;
            self.nz(q, Sz::L);
        } else {
            self.flag(V, true);
            self.flag(C, false);
        }
        Some(())
    }

    #[inline(always)]
    fn group5(&mut self, bus: &mut impl Bus, op: u16) -> Option<()> {
        if op & 0xC0 == 0xC0 {
            let r = usize::from(op & 7);
            let hit = self.cond(op >> 8);
            match (op >> 3 & 7, op & 7) {
                (1, _) => {
                    let base = self.pc;
                    let disp = Sz::W.sext(u32::from(self.ext(bus)));
                    if !hit {
                        let n = (self.d[r] as u16).wrapping_sub(1);
                        self.d[r] = self.d[r] & 0xFFFF_0000 | u32::from(n);
                        if n != 0xFFFF {
                            self.pc = base.wrapping_add(disp);
                        }
                    }
                }
                (7, 2..=4) => {
                    match op & 7 {
                        2 => _ = self.ext(bus),
                        3 => _ = self.ext32(bus),
                        _ => {}
                    }
                    if hit {
                        self.exception(bus, 7, self.pc, true);
                    }
                }
                _ => {
                    let ea = self.ea(bus, op >> 3, op, Sz::B)?;
                    self.put(bus, ea, Sz::B, if hit { 0xFF } else { 0 });
                }
            }
            return Some(());
        }
        let sz = Sz::from_bits(op >> 6)?;
        let q = match u32::from(op >> 9 & 7) {
            0 => 8,
            q => q,
        };
        let ea = self.ea(bus, op >> 3, op, sz)?;
        let neg = op & 0x100 != 0;
        if let Ea::A(r) = ea {
            self.a[r] = if neg {
                self.a[r].wrapping_sub(q)
            } else {
                self.a[r].wrapping_add(q)
            };
            return Some(());
        }
        let v = self.get(bus, ea, sz);
        let r = if neg {
            self.sub(v, q, 0, sz)
        } else {
            self.add(v, q, 0, sz)
        };
        self.put(bus, ea, sz, r);
        Some(())
    }

    fn branch(&mut self, bus: &mut impl Bus, op: u16) -> Option<()> {
        let base = self.pc;
        let disp = match op & 0xFF {
            0 => Sz::W.sext(u32::from(self.ext(bus))),
            0xFF => self.ext32(bus),
            d => Sz::B.sext(u32::from(d)),
        };
        let cc = op >> 8 & 15;
        if cc == 1 {
            self.push32(bus, self.pc);
        } else if !self.cond(cc) {
            return Some(());
        }
        self.pc = base.wrapping_add(disp);
        self.cycles += 4;
        Some(())
    }

    #[inline(always)]
    fn group8(&mut self, bus: &mut impl Bus, op: u16) -> Option<()> {
        let dn = usize::from(op >> 9 & 7);
        if op & 0xC0 == 0xC0 {
            // DIVU.W / DIVS.W
            let ea = self.ea(bus, op >> 3, op, Sz::W)?;
            let s = self.get(bus, ea, Sz::W);
            self.cycles += 30;
            if s == 0 {
                self.exception(bus, 5, self.pc, true);
                return Some(());
            }
            let n = self.d[dn];
            let (q, r, fits) = if op & 0x100 != 0 {
                let (n, s) = (n as i32, Sz::W.sext(s) as i32);
                let q = n.wrapping_div(s);
                (q as u32, n.wrapping_rem(s) as u32, q == i32::from(q as i16))
            } else {
                (n / s, n % s, n / s <= 0xFFFF)
            };
            if fits {
                self.d[dn] = r << 16 | q & 0xFFFF;
                self.nz(q, Sz::W);
            } else {
                self.flag(V, true);
                self.flag(C, false);
            }
            return Some(());
        }
        if op & 0x1F0 == 0x100 {
            return self.bcd(bus, op, false);
        }
        self.logic(bus, op, |a, b| a | b)
    }

    #[inline(always)]
    fn logic(&mut self, bus: &mut impl Bus, op: u16, f: impl Fn(u32, u32) -> u32) -> Option<()> {
        let sz = Sz::from_bits(op >> 6)?;
        let dn = usize::from(op >> 9 & 7);
        let ea = self.ea(bus, op >> 3, op, sz)?;
        let v = self.get(bus, ea, sz);
        let r = f(self.d[dn], v) & sz.mask();
        self.nz(r, sz);
        self.put(bus, if op & 0x100 != 0 { ea } else { Ea::D(dn) }, sz, r);
        Some(())
    }

    #[inline(never)]
    fn bcd(&mut self, bus: &mut impl Bus, op: u16, add: bool) -> Option<()> {
        let (rx, ry) = (op >> 9 & 7, op & 7);
        let mode = if op & 8 != 0 { 4 } else { 0 };
        let src = self.ea(bus, mode, ry, Sz::B)?;
        let s = self.get(bus, src, Sz::B);
        let dst = self.ea(bus, mode, rx, Sz::B)?;
        let d = self.get(bus, dst, Sz::B);
        let r = if add {
            self.abcd(d, s)
        } else {
            self.sbcd(d, s)
        };
        self.put(bus, dst, Sz::B, r);
        Some(())
    }

    fn abcd(&mut self, d: u32, s: u32) -> u32 {
        let x = u32::from(self.sr & X != 0);
        let mut r = (d & 15) + (s & 15) + x;
        if r > 9 {
            r += 6;
        }
        r += (d & 0xF0) + (s & 0xF0);
        let carry = r > 0x9F;
        if carry {
            r += 0x60;
        }
        self.flag(C | X, carry);
        if r & 0xFF != 0 {
            self.flag(Z, false);
        }
        r & 0xFF
    }

    fn sbcd(&mut self, d: u32, s: u32) -> u32 {
        let x = i32::from(self.sr & X != 0);
        let (d, s) = (d as i32, s as i32);
        let mut r = (d & 15) - (s & 15) - x;
        if r < 0 {
            r -= 6;
        }
        r += (d & 0xF0) - (s & 0xF0);
        let borrow = r < 0;
        if borrow {
            r -= 0x60;
        }
        self.flag(C | X, borrow);
        if r & 0xFF != 0 {
            self.flag(Z, false);
        }
        (r & 0xFF) as u32
    }

    #[inline(always)]
    fn addsub(&mut self, bus: &mut impl Bus, op: u16) -> Option<()> {
        let dn = usize::from(op >> 9 & 7);
        let add = op & 0x4000 != 0;
        if op & 0xC0 == 0xC0 {
            let sz = if op & 0x100 != 0 { Sz::L } else { Sz::W };
            let ea = self.ea(bus, op >> 3, op, sz)?;
            let v = sz.sext(self.get(bus, ea, sz));
            self.a[dn] = if add {
                self.a[dn].wrapping_add(v)
            } else {
                self.a[dn].wrapping_sub(v)
            };
            return Some(());
        }
        let sz = Sz::from_bits(op >> 6)?;
        if op & 0x130 == 0x100 {
            // ADDX / SUBX
            let mode = if op & 8 != 0 { 4 } else { 0 };
            let src = self.ea(bus, mode, op, sz)?;
            let s = self.get(bus, src, sz);
            let dst = self.ea(bus, mode, op >> 9, sz)?;
            let d = self.get(bus, dst, sz);
            let (x, z) = (u32::from(self.sr & X != 0), self.sr & Z);
            let r = if add {
                self.add(d, s, x, sz)
            } else {
                self.sub(d, s, x, sz)
            };
            if r == 0 {
                self.sr = self.sr & !Z | z;
            }
            self.put(bus, dst, sz, r);
            return Some(());
        }
        let ea = self.ea(bus, op >> 3, op, sz)?;
        let v = self.get(bus, ea, sz);
        let to_mem = op & 0x100 != 0;
        let (d, s) = if to_mem {
            (v, self.d[dn])
        } else {
            (self.d[dn], v)
        };
        let r = if add {
            self.add(d, s, 0, sz)
        } else {
            self.sub(d, s, 0, sz)
        };
        self.put(bus, if to_mem { ea } else { Ea::D(dn) }, sz, r);
        Some(())
    }

    #[inline(always)]
    fn group_b(&mut self, bus: &mut impl Bus, op: u16) -> Option<()> {
        let dn = usize::from(op >> 9 & 7);
        if op & 0xC0 == 0xC0 {
            let sz = if op & 0x100 != 0 { Sz::L } else { Sz::W };
            let ea = self.ea(bus, op >> 3, op, sz)?;
            let v = sz.sext(self.get(bus, ea, sz));
            self.cmp(self.a[dn], v, 0, Sz::L);
            return Some(());
        }
        let sz = Sz::from_bits(op >> 6)?;
        if op & 0x100 == 0 {
            let ea = self.ea(bus, op >> 3, op, sz)?;
            let v = self.get(bus, ea, sz);
            self.cmp(self.d[dn], v, 0, sz);
        } else if op & 0x38 == 8 {
            let src = self.ea(bus, 3, op, sz)?;
            let s = self.get(bus, src, sz);
            let dst = self.ea(bus, 3, op >> 9, sz)?;
            let d = self.get(bus, dst, sz);
            self.cmp(d, s, 0, sz);
        } else {
            return self.logic(bus, op, |a, b| a ^ b);
        }
        Some(())
    }

    #[inline(always)]
    fn group_c(&mut self, bus: &mut impl Bus, op: u16) -> Option<()> {
        let dn = usize::from(op >> 9 & 7);
        let r = usize::from(op & 7);
        if op & 0xC0 == 0xC0 {
            let ea = self.ea(bus, op >> 3, op, Sz::W)?;
            let v = self.get(bus, ea, Sz::W);
            self.d[dn] = if op & 0x100 != 0 {
                Sz::W.sext(v).wrapping_mul(Sz::W.sext(self.d[dn]))
            } else {
                v * (self.d[dn] & 0xFFFF)
            };
            self.nz(self.d[dn], Sz::L);
            self.cycles += 24;
            return Some(());
        }
        match op & 0x1F8 {
            0x100 | 0x108 => return self.bcd(bus, op, true),
            0x140 => self.d.swap(dn, r),
            0x148 => self.a.swap(dn, r),
            0x188 => core::mem::swap(&mut self.d[dn], &mut self.a[r]),
            _ => return self.logic(bus, op, |a, b| a & b),
        }
        Some(())
    }

    fn shift(&mut self, bus: &mut impl Bus, op: u16) -> Option<()> {
        let left = op & 0x100 != 0;
        if op & 0xC0 == 0xC0 {
            if op & 0x800 != 0 {
                return None; // bit-field instructions do not exist on CPU32
            }
            let ea = self.ea(bus, op >> 3, op, Sz::W)?;
            let v = self.get(bus, ea, Sz::W);
            let r = self.shift_val(op >> 9 & 3, left, v, 1, Sz::W);
            self.put(bus, ea, Sz::W, r);
            return Some(());
        }
        let sz = Sz::from_bits(op >> 6)?;
        let cnt = u32::from(op >> 9 & 7);
        let n = match (op & 0x20 != 0, cnt) {
            (true, r) => self.d[r as usize] & 63,
            (false, 0) => 8,
            (false, c) => c,
        };
        let dr = usize::from(op & 7);
        let r = self.shift_val(op >> 3 & 3, left, self.d[dr], n, sz);
        self.put(bus, Ea::D(dr), sz, r);
        self.cycles += 4;
        Some(())
    }

    fn shift_val(&mut self, kind: u16, left: bool, v: u32, n: u32, sz: Sz) -> u32 {
        let bits = sz.bits();
        let v = v & sz.mask();
        let x_in = self.sr & X != 0;
        if n == 0 {
            self.nz(v, sz);
            self.flag(C, kind == 2 && x_in);
            return v;
        }
        let w = u64::from(v);
        let (r, carry, over) = match (kind, left) {
            (0 | 1, true) => {
                let full = if n > 32 { 0 } else { w << n };
                let c = full >> bits & 1 != 0;
                // ASL sets V when the sign bit changes at any point in the shift.
                let over = kind == 0 && {
                    let sv = i64::from(sz.sext(v) as i32);
                    if n >= bits {
                        v != 0
                    } else {
                        sv << n != i64::from(sz.sext(full as u32) as i32)
                    }
                };
                (full as u32, c, over)
            }
            (0, false) => {
                let s = i64::from(sz.sext(v) as i32);
                let n = n.min(40);
                ((s >> n) as u32, s >> (n - 1) & 1 != 0, false)
            }
            (1, false) => (
                ((w) >> n.min(40)) as u32,
                w >> (n - 1).min(40) & 1 != 0,
                false,
            ),
            (2, _) => {
                let m = bits + 1;
                let n = n % m;
                let ring = w | u64::from(x_in) << bits;
                let mask = (1u64 << m) - 1;
                let r = if n == 0 {
                    ring
                } else if left {
                    (ring << n | ring >> (m - n)) & mask
                } else {
                    (ring >> n | ring << (m - n)) & mask
                };
                (r as u32, r >> bits & 1 != 0, false)
            }
            (_, dir) => {
                let k = n % bits;
                let r = if k == 0 {
                    w
                } else if dir {
                    w << k | w >> (bits - k)
                } else {
                    w >> k | w << (bits - k)
                } as u32
                    & sz.mask();
                (r, if dir { r & 1 != 0 } else { r & sz.msb() != 0 }, false)
            }
        };
        let r = r & sz.mask();
        self.nz(r, sz);
        self.flag(V, over);
        self.flag(C, carry);
        if kind != 3 {
            self.flag(X, carry);
        }
        r
    }

    /// CPU32-specific F-line opcodes: `LPSTOP` and table lookup/interpolate.
    #[inline(never)]
    fn group_f(&mut self, bus: &mut impl Bus, op: u16) -> Option<()> {
        if op == 0xF800 {
            if self.ext(bus) != 0x01C0 {
                return None;
            }
            if self.privileged(bus) {
                let v = self.ext(bus);
                self.set_sr(v);
                self.stopped = true;
            }
            return Some(());
        }
        if op & 0xFFC0 != 0xF800 {
            return None;
        }
        let w = self.ext(bus);
        let sz = Sz::from_bits(w >> 6)?;
        let dx = usize::from(w >> 12 & 7);
        let (signed, round) = (w & 0x800 != 0, w & 0x400 == 0);
        let sx = |v: u32| {
            if signed {
                i64::from(sz.sext(v) as i32)
            } else {
                i64::from(v & sz.mask())
            }
        };
        let (lo, hi) = if op & 0x38 == 0 {
            (
                sx(self.d[usize::from(op & 7)]),
                sx(self.d[usize::from(w & 7)]),
            )
        } else {
            let base = self.ea_ctl(bus, op)?;
            let a = base.wrapping_add((self.d[dx] >> 8 & 0xFF) * sz.bytes());
            let lo = self.read(bus, a, sz);
            let hi = self.read(bus, a.wrapping_add(sz.bytes()), sz);
            (sx(lo), sx(hi))
        };
        let full = (lo << 8) + (hi - lo) * i64::from(self.d[dx] & 0xFF);
        self.cycles += 20;
        if round {
            // Round to nearest, ties to even, as the CPU32 manual specifies.
            let frac = full & 0xFF;
            let base = full >> 8;
            let r = base + i64::from(frac > 0x80 || frac == 0x80 && base & 1 != 0);
            self.nz(r as u32, sz);
            self.put(bus, Ea::D(dx), sz, r as u32);
        } else {
            self.nz(full as u32, Sz::L);
            self.d[dx] = full as u32;
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 64 KB of flat memory.
    struct Flat(Vec<u8>);

    impl Bus for Flat {
        fn fetch(&mut self, a: u32) -> u16 {
            self.r16(a)
        }
        fn r8(&mut self, a: u32) -> u8 {
            self.0[a as usize & 0xFFFF]
        }
        fn r16(&mut self, a: u32) -> u16 {
            u16::from_be_bytes([self.r8(a), self.r8(a + 1)])
        }
        fn r32(&mut self, a: u32) -> u32 {
            u32::from(self.r16(a)) << 16 | u32::from(self.r16(a + 2))
        }
        fn w8(&mut self, a: u32, v: u8) {
            self.0[a as usize & 0xFFFF] = v;
        }
        fn w16(&mut self, a: u32, v: u16) {
            for (i, b) in v.to_be_bytes().into_iter().enumerate() {
                self.w8(a + i as u32, b);
            }
        }
        fn w32(&mut self, a: u32, v: u32) {
            self.w16(a, (v >> 16) as u16);
            self.w16(a + 2, v as u16);
        }
    }

    /// Runs `code` from 0x1000 for `steps` instructions after `setup`.
    fn run(code: &[u16], steps: usize, setup: impl FnOnce(&mut Cpu, &mut Flat)) -> (Cpu, Flat) {
        let mut m = Flat(vec![0; 0x1_0000]);
        m.w32(0, 0x8000);
        m.w32(4, 0x1000);
        m.w32(5 * 4, 0x3000);
        for (i, &w) in code.iter().enumerate() {
            m.w16(0x1000 + 2 * i as u32, w);
        }
        let mut c = Cpu::new();
        c.reset(&mut m);
        setup(&mut c, &mut m);
        (0..steps).for_each(|_| c.step(&mut m));
        assert_eq!(
            c.illegal, 0,
            "illegal instruction at {:x}",
            c.last_illegal_pc
        );
        (c, m)
    }

    const fn nzvc(c: &Cpu) -> u16 {
        c.sr() & 15
    }

    #[test]
    fn sign_extension_is_not_mistaken_for_lea() {
        // extb.l d0 / lea 4(a1),a4
        let (c, _) = run(&[0x49C0, 0x49E9, 4], 2, |c, _| {
            c.d[0] = 0x1234_5680;
            c.a[1] = 0x2000;
        });
        assert_eq!((c.d[0], c.a[4]), (0xFFFF_FF80, 0x2004));
    }

    #[test]
    fn arithmetic_sets_the_condition_codes() {
        // add.b d1,d0
        for (a, b, r, flags) in [
            (0x7F, 1, 0x80, N | V),
            (0xFF, 1, 0, Z | C),
            (0x80, 0x80, 0, Z | V | C),
        ] {
            let (c, _) = run(&[0xD001], 1, |c, _| (c.d[0], c.d[1]) = (0xAA00 | a, b));
            assert_eq!((c.d[0], nzvc(&c)), (0xAA00 | r, flags), "{a:x} + {b:x}");
        }
        // cmp.w d1,d0
        for (a, b, flags) in [(1, 2, N | C), (0x8000, 1, V), (5, 5, Z)] {
            let (c, _) = run(&[0xB041], 1, |c, _| (c.d[0], c.d[1]) = (a, b));
            assert_eq!(nzvc(&c), flags, "{a:x} cmp {b:x}");
        }
    }

    #[test]
    fn conditions_follow_the_manual() {
        for f in 0..16u16 {
            let (cc, v, z, n) = (f & C != 0, f & V != 0, f & Z != 0, f & N != 0);
            let want = [
                (2, !cc && !z),
                (4, !cc),
                (6, !z),
                (8, !v),
                (10, !n),
                (12, n == v),
                (14, !z && n == v),
            ];
            let c = Cpu {
                sr: 0x2700 | f,
                ..Cpu::new()
            };
            for (code, holds) in want {
                assert_eq!(
                    (c.cond(code), c.cond(code + 1)),
                    (holds, !holds),
                    "condition {code} with flags {f:x}"
                );
            }
        }
    }

    #[test]
    fn addressing_modes_reach_the_right_bytes() {
        // move.w (a0)+,-(a1) / move.l 2(a0,d1.w*2),d2 / move.b (a7)+,d3
        let (c, m) = run(&[0x3318, 0x2430, 0x1202, 0x161F], 3, |c, m| {
            (c.a[0], c.a[1], c.d[1]) = (0x2000, 0x2100, 3);
            m.w16(0x2000, 0xBEEF);
            m.w32(0x200A, 0x1234_5678);
            m.w8(0x8000, 0x5A);
        });
        assert_eq!((c.a[0], c.a[1], c.a[7]), (0x2002, 0x20FE, 0x8002));
        assert_eq!(
            (m.0[0x20FE], m.0[0x20FF], c.d[2], c.d[3]),
            (0xBE, 0xEF, 0x1234_5678, 0x5A)
        );
    }

    #[test]
    fn loops_calls_and_division_traps() {
        // moveq #4,d0 / addq.l #1,d1 / dbra d0,-4
        let (c, _) = run(&[0x7004, 0x5281, 0x51C8, 0xFFFC], 11, |_, _| {});
        assert_eq!((c.d[1], c.pc), (5, 0x1008));
        // divu.w d1,d0 by zero enters vector 5
        let (c, _) = run(&[0x80C1], 1, |c, _| c.d[0] = 9);
        assert_eq!(c.pc, 0x3000);
        // bsr.s +2 / nop / rts
        let (c, _) = run(&[0x6102, 0x4E71, 0x4E75], 2, |_, _| {});
        assert_eq!((c.pc, c.a[7]), (0x1002, 0x8000));
    }

    #[test]
    fn shifts_report_carry_and_overflow() {
        // asl.w #1,d0 / lsr.b #1,d1 / ror.l #4,d2
        let (c, _) = run(&[0xE340], 1, |c, _| c.d[0] = 0x4000);
        assert_eq!((c.d[0], nzvc(&c)), (0x8000, N | V));
        let (c, _) = run(&[0xE209], 1, |c, _| c.d[1] = 1);
        assert_eq!((c.d[1], nzvc(&c)), (0, Z | C));
        let (c, _) = run(&[0xE89A], 1, |c, _| c.d[2] = 0x1234_567F);
        assert_eq!((c.d[2], nzvc(&c)), (0xF123_4567, N | C));
    }
}
