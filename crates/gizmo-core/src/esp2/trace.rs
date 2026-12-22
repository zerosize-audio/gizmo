//! Compiles straight-line ESP2 microcode into batches of simple operations.
//!
//! Every microinstruction drives three units whose results land one or two
//! lines later. Interpreting that pipeline line by line spends most of its time
//! on bookkeeping and mispredicted dispatch. For runs of lines without
//! conditional branches or indirection the schedule is static, so it is worked
//! out once:
//!
//! 1. every result gets a slot of its own (register renaming), which turns the
//!    pipeline delays and all moves into bookkeeping at compile time;
//! 2. condition codes nobody reads are dropped;
//! 3. the remaining operations are reordered, within their data dependencies,
//!    so that operations of one kind form batches that run in a tight loop.
//!
//! The interpreter in the parent module remains the reference. The tests run
//! random programs through both and require identical state.

use super::*;

/// Renamed results live in the unused upper part of the register file.
const SLOTS: u16 = TRASH + 16;
/// Entry values of the results still in flight when a trace starts.
const IN_ALU: u16 = TRASH + 1;
const IN_READ: u16 = TRASH + 2;
/// Longest run compiled as one trace.
const MAX_LINES: usize = 190;

/// Wide slots hold accumulator values, scaled so that the 52-bit accumulator
/// wraps exactly when an `i64` does.
const WIDE: usize = 1 << 16;
const SCALE: u32 = 12;
const W_ZERO: u16 = 0;
const W_TRASH: u16 = 1;
const W_MAC: u16 = 2;
const W_MACP: u16 = 3;
const W_SLOTS: u16 = 4;

/// Registers and slots a trace can name.
const NAMES: usize = res::WIDE0 as usize;

/// Dependency resources besides the register file.
mod res {
    /// Register slots stay below this number, accumulator slots above it.
    pub const WIDE0: u16 = 2048;
    pub const CCR: u16 = WIDE0 + 1024;
    pub const MEMORY: u16 = CCR + 1;
    pub const COUNT: usize = MEMORY as usize + 1;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Copy,
    /// Accumulator preload through register `x`: `sum = preload(wide, a)`.
    Preload,
    /// Reads the high (`x = 1`) or low half of an accumulator.
    ReadWide,
    /// ALU operation `x` without condition codes.
    Quick,
    /// ALU operation `x` with condition codes.
    Full,
    /// As `Full`, but leaves the condition codes alone if `c` is non-zero.
    FullUnless,
    /// Evaluates the skip condition for mask `c`.
    Skip,
    /// `to = if a { b } else { c }`
    Select,
    /// `sum = wide +/- 2ab`, `to = high(sum << shift)`; `x` is the shift.
    Mac,
    /// As `Mac`, also delivering the low half to `low`.
    MacLow,
    /// Multiplier operations that shift the seed instead of the result.
    MacShifted,
    /// Memory accesses at `a + region b + x`.
    Load,
    Store,
    /// As `Store`, dropped if `low` is non-zero.
    StoreUnless,
    /// Region pointer update.
    Update,
}

#[derive(Clone, Copy, Debug)]
struct Op {
    kind: Kind,
    x: u8,
    a: u16,
    b: u16,
    c: u16,
    to: u16,
    low: u16,
    wide: u16,
    sum: u16,
    /// Factor that gives a product its sign and scale.
    k: i16,
}

impl Op {
    const fn new(kind: Kind, a: u16, b: u16) -> Self {
        Self {
            kind,
            x: 0,
            a,
            b,
            c: TRASH,
            to: TRASH,
            low: TRASH,
            wide: W_TRASH,
            sum: W_TRASH,
            k: 0,
        }
    }

    /// Operations with equal keys can share a batch.
    const fn key(&self) -> (Kind, u8, u16) {
        match self.kind {
            Kind::Load | Kind::Store | Kind::StoreUnless => (self.kind, self.x, self.b),
            Kind::Quick => (self.kind, self.x, 0),
            k => (k, 0, 0),
        }
    }

    /// Resources read; unused places name the write-only trash slot.
    fn reads(&self) -> [u16; 6] {
        const T: u16 = TRASH;
        let (a, b, c) = (self.a, self.b, self.c);
        match self.kind {
            Kind::Copy => [a, T, T, T, T, T],
            Kind::Preload | Kind::ReadWide => [a, res::WIDE0 + self.wide, T, T, T, T],
            Kind::Quick => [a, b, spr::ALU_SHIFT, T, T, T],
            Kind::Full => [a, b, spr::ALU_SHIFT, res::CCR, T, T],
            Kind::FullUnless => [a, b, spr::ALU_SHIFT, res::CCR, c, T],
            Kind::Skip => [res::CCR, T, T, T, T, T],
            Kind::Select => [a, b, c, T, T, T],
            Kind::Mac | Kind::MacLow | Kind::MacShifted => [a, b, res::WIDE0 + self.wide, T, T, T],
            Kind::Load => [a, b, b - 1, b - 2, res::MEMORY, T],
            Kind::Store => [a, b, b - 1, b - 2, c, T],
            Kind::StoreUnless => [a, b, b - 1, b - 2, c, self.low],
            Kind::Update => [a, b, b - 1, b - 2, T, T],
        }
    }

    const fn writes(&self) -> [u16; 4] {
        let state = match self.kind {
            Kind::Full | Kind::FullUnless => res::CCR,
            Kind::Store | Kind::StoreUnless => res::MEMORY,
            _ => TRASH,
        };
        let sum = if self.sum == W_TRASH {
            TRASH
        } else {
            res::WIDE0 + self.sum
        };
        let low = if matches!(self.kind, Kind::StoreUnless) {
            TRASH
        } else {
            self.low
        };
        [self.to, low, state, sum]
    }

    fn rename(&mut self, from: u16, to: u16) {
        for r in [&mut self.a, &mut self.b, &mut self.to, &mut self.low] {
            if *r == from {
                *r = to;
            }
        }
        if self.kind != Kind::Skip && self.c == from {
            self.c = to;
        }
    }
}

/// Condition codes an ALU operation passes through, and those it computes with.
const fn flag_use(op: u8) -> (u16, u16) {
    use ccr::{C, LT, N, NA, NB, V};
    match op {
        0x02 | 0x05 => (0, C),
        0x08..=0x0A | 0x15 | 0x16 => (C | V | LT, 0),
        0x0C => (C, 0),
        0x0D => (C | LT, 0),
        0x0F | 0x11 => (LT, 0),
        0x12 => (V | LT, V | N),
        0x10 | 0x13 | 0x14 => (V | LT, 0),
        0x17 => (NA | NB, NA),
        _ => (0, 0),
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Trace {
    from: u32,
    to: u32,
    pub(super) lines: u16,
    /// Destinations in flight on entry that the trace was compiled for.
    expects: (u16, u16),
    /// Destination and location of the ALU result and memory read in flight at
    /// the end.
    alu: (u16, u16),
    read: (u16, u16),
    /// Final accumulators, condition mask and program counters.
    mac: u16,
    macp: u16,
    mask: Option<u16>,
    pc: u16,
    npc: u16,
}

#[derive(Clone, Copy, Debug)]
struct Batch {
    from: u32,
    to: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Entry {
    Unknown,
    None,
    At(u16),
}

#[derive(Clone)]
pub(super) struct Traces {
    ops: Vec<Op>,
    batches: Vec<Batch>,
    list: Vec<Trace>,
    entry: Vec<Entry>,
    wide: Vec<i64>,
}

const fn macp_reg(a: u16) -> bool {
    matches!(a, spr::MACP_LS..=spr::MACH)
}

/// Registers with implicit readers keep their place in the register file.
const fn pinned(a: u16) -> bool {
    a > spr::BASE0 - 24 && a <= spr::BASE0 || matches!(a, spr::HARD_CONF | spr::ALU_SHIFT)
}

/// Whether a line can join a trace, given whether the condition mask is known.
fn compilable(l: &Line, masked: bool) -> bool {
    let source = |a: u16| !special_read(a) || matches!(a, spr::MACH | spr::MACL | spr::REF);
    // Loop registers steer sequencing, which a trace fixes in advance.
    let target =
        |a: u16| (!special_write(a) || macp_reg(a)) && !matches!(a, spr::REPT_CNT..=spr::REPT_ST);
    let alu = match l.alu {
        // HOST only moves B to C while no host transfer is waiting, which the
        // caller has checked.
        0..=0x18 | 0x1A => source(l.a),
        0x1B => true,
        0x1C => {
            return l.flags & fl::SKIPS == 0
                && l.c == TRASH
                && l.flags & fl::MAC_NOP != 0
                && l.agen == 6;
        }
        _ => false,
    };
    let has = |f: u16| l.flags & f != 0;
    // Conditional results are selected as they land, which only works for
    // registers that can be read back.
    let conditional = !(has(fl::ALU_SKIP) && macp_reg(l.c))
        && !(has(fl::MAC_SKIP) && (macp_reg(l.f) || l.mac & 2 == 0 && !has(fl::MAC_NOP)))
        && !(has(fl::AGEN_SKIP) && !matches!(l.agen, 1 | 5 | 6));
    (!has(fl::SKIPS) || (masked || l.alu == 0x1B) && conditional)
        && (l.flags & fl::ALU_NOP != 0 || alu && source(l.b) && target(l.c))
        && (l.flags & fl::MAC_NOP != 0 || source(l.d) && source(l.e) && target(l.f))
        && (l.agen == 6 || source(l.g) && !matches!(l.g, spr::MACH | spr::MACL))
}

/// An ALU result on its way to `to`, dropped if the slot `unless` is non-zero.
#[derive(Clone, Copy)]
struct Pending {
    to: u16,
    from: u16,
    unless: u16,
}

impl Pending {
    const NONE: Self = Self {
        to: TRASH,
        from: TRASH,
        unless: TRASH,
    };
}

/// Translates lines to operations over renamed registers.
struct Builder {
    ops: Vec<Op>,
    /// Current location of every architectural register.
    at: Vec<u16>,
    next: u16,
    mac: u16,
    macp: u16,
    next_wide: u16,
    mask: Option<u16>,
    alu: Pending,
    read: (u16, u16),
}

impl Builder {
    fn slot(&mut self) -> u16 {
        self.next += 1;
        self.next - 1
    }

    fn wide(&mut self) -> u16 {
        self.next_wide += 1;
        self.next_wide - 1
    }

    /// Emits an operation whose result goes to a new slot.
    fn emit(&mut self, op: Op) -> u16 {
        let to = self.slot();
        self.ops.push(Op { to, ..op });
        to
    }

    /// Location of a source operand. Slots never change once written.
    fn fetch(&mut self, r: u16) -> u16 {
        match r {
            spr::REF => spr::ZERO,
            spr::MACH | spr::MACL => self.emit(Op {
                x: u8::from(r == spr::MACH),
                wide: self.mac,
                ..Op::new(Kind::ReadWide, TRASH, TRASH)
            }),
            r if pinned(r) => self.emit(Op::new(Kind::Copy, r, TRASH)),
            r => self.at[usize::from(r)],
        }
    }

    fn land(&mut self, to: u16, from: u16) {
        match to {
            TRASH => {}
            r if macp_reg(r) => {
                let (wide, sum) = (self.macp, self.wide());
                self.ops.push(Op {
                    x: (r - spr::MACP_LS) as u8,
                    wide,
                    sum,
                    ..Op::new(Kind::Preload, from, TRASH)
                });
                self.macp = sum;
            }
            r if pinned(r) => self.ops.push(Op {
                to: r,
                ..Op::new(Kind::Copy, from, TRASH)
            }),
            r => self.at[usize::from(r)] = from,
        }
    }

    fn land_alu(&mut self) {
        let Pending { to, from, unless } = core::mem::replace(&mut self.alu, Pending::NONE);
        let from = self.choose(unless, to, from);
        self.land(to, from);
    }

    /// The value register `r` takes if the slot `unless` is zero, or keeps.
    fn choose(&mut self, unless: u16, r: u16, new: u16) -> u16 {
        if unless == TRASH || r == TRASH {
            return new;
        }
        let old = self.fetch(r);
        self.emit(Op {
            c: new,
            ..Op::new(Kind::Select, unless, old)
        })
    }

    /// Runs one line of the pipeline symbolically.
    fn line(&mut self, l: &Line) {
        if matches!(l.alu, 0x1B | 0x1C) {
            self.mask = Some(l.a);
        }
        // Operands of MAC and AGEN are fetched before the previous ALU result
        // lands.
        let mac = l.flags & fl::MAC_NOP == 0 && !matches!(l.mac >> 2, 3 | 4 | 7);
        let (d, e) = if mac {
            (self.fetch(l.d), self.fetch(l.e))
        } else {
            (TRASH, TRASH)
        };
        let macp = self.macp;
        let g = if l.agen == 6 { TRASH } else { self.fetch(l.g) };
        self.land_alu();
        // The skip decision uses condition codes from before this line's ALU.
        let unless = match self.mask {
            Some(c) if l.flags & fl::SKIPS != 0 => self.emit(Op {
                c,
                ..Op::new(Kind::Skip, TRASH, TRASH)
            }),
            _ => TRASH,
        };
        let when = |f: u16| if l.flags & f != 0 { unless } else { TRASH };
        if l.flags & fl::ALU_NOP == 0 {
            self.alu(l, when(fl::ALU_SKIP));
        }
        if mac {
            let (low, sum) = (
                self.slot(),
                if l.mac & 2 == 0 { self.wide() } else { W_TRASH },
            );
            let wide = match l.mac >> 2 {
                0 => W_ZERO,
                1 | 5 => macp,
                _ => self.mac,
            };
            let kind = if l.mac < 0x10 {
                Kind::Mac
            } else {
                Kind::MacShifted
            };
            // Right shift that removes the scale and applies the 4-bit shift.
            let x = (SCALE as i8 - l.shift) as u8;
            let k = if l.mac & 1 == 0 {
                2 << SCALE
            } else {
                -2 << SCALE
            };
            let f = self.emit(Op {
                x,
                low,
                wide,
                sum,
                k,
                ..Op::new(kind, d, e)
            });
            if sum != W_TRASH {
                self.mac = sum;
            }
            let unless = when(fl::MAC_SKIP);
            for (r, new) in [(spr::MACRL, low), (l.f, f)] {
                let from = self.choose(unless, r, new);
                self.land(r, from);
            }
        }
        let mut fetched = (TRASH, TRASH);
        let x = u8::from(matches!(l.agen, 4 | 5));
        match l.agen {
            0 | 2 | 4 => {
                fetched = (
                    l.latch,
                    self.emit(Op {
                        x,
                        ..Op::new(Kind::Load, g, l.base)
                    }),
                )
            }
            1 | 3 | 5 => {
                let c = self.fetch(l.latch);
                let low = when(fl::AGEN_SKIP);
                let kind = if low == TRASH {
                    Kind::Store
                } else {
                    Kind::StoreUnless
                };
                self.ops.push(Op {
                    x,
                    c,
                    low,
                    ..Op::new(kind, g, l.base)
                });
            }
            _ => {}
        }
        if matches!(l.agen, 2 | 3 | 7) {
            self.ops.push(Op {
                x,
                to: l.base,
                ..Op::new(Kind::Update, g, l.base)
            });
        }
        let (to, from) = core::mem::replace(&mut self.read, fetched);
        self.land(to, from);
    }

    fn alu(&mut self, l: &Line, unless: u16) {
        let from = if matches!(l.alu, 0x0B | 0x18 | 0x1B | 0x1C) {
            self.fetch(l.b)
        } else {
            let (a, b) = (self.fetch(l.a), self.fetch(l.b));
            let kind = if unless == TRASH {
                Kind::Full
            } else {
                Kind::FullUnless
            };
            self.emit(Op {
                x: l.alu,
                c: unless,
                ..Op::new(kind, a, b)
            })
        };
        self.alu = Pending {
            to: l.c,
            from,
            unless,
        };
    }

    /// Drops the computation of condition codes that nothing observes.
    fn drop_flags(&mut self) {
        let mut live = 0x7F;
        for op in self.ops.iter_mut().rev() {
            match op.kind {
                Kind::Full if live == 0 => op.kind = Kind::Quick,
                Kind::Full => {
                    let (passed, used) = flag_use(op.x);
                    let written = live & !passed;
                    if written == 0 && op.x != 0x17 {
                        // Even the bits it does change are not wanted.
                        op.kind = Kind::Quick;
                    } else {
                        live = live & passed | used;
                    }
                }
                Kind::FullUnless | Kind::Skip => live = 0x7F,
                _ => {}
            }
            // Results that depend on the condition codes need them in order.
            if op.kind == Kind::Quick && flag_use(op.x).1 != 0 {
                op.kind = Kind::Full;
                live |= flag_use(op.x).1;
            }
        }
    }

    /// Returns final values to their architectural registers.
    fn write_back(&mut self) {
        const NEVER: usize = usize::MAX;
        // Entry values that ended up elsewhere move out of the way first, so
        // that write-backs may happen in any order.
        for r in 0..TRASH {
            let from = self.at[usize::from(r)];
            if from != r && from < TRASH {
                self.at[usize::from(r)] = self.emit(Op::new(Kind::Copy, from, TRASH));
            }
        }
        if self.alu.from < TRASH {
            self.alu.from = self.emit(Op::new(Kind::Copy, self.alu.from, TRASH));
        }
        let mut last_read = vec![0; NAMES];
        let mut made_by = vec![NEVER; NAMES];
        for (i, op) in self.ops.iter().enumerate() {
            for r in op.reads().into_iter().filter(|&r| r < res::WIDE0) {
                last_read[usize::from(r)] = i;
            }
            made_by[usize::from(op.to)] = i;
            made_by[usize::from(op.low)] = i;
        }
        for r in 0..TRASH {
            let from = self.at[usize::from(r)];
            if from == r {
                continue;
            }
            let maker = made_by[usize::from(from)];
            if from >= SLOTS && maker != NEVER && last_read[usize::from(r)] <= maker {
                // Nothing needs the old value any more: produce it in place.
                self.ops[maker..]
                    .iter_mut()
                    .for_each(|op| op.rename(from, r));
                self.at
                    .iter_mut()
                    .filter(|a| **a == from)
                    .for_each(|a| *a = r);
                for e in [&mut self.alu.from, &mut self.read.1] {
                    if *e == from {
                        *e = r;
                    }
                }
                made_by[usize::from(from)] = NEVER;
            } else {
                self.ops.push(Op {
                    to: r,
                    ..Op::new(Kind::Copy, from, TRASH)
                });
            }
        }
        // The low product half is rarely wanted.
        let mut wanted = vec![false; NAMES];
        for op in &self.ops {
            op.reads()
                .into_iter()
                .filter(|&r| r < res::WIDE0)
                .for_each(|r| wanted[usize::from(r)] = true);
        }
        for op in self.ops.iter_mut().filter(|op| op.kind == Kind::Mac) {
            if op.low < TRASH || wanted[usize::from(op.low)] || self.alu.from == op.low {
                op.kind = Kind::MacLow;
            } else {
                op.low = TRASH;
            }
        }
    }
}

/// Orders `ops` into batches of one kind, respecting every dependency.
fn schedule(ops: &[Op], out: &mut Vec<Op>, batches: &mut Vec<Batch>) {
    const NONE: usize = usize::MAX;
    let mut writer = vec![NONE; res::COUNT];
    let mut readers: Vec<Vec<usize>> = vec![Vec::new(); res::COUNT];
    let mut waits = vec![0usize; ops.len()];
    let mut then: Vec<Vec<usize>> = vec![Vec::new(); ops.len()];
    for (i, op) in ops.iter().enumerate() {
        let real = |r: &u16| *r != TRASH;
        let mut after = |j: usize| {
            if j != NONE && j != i {
                then[j].push(i);
                waits[i] += 1;
            }
        };
        for r in op.reads().into_iter().filter(real) {
            after(writer[usize::from(r)]);
            readers[usize::from(r)].push(i);
        }
        for r in op.writes().into_iter().filter(real) {
            after(writer[usize::from(r)]);
            readers[usize::from(r)].drain(..).for_each(&mut after);
            writer[usize::from(r)] = i;
        }
    }
    let mut ready: Vec<usize> = (0..ops.len()).filter(|&i| waits[i] == 0).collect();
    while !ready.is_empty() {
        let count = |k| ready.iter().filter(|&&i| ops[i].key() == k).count();
        let key = ready
            .iter()
            .map(|&i| ops[i].key())
            .max_by_key(|&k| count(k))
            .expect("not empty");
        let from = out.len() as u32;
        while let Some(at) = ready.iter().position(|&i| ops[i].key() == key) {
            let i = ready.swap_remove(at);
            out.push(ops[i]);
            for &j in &then[i] {
                waits[j] -= 1;
                if waits[j] == 0 {
                    ready.push(j);
                }
            }
        }
        batches.push(Batch {
            from,
            to: out.len() as u32,
        });
    }
}

impl Traces {
    pub(super) fn new() -> Self {
        Self {
            ops: Vec::with_capacity(4096),
            batches: Vec::with_capacity(1024),
            list: Vec::with_capacity(64),
            entry: vec![Entry::Unknown; 1024],
            wide: vec![0; WIDE],
        }
    }

    /// Placeholder held while the real cache is in use; allocates nothing.
    pub(super) const fn idle() -> Self {
        Self {
            ops: Vec::new(),
            batches: Vec::new(),
            list: Vec::new(),
            entry: Vec::new(),
            wide: Vec::new(),
        }
    }

    pub(super) fn clear(&mut self) {
        self.ops.clear();
        self.batches.clear();
        self.list.clear();
        self.entry.fill(Entry::Unknown);
    }

    /// The trace starting at `pc` with the given results in flight, compiled on
    /// first use.
    #[inline]
    pub(super) fn get(&mut self, code: &[Line], pc: u16, flight: (u16, u16)) -> Option<Trace> {
        match self.entry[usize::from(pc & 0x3FF)] {
            Entry::At(i) => Some(self.list[usize::from(i)]).filter(|t| t.expects == flight),
            Entry::None => None,
            Entry::Unknown => self.compile(code, pc, flight),
        }
    }

    /// Lists the operations of every compiled trace, for diagnostics.
    pub(super) fn listing(&self) -> String {
        let mut s = String::new();
        for b in &self.batches {
            s += &format!("-- {}\n", b.to - b.from);
            for op in &self.ops[b.from as usize..b.to as usize] {
                s += &format!("{op:?}\n");
            }
        }
        s
    }

    #[cold]
    fn compile(&mut self, code: &[Line], start: u16, flight: (u16, u16)) -> Option<Trace> {
        if special_write(flight.0) && !macp_reg(flight.0) {
            return None;
        }
        // Follow the program to the first line that has to be interpreted.
        let ends_loop = |i: u16| code.iter().any(|l| l.alu == 0x1F && l.a == i);
        let (mut pc, mut npc, mut mask) = (start, (start + 1) & 0x3FF, false);
        let mut path = Vec::with_capacity(MAX_LINES);
        while path.len() < MAX_LINES && usize::from(pc) < N_INST && !ends_loop(pc) {
            let l = &code[usize::from(pc)];
            if !compilable(l, mask) {
                break;
            }
            mask |= matches!(l.alu, 0x1B | 0x1C);
            path.push(pc);
            (pc, npc) = (
                npc,
                if l.alu == 0x1C {
                    l.b & 0x3FF
                } else {
                    (npc + 1) & 0x3FF
                },
            );
        }
        // A conditional result must land within the trace.
        while let Some(last) = path.pop_if(|i| code[usize::from(*i)].flags & fl::ALU_SKIP != 0) {
            (pc, npc) = (last, pc);
        }
        if path.is_empty() {
            self.entry[usize::from(start)] = Entry::None;
            return None;
        }
        let mut b = Builder {
            ops: Vec::with_capacity(4 * path.len()),
            at: (0..NAMES as u16).collect(),
            next: SLOTS,
            mac: W_MAC,
            macp: W_MACP,
            next_wide: W_SLOTS,
            mask: None,
            alu: Pending {
                to: flight.0,
                from: IN_ALU,
                unless: TRASH,
            },
            read: (flight.1, IN_READ),
        };
        path.iter().for_each(|&i| b.line(&code[usize::from(i)]));
        b.drop_flags();
        b.write_back();
        let from = self.batches.len() as u32;
        schedule(&b.ops, &mut self.ops, &mut self.batches);
        let t = Trace {
            from,
            to: self.batches.len() as u32,
            lines: path.len() as u16,
            expects: flight,
            alu: (b.alu.to, b.alu.from),
            read: b.read,
            mac: b.mac,
            macp: b.macp,
            mask: b.mask,
            pc,
            npc,
        };
        self.entry[usize::from(start)] = Entry::At(self.list.len() as u16);
        self.list.push(t);
        Some(t)
    }
}

/// Runs one multiplier operation. Returns the shifted, saturated 48-bit output.
#[inline(always)]
fn accumulate(o: &Op, d: i32, e: i32, wide: &mut [i64; WIDE]) -> i64 {
    let p = i64::from(d) * i64::from(e) * i64::from(o.k);
    let sum = wide[usize::from(o.wide)].wrapping_add(p);
    wide[usize::from(o.sum)] = sum;
    sat48(sum >> (o.x & 31))
}

impl Esp2 {
    /// Runs a compiled trace; the caller has checked the entry conditions.
    pub(super) fn run_trace(&mut self, t: &Trace, traces: &mut Traces) {
        let regs = &mut *self.regs;
        let (dram, mix) = (&mut *self.dram, &mut self.mix);
        let Some(wide) = traces.wide.first_chunk_mut::<WIDE>() else {
            return;
        };
        wide[usize::from(W_ZERO)] = 0;
        wide[usize::from(W_MAC)] = self.mac << SCALE;
        wide[usize::from(W_MACP)] = self.macp << SCALE;
        regs[at(IN_ALU)] = self.alu_val;
        regs[at(IN_READ)] = self.rd_val;
        for b in &traces.batches[t.from as usize..t.to as usize] {
            let ops = &traces.ops[b.from as usize..b.to as usize];
            let Some(first) = ops.first() else { continue };
            macro_rules! binary {
                ($f:expr) => {
                    for o in ops {
                        regs[at(o.to)] = $f(regs[at(o.a)], regs[at(o.b)]);
                    }
                };
            }
            match first.kind {
                Kind::Mac => {
                    for o in ops {
                        let out = accumulate(o, regs[at(o.a)], regs[at(o.b)], wide);
                        regs[at(o.to)] = (out >> 24) as i32;
                    }
                }
                Kind::MacLow => {
                    for o in ops {
                        let out = accumulate(o, regs[at(o.a)], regs[at(o.b)], wide);
                        regs[at(o.low)] = sx24(out as i32);
                        regs[at(o.to)] = (out >> 24) as i32;
                    }
                }
                Kind::MacShifted => {
                    for o in ops {
                        let by = SCALE as i8 - o.x as i8;
                        let seed = wide[usize::from(o.wide)] >> SCALE;
                        let (sum, out) =
                            shifted_seed(o.k < 0, by, regs[at(o.a)], regs[at(o.b)], seed);
                        wide[usize::from(o.sum)] = sum << SCALE;
                        regs[at(o.low)] = sx24(out as i32);
                        regs[at(o.to)] = (out >> 24) as i32;
                    }
                }
                Kind::Load => {
                    let region = Region::new(regs, first.b, first.x);
                    for o in ops {
                        let addr = region.address(regs[at(o.a)]);
                        regs[at(o.to)] = if addr >> 16 == 0x60 {
                            dram[addr as usize & 0xFFFF]
                        } else {
                            external(dram, mix, addr)
                        };
                    }
                }
                Kind::Store => {
                    let region = Region::new(regs, first.b, first.x);
                    let conf = regs[at(spr::HARD_CONF)];
                    for o in ops {
                        store(
                            dram,
                            mix,
                            region.address(regs[at(o.a)]),
                            rounded(regs[at(o.c)], conf),
                        );
                    }
                }
                Kind::StoreUnless => {
                    let region = Region::new(regs, first.b, first.x);
                    let conf = regs[at(spr::HARD_CONF)];
                    for o in ops.iter().filter(|o| regs[at(o.low)] == 0) {
                        store(
                            dram,
                            mix,
                            region.address(regs[at(o.a)]),
                            rounded(regs[at(o.c)], conf),
                        );
                    }
                }
                Kind::Update => {
                    for o in ops {
                        regs[at(o.to)] =
                            sx24(Region::new(regs, o.b, o.x).address(regs[at(o.a)]) as i32);
                    }
                }
                Kind::Quick => match first.x {
                    0x00 => binary!(|a, b| sat24(a + b)),
                    0x01 => binary!(|a, b| sx24(a + b)),
                    0x03 => binary!(|a, b| sat24(b - a)),
                    0x04 => binary!(|a, b| sx24(b - a)),
                    0x0C => binary!(|a: i32, b: i32| if b < 0 { sat24(a - b) } else { b }),
                    0x0D => binary!(|a, b| (a + b) >> 1),
                    op => {
                        let shift = regs[at(spr::ALU_SHIFT)];
                        binary!(
                            |a, b| quick(op, a, b).unwrap_or_else(|| compute(op, a, b, 0, shift).0)
                        );
                    }
                },
                Kind::Full | Kind::FullUnless => {
                    for o in ops {
                        let shift = regs[at(spr::ALU_SHIFT)];
                        let (v, flags) =
                            compute(o.x, regs[at(o.a)], regs[at(o.b)], self.ccr, shift);
                        if o.kind == Kind::Full || regs[at(o.c)] == 0 {
                            self.ccr = flags;
                        }
                        regs[at(o.to)] = v;
                    }
                }
                Kind::Skip => ops
                    .iter()
                    .for_each(|o| regs[at(o.to)] = i32::from(skips(self.ccr, self.cntl, o.c))),
                Kind::Select => {
                    for o in ops {
                        regs[at(o.to)] = regs[at(if regs[at(o.a)] != 0 { o.b } else { o.c })];
                    }
                }
                Kind::Copy => ops.iter().for_each(|o| regs[at(o.to)] = regs[at(o.a)]),
                Kind::Preload => {
                    for o in ops {
                        let old = wide[usize::from(o.wide)] >> SCALE;
                        let v = preload(old, spr::MACP_LS + u16::from(o.x), regs[at(o.a)]);
                        wide[usize::from(o.sum)] = v << SCALE;
                    }
                }
                Kind::ReadWide => {
                    for o in ops {
                        let v = wide[usize::from(o.wide)] >> SCALE;
                        regs[at(o.to)] = sx24((if o.x != 0 { v >> 24 } else { v }) as i32);
                    }
                }
            }
        }
        (self.alu_dst, self.alu_val) = (t.alu.0, regs[at(t.alu.1)]);
        (self.rd_dst, self.rd_val) = (t.read.0, regs[at(t.read.1)]);
        self.mac = wide[usize::from(t.mac)] >> SCALE;
        self.macp = wide[usize::from(t.macp)] >> SCALE;
        self.cmr = t.mask.unwrap_or(self.cmr);
        (self.pc, self.npc) = (t.pc, t.npc);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(0x5851_F42D_4C95_7F2D)
                .wrapping_add(0x1405_7B7E_F767_814F);
            self.0 >> 24
        }

        fn pick<const N: usize>(&mut self, from: [u16; N]) -> u16 {
            from[(self.next() % N as u64) as usize]
        }
    }

    /// Random straight-line code over few registers, so hazards are frequent.
    fn random_line(r: &mut Rng) -> Line {
        let reg = |r: &mut Rng| {
            r.pick([
                1,
                2,
                3,
                4,
                5,
                6,
                spr::ZERO,
                spr::ONE,
                spr::HALF,
                spr::MACRL,
                spr::MACH,
                spr::MACL,
                spr::REF,
                spr::DIL0,
                spr::DIL0 - 1,
                spr::DOL0,
                spr::ALU_SHIFT,
            ])
        };
        let dst = |r: &mut Rng| {
            r.pick([
                1,
                2,
                3,
                4,
                5,
                6,
                spr::ZERO,
                spr::MACH,
                spr::MACL,
                spr::MACP_HC,
                spr::MACP_LS,
                spr::DOL0,
                spr::DIL0,
                spr::BASE0,
                spr::ALU_SHIFT,
                spr::REF,
            ])
        };
        let alu = r.pick([
            0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 11, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21,
            22, 23, 26, 27,
        ]);
        let (a, b, c) = (reg(r), reg(r), dst(r));
        let idle = r.next().is_multiple_of(4);
        let (d, e, f, mac) = if idle {
            (spr::MACRL, spr::ONE, spr::ZERO, 2)
        } else {
            (reg(r), reg(r), dst(r), (r.next() % 32) as u16)
        };
        // Conditional ALU operations, once a mask is known to be set.
        let skip = u16::from(alu != 11 && r.next().is_multiple_of(4));
        let shift = if r.next().is_multiple_of(2) {
            7
        } else {
            (r.next() % 16) as u16
        };
        let g = r.pick([0x201, 0x202, spr::ZERO, spr::BASE0]);
        let agen = r.pick([0, 1, 2, 3, 4, 5, 6, 6, 6, 7]);
        let mut fields: [(u16, u32); 14] = [
            (skip, 60),
            (a, 86),
            (b, 76),
            (c, 66),
            (alu, 61),
            (d, 50),
            (e, 40),
            (f, 30),
            (mac, 25),
            (shift, 21),
            (g & 0x1FF, 11),
            (agen, 8),
            ((r.next() % 2) as u16, 5),
            ((r.next() % 2) as u16, 1),
        ];
        let mut skips = [r.next().is_multiple_of(8), r.next().is_multiple_of(8)];
        loop {
            let v = fields
                .iter()
                .fold(0u128, |v, &(x, lo)| v | u128::from(x) << lo);
            let v = v | u128::from(skips[0]) << 20 | u128::from(skips[1]);
            let bytes: [u8; 16] = v.to_be_bytes();
            let l = decode(bytes[4..].try_into().expect("twelve bytes"));
            // Forms left to the interpreter would only end the trace early.
            if compilable(&l, true) {
                return l;
            }
            skips = [false; 2];
            fields[0].0 = 0;
        }
    }

    #[test]
    fn traces_match_the_interpreter() {
        let mut r = Rng(1);
        for round in 0..6000 {
            let mut start = Esp2::new();
            for l in &mut start.code[..40] {
                *l = random_line(&mut r);
            }
            // Every program starts by loading a mask and ends unconditionally.
            start.code[0] = Line {
                alu: 0x1B,
                flags: start.code[0].flags & !fl::SKIPS,
                ..start.code[0]
            };
            for i in (0..8).chain([0x201, 0x202, spr::DIL0, spr::DOL0, spr::DIL0 - 1]) {
                start.regs[at(i)] = sx24(r.next() as i32);
            }
            for region in 0..2 {
                let b = spr::BASE0 - 3 * region;
                start.regs[at(b)] = sx24(0x60_0000 + (r.next() as i32 & 0xFF));
                start.regs[at(b - 1)] = 0xFF;
                start.regs[at(b - 2)] = sx24(0x60_00FF);
            }
            start.regs[at(spr::HARD_CONF)] = (r.next() as i32 & 3) << 11;
            for x in &mut start.dram[..256] {
                *x = sx24(r.next() as i32);
            }
            (start.mac, start.macp) = (sx52(r.next() as i64 * 77), sx52(r.next() as i64 * -99));
            (start.alu_dst, start.alu_val) = (sink(r.pick([1, 2, spr::MACP_HC, spr::ZERO])), 1234);
            (start.rd_dst, start.rd_val) = (r.pick([spr::DIL0, 3, TRASH]), -77);
            let len = 3 + (r.next() % 30) as usize;
            start.code[len - 1].flags &= !fl::SKIPS;
            // A subroutine call is a barrier that ends the trace.
            start.code[len] = Line {
                alu: 0x1D,
                flags: 0,
                ..start.code[len]
            };

            if mismatch(&start, len).is_none() {
                continue;
            }
            // Shrink to the lines that matter before reporting.
            let nop = decode(&[0; 12]);
            let nop = Line {
                alu: 0x0B,
                c: TRASH,
                agen: 6,
                flags: fl::ALU_NOP | fl::MAC_NOP,
                ..nop
            };
            for i in 1..len {
                let old = start.code[i];
                start.code[i] = nop;
                if mismatch(&start, len).is_none() {
                    start.code[i] = old;
                }
            }
            let listing: String = (0..len)
                .filter(|&i| {
                    start.code[i].flags & fl::ALU_NOP == 0
                        || start.code[i].flags & fl::MAC_NOP == 0
                        || start.code[i].agen != 6
                })
                .map(|i| format!("{i}: {:x?}\n", start.code[i]))
                .collect();
            panic!(
                "round {round}: {}\n{listing}",
                mismatch(&start, len).unwrap_or_default()
            );
        }
    }

    fn copy(s: &Esp2) -> Esp2 {
        let mut c = Esp2::new();
        c.regs.clone_from(&s.regs);
        c.code.clone_from(&s.code);
        c.dram.clone_from(&s.dram);
        (c.mac, c.macp, c.alu_dst, c.alu_val, c.rd_dst, c.rd_val) =
            (s.mac, s.macp, s.alu_dst, s.alu_val, s.rd_dst, s.rd_val);
        c
    }

    /// Runs `len` lines both ways and describes the first difference.
    fn mismatch(start: &Esp2, len: usize) -> Option<String> {
        let (mut slow, mut fast) = (copy(start), copy(start));
        for i in 0..len {
            let l = slow.code[i];
            slow.line(&l);
        }
        let mut traces = Traces::new();
        let t = traces
            .get(&fast.code, 0, (fast.alu_dst, fast.rd_dst))
            .expect("straight-line code compiles");
        assert_eq!(usize::from(t.pc), len);
        fast.run_trace(&t, &mut traces);
        slow.flush();
        fast.flush();
        if let Some(i) = (0..TRASH).find(|&i| slow.regs[at(i)] != fast.regs[at(i)]) {
            return Some(format!("register {i:#x}: {}", traces.listing()));
        }
        let state = |e: &Esp2| (e.mac, e.macp, e.ccr, e.cmr, e.pc, e.npc);
        if state(&slow) != state(&fast) {
            return Some(format!(
                "{:x?} became {:x?}: {}",
                state(&slow),
                state(&fast),
                traces.listing()
            ));
        }
        (slow.dram != fast.dram).then(|| "delay memory".to_owned())
    }
}
