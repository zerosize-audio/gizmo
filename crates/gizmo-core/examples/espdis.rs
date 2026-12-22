//! Developer tool: disassembles the ESP2 program the OS has loaded.
use gizmo_core::machine::Machine;
const ALU: [&str; 32] = [
    "ADD", "ADDV", "ADDC", "SUB", "SUBV", "SUBB", "MAX", "MIN", "AND", "OR", "XOR", "MOV", "RECT",
    "AVG", "AMDF", "AS", "LS", "ASDH", "ASDL", "LSDH", "LSDL", "BREV", "DREV", "LIM", "HOST",
    "BIOZ", "SUBR", "MOVcc", "Jcc", "JScc", "RScc", "REPT",
];
fn main() {
    let img = std::fs::read(std::env::args().nth(1).expect("flash image")).unwrap();
    let mut m = Machine::new(img.into(), vec![0i16; 1 << 21].into());
    for _ in 0..44100 * 7 {
        m.frame();
    }
    let e = &m.board.esp;
    let n = |a: u16| match a {
        0x3e0..=0x3ef => format!(
            "SER{}{}",
            (0x3ef - a) / 2,
            if a & 1 != 0 { 'L' } else { 'R' }
        ),
        0x1e0..=0x1ef => format!("DOL{:X}", 0x1ef - a),
        0x1f0..=0x1ff => format!("DIL{:X}", 0x1ff - a),
        0x1cc => "ONE".into(),
        0x1cb => "-1".into(),
        0x1cd => "HALF".into(),
        0x3ff => "0".into(),
        0x1d4 => "MACRL".into(),
        0x1ce => "HCNTL".into(),
        0x1df => "CCR".into(),
        0x1de => "CMR".into(),
        0x1d5 => "SHIFT".into(),
        0x1d0 => "MACP_LS".into(),
        0x1d1 => "MACL".into(),
        0x1d2 => "MACP_HC".into(),
        0x1d3 => "MACH".into(),
        0x3f8 => "INDINC".into(),
        0x3f9 => "IND".into(),
        0x3f0 => "INDDEC".into(),
        0x3f1 => "REF".into(),
        a => format!("{a:03x}"),
    };
    for r in (0x200..0x220u16).chain(0xb8..0x100).chain(0x3c0..0x400) {
        print!("{r:03x}={:06x} ", e.reg(r) & 0xffffff);
    }
    println!();
    for i in 0..300 {
        let v = e
            .instruction(i)
            .iter()
            .fold(0u128, |v, &b| v << 8 | b as u128);
        let f = |lo: u32, k: u32| (v >> lo & ((1 << k) - 1)) as u16;
        let sk = |b| if f(b, 1) != 0 { "?" } else { " " };
        println!(
            "{i:03x}: {:>5}{} {:>7} {:>7} > {:<7} | m{:02x}{} s{:<2} {:>7} {:>7} > {:<7} | {}{} {:03x} r{} {:x}",
            ALU[f(61, 5) as usize],
            sk(60),
            n(f(86, 10)),
            n(f(76, 10)),
            n(f(66, 10)),
            f(25, 5),
            sk(20),
            f(21, 4) as i32 - 7,
            n(f(50, 10)),
            n(f(40, 10)),
            n(f(30, 10)),
            ["RD", "WR", "RDU", "WRU", "RD1", "WR1", "--", "UPD"][f(8, 3) as usize],
            sk(0),
            f(11, 9) | 0x200,
            f(5, 3),
            f(1, 4)
        );
    }
}
