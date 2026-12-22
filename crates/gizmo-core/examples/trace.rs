//! Developer tracing tool: boots an image and reports where it goes.
use gizmo_core::machine::Machine;
use std::collections::HashMap;

fn main() {
    let img = std::fs::read(std::env::args().nth(1).expect("flash image")).unwrap();
    let secs: f32 = std::env::args().nth(2).map_or(1.0, |s| s.parse().unwrap());
    let mut m = Machine::new(img.into(), vec![0i16; 1 << 21].into());
    let mut hot: HashMap<u32, u32> = HashMap::new();
    for f in 0..(secs * 44100.0) as u32 {
        m.frame();
        *hot.entry(m.cpu.pc).or_default() += 1;
        if m.board.duart.has_sent(0) {
            println!(
                "[{:.4}] panel<- {:02x?}",
                f as f32 / 44100.0,
                m.board.duart.take_sent(0)
            );
        }
    }
    println!(
        "pc={:06x} sr={:04x} illegal={} @{:06x}",
        m.cpu.pc,
        m.cpu.sr(),
        m.cpu.illegal,
        m.cpu.last_illegal_pc
    );
    let mut h: Vec<_> = hot.into_iter().collect();
    h.sort_by_key(|x| std::cmp::Reverse(x.1));
    for (pc, n) in h.iter().take(12) {
        println!("  {pc:06x} {n}");
    }
    println!("strays: {}", m.board.strays.len());
    for (s, n) in m.board.strays.iter().take(40) {
        println!("  {s:x?} x{n}");
    }
    for a in std::env::args().skip(3) {
        let a = usize::from_str_radix(&a, 16).unwrap();
        println!(
            "  [{a:x}] {:02x?}",
            &m.board.ram[a & 0x3ffff..(a & 0x3ffff) + 16]
        );
    }
    println!(
        "esp cntl={:02x} pc={:03x} lines={} peak={}",
        m.board.esp.host_cntl(),
        m.board.esp.pc(),
        m.board.esp.lines,
        m.board.esp.peak_lines
    );
}
