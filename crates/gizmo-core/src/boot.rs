//! Our own stand-in for the 16 KB boot sector.
//!
//! Ensoniq's update file starts at 0x4000; the boot sector below it never left
//! the factory. The operating system needs four things from it: a stack
//! pointer, a way in, a routine that burns data into flash (used by Save and
//! by received dumps) and one that receives an OS update. This module supplies
//! the first three as original 68000 code that the emulated CPU runs, and
//! makes the last return at once.

use crate::machine::OS_START;

const TRAP: usize = 0x400;
const RETURN: usize = 0x402;
const BURN: usize = 0x500;
/// Slot the OS copies the address of the burn routine from.
const BURN_SLOT: usize = 0x3EC;
/// Slot the OS calls when an OS update arrives.
const UPDATE_SLOT: usize = 0x3F8;

/// `burn(dst, src, len, work, 64K)`, arguments on the stack, status in D0.
///
/// Flash can only be erased 64 KB at a time, so the routine rebuilds the whole
/// sector in the work buffer, erases it and programs it again. The caller may
/// pass data that already lies in the work buffer, hence the overlapping move.
#[rustfmt::skip]
const BURN_CODE: &[u16] = &[
    0x48E7, 0x3838,                 //       movem.l d2-d4/a2-a4,-(sp)
    0x206F, 0x001C,                 //       movea.l 28(sp),a0      ; dst
    0x226F, 0x0020,                 //       movea.l 32(sp),a1      ; src
    0x242F, 0x0024,                 //       move.l  36(sp),d2      ; len
    0x246F, 0x0028,                 //       movea.l 40(sp),a2      ; work
    0x2008,                         //       move.l  a0,d0
    0x0280, 0x0000, 0xFFFF,         //       andi.l  #$FFFF,d0      ; offset
    0x2648,                         //       movea.l a0,a3
    0x97C0,                         //       suba.l  d0,a3          ; sector
    0x49F2, 0x0800,                 //       lea     (a2,d0.l),a4
    // Put the new data in its place in the work buffer.
    0xB3CC,                         //       cmpa.l  a4,a1
    0x6726,                         //       beq.s   moved
    0x6216,                         //       bhi.s   up
    0xD3C2,                         //       adda.l  d2,a1
    0x41F4, 0x2800,                 //       lea     (a4,d2.l),a0
    0x2202,                         //       move.l  d2,d1
    0xE289,                         //       lsr.l   #1,d1
    0x6002,                         //       bra.s   down1
    0x3121,                         // down: move.w  -(a1),-(a0)
    0x5381,                         // down1: subq.l #1,d1
    0x64FA,                         //       bcc.s   down
    0x6000, 0x0010,                 //       bra.w   moved
    0x204C,                         // up:   movea.l a4,a0
    0x2202,                         //       move.l  d2,d1
    0xE289,                         //       lsr.l   #1,d1
    0x6002,                         //       bra.s   up1
    0x30D9,                         // up0:  move.w  (a1)+,(a0)+
    0x5381,                         // up1:  subq.l  #1,d1
    0x64FA,                         //       bcc.s   up0
    // Bits can be cleared without an erase; see whether that is enough.
    0x206F, 0x001C,                 // moved: movea.l 28(sp),a0
    0x224C,                         //       movea.l a4,a1
    0x2202,                         //       move.l  d2,d1
    0xE289,                         //       lsr.l   #1,d1
    0x3618,                         // test: move.w  (a0)+,d3
    0x3819,                         //       move.w  (a1)+,d4
    0xC644,                         //       and.w   d4,d3
    0xB644,                         //       cmp.w   d4,d3
    0x6614,                         //       bne.s   full
    0x5381,                         //       subq.l  #1,d1
    0x66F2,                         //       bne.s   test
    0x206F, 0x001C,                 //       movea.l 28(sp),a0
    0x224C,                         //       movea.l a4,a1
    0x2202,                         //       move.l  d2,d1
    0xE289,                         //       lsr.l   #1,d1
    0x5381,                         //       subq.l  #1,d1
    0x6000, 0x0060,                 //       bra.w   prog
    // It is not: fill the rest of the buffer from the sector.
    0x204B,                         // full: movea.l a3,a0
    0x224A,                         //       movea.l a2,a1
    0x7200,                         //       moveq   #0,d1
    0xB280,                         // fill: cmp.l   d0,d1
    0x6508,                         //       bcs.s   take
    0x2601,                         //       move.l  d1,d3
    0x9680,                         //       sub.l   d0,d3
    0xB682,                         //       cmp.l   d2,d3
    0x6502,                         //       bcs.s   skip
    0x3290,                         // take: move.w  (a0),(a1)
    0x5488,                         // skip: addq.l  #2,a0
    0x5489,                         //       addq.l  #2,a1
    0x5481,                         //       addq.l  #2,d1
    0x0C81, 0x0001, 0x0000,         //       cmpi.l  #$10000,d1
    0x66E4,                         //       bne.s   fill
    // Erase the sector.
    0x33FC, 0x00AA, 0x0000, 0xAAAA, //       move.w  #$AA,$AAAA
    0x33FC, 0x0055, 0x0000, 0x5554, //       move.w  #$55,$5554
    0x33FC, 0x0080, 0x0000, 0xAAAA, //       move.w  #$80,$AAAA
    0x33FC, 0x00AA, 0x0000, 0xAAAA, //       move.w  #$AA,$AAAA
    0x33FC, 0x0055, 0x0000, 0x5554, //       move.w  #$55,$5554
    0x36BC, 0x0030,                 //       move.w  #$30,(a3)
    0x0C53, 0xFFFF,                 // busy: cmpi.w  #$FFFF,(a3)
    0x66FA,                         //       bne.s   busy
    // Program every word that is not already blank.
    0x204B,                         //       movea.l a3,a0
    0x224A,                         //       movea.l a2,a1
    0x223C, 0x0000, 0x7FFF,         //       move.l  #$7FFF,d1
    0x3619,                         // prog: move.w  (a1)+,d3
    0x0C43, 0xFFFF,                 //       cmpi.w  #$FFFF,d3
    0x671E,                         //       beq.s   next
    0x33FC, 0x00AA, 0x0000, 0xAAAA, //       move.w  #$AA,$AAAA
    0x33FC, 0x0055, 0x0000, 0x5554, //       move.w  #$55,$5554
    0x33FC, 0x00A0, 0x0000, 0xAAAA, //       move.w  #$A0,$AAAA
    0x3083,                         //       move.w  d3,(a0)
    0xB650,                         // wait: cmp.w   (a0),d3
    0x66FC,                         //       bne.s   wait
    0x5488,                         // next: addq.l  #2,a0
    0x51C9, 0xFFD6,                 //       dbra    d1,prog
    0x7000,                         //       moveq   #0,d0          ; success
    0x4CDF, 0x1C1C,                 //       movem.l (sp)+,d2-d4/a2-a4
    0x4E75,                         //       rts
];

/// Fills the boot sector of `flash`.
pub fn install(flash: &mut [u8], stack: u32) {
    let entry: [u8; 4] = flash[0x4004..0x4008].try_into().expect("four bytes");
    flash[..OS_START].fill(0xFF);
    for v in flash[..TRAP].as_chunks_mut::<4>().0 {
        *v = (TRAP as u32).to_be_bytes();
    }
    let mut long = |at: usize, v: [u8; 4]| flash[at..at + 4].copy_from_slice(&v);
    long(0, stack.to_be_bytes());
    long(4, entry);
    long(BURN_SLOT, (BURN as u32).to_be_bytes());
    long(UPDATE_SLOT, (RETURN as u32).to_be_bytes());
    // TRAP: bra.s *; RETURN: rts
    long(TRAP, [0x60, 0xFE, 0x4E, 0x75]);
    for (to, op) in flash[BURN..]
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(BURN_CODE)
    {
        *to = op.to_be_bytes();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every short branch must land on the start of an instruction we meant.
    #[test]
    fn branches_land_where_the_listing_says() {
        let target = |at: usize| (at as isize + 1 + BURN_CODE[at] as i8 as isize / 2) as usize;
        let find = |op: u16, nth: usize| {
            let mut hits = (0..BURN_CODE.len()).filter(|&i| BURN_CODE[i] == op);
            hits.nth(nth).expect("listed")
        };
        let moved = find(0x206F, 1);
        assert_eq!(target(find(0x6726, 0)), moved, "beq moved");
        assert_eq!(target(find(0x6216, 0)), find(0x204C, 0), "bhi up");
        assert_eq!(target(find(0x64FA, 0)), find(0x3121, 0), "bcc down");
        assert_eq!(target(find(0x64FA, 1)), find(0x30D9, 0), "bcc up0");
        let far = find(0x6000, 0);
        assert_eq!(
            far + 1 + BURN_CODE[far + 1] as usize / 2,
            moved,
            "bra moved"
        );
        assert_eq!(target(find(0x6614, 0)), find(0x204B, 0), "bne full");
        assert_eq!(target(find(0x66F2, 0)), find(0x3618, 0), "bne test");
        let far = find(0x6000, 1);
        assert_eq!(
            far + 1 + BURN_CODE[far + 1] as usize / 2,
            find(0x3619, 0),
            "bra prog"
        );
        assert_eq!(target(find(0x6508, 0)), find(0x3290, 0), "bcs take");
        assert_eq!(target(find(0x6502, 0)), find(0x5488, 0), "bcs skip");
        assert_eq!(target(find(0x66E4, 0)), find(0xB280, 0), "bne fill");
        assert_eq!(target(find(0x671E, 0)), find(0x5488, 1), "beq next");
        let dbra = find(0x51C9, 0);
        let back = BURN_CODE[dbra + 1] as i16 as isize / 2;
        assert_eq!(
            (dbra as isize + 1 + back) as usize,
            find(0x3619, 0),
            "dbra prog"
        );
    }
}
