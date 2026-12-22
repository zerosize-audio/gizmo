//! Developer tool: finds the RAM bytes that follow each NRPN parameter.
use gizmo_core::{machine::Machine, os_image, wave_rom};
fn nrpn(m: &mut Machine, ch: u8, msb: u8, lsb: u8, v: i32) {
    let v = v as u32 & 0x3FFF;
    for (cc, d) in [
        (0x63, msb),
        (0x62, lsb),
        (0x06, (v >> 7) as u8),
        (0x26, (v & 127) as u8),
    ] {
        m.midi(&[0xB0 | ch, cc, d]);
    }
    m.skip(44 * 14);
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let f = os_image::load(&std::fs::read(&a[1]).unwrap()).unwrap();
    let rom = wave_rom::synthesize(&f).unwrap();
    let ch: u8 = a[2].parse().unwrap();
    let blocks: Vec<u8> = a[3..].iter().map(|x| x.parse().unwrap()).collect();
    let job = |msb: u8| {
        let mut m = Machine::new(f.clone(), rom.clone());
        m.boot();
        let mut lines = vec![];
        for lsb in 0..=127u8 {
            if msb == 1 && lsb > 35 || msb > 1 && msb % 2 == 1 && lsb > 9 {
                break;
            }
            let snap = |m: &mut Machine, v: i32| {
                nrpn(m, ch, msb, lsb, v);
                m.board.ram.to_vec()
            };
            // Two value pairs, so parameters with small ranges show too.
            let mut hits = String::new();
            for (x, y) in [(1, 0), (2, 1), (5, 3), (40, 21), (-20, -9)] {
                let s = [
                    snap(&mut m, x),
                    snap(&mut m, y),
                    snap(&mut m, x),
                    snap(&mut m, y),
                ];
                let h: Vec<usize> = (0..s[0].len())
                    .filter(|&i| {
                        s[0][i] == x as u8
                            && s[1][i] == y as u8
                            && s[2][i] == x as u8
                            && s[3][i] == y as u8
                    })
                    .collect();
                hits += &format!(" {x}/{y}:");
                for i in h.iter().take(7) {
                    hits += &format!(" {i:05x}");
                }
                if h.len() > 7 {
                    hits += &format!(" +{}", h.len() - 7);
                }
            }
            lines.push(format!("{msb:02x}/{lsb:02x}{hits}"));
        }
        lines.join("\n")
    };
    std::thread::scope(|s| {
        let h: Vec<_> = blocks.iter().map(|&b| s.spawn(move || job(b))).collect();
        for h in h {
            println!("{}", h.join().unwrap());
        }
    });
}
