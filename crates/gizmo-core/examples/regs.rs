//! Developer tool: logs OTTO48 writes caused by a MIDI note.
use gizmo_core::machine::Machine;
fn main() {
    let img = std::fs::read(std::env::args().nth(1).expect("flash image")).unwrap();
    let mut m = Machine::new(img.into(), vec![0i16; 1 << 21].into());
    for _ in 0..44100 * 7 {
        m.frame();
    }
    println!("strays {:x?}", m.board.strays);
    for i in 0..8 {
        println!(
            "ser out line {i}: {:x?} conf {:x}",
            m.board.esp.ser_out[i],
            m.board.esp.reg(0x3f2)
        );
    }
    m.board.otto_log = Some(vec![]);
    m.midi(&[0x90, 60, 100]);
    let mut last = 0;
    for f in 0..2000 {
        m.frame();
        let log = m.board.otto_log.as_mut().unwrap();
        for (pc, r, v) in log.drain(..) {
            println!("{f:5} {pc:06x} {r:02x} = {v:08x}");
            last += 1;
        }
        if last > 400 {
            break;
        }
    }
}
