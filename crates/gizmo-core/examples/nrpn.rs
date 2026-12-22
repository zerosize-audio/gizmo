//! Developer tool: enables NRPN transmission and records what each control sends.
use gizmo_core::machine::Machine;
fn run(m: &mut Machine, ms: u32) {
    for _ in 0..ms * 441 / 10 {
        m.frame();
    }
}
fn tap(m: &mut Machine, b: u8) {
    m.button(b, true);
    run(m, 40);
    m.button(b, false);
    run(m, 80);
}
fn main() {
    let img = std::fs::read(std::env::args().nth(1).expect("flash image")).unwrap();
    let boot = || {
        let mut m = Machine::new(img.clone().into(), vec![1000i16; 1 << 21].into());
        run(&mut m, 2600);
        for _ in 0..40 {
            tap(&mut m, 8);
            if m.panel.text() == "nrPn" {
                break;
            }
        }
        run(&mut m, 1000);
        let was = m.panel.text();
        tap(&mut m, 0x0d);
        run(&mut m, 1500);
        let mut now = m.panel.text();
        for _ in 0..3 {
            if now.starts_with("0n") {
                break;
            }
            tap(&mut m, 0x0d);
            run(&mut m, 300);
            now += "/";
            now += &m.panel.text();
            if m.panel.text().starts_with("0n") {
                break;
            }
        }
        tap(&mut m, 0x0f);
        run(&mut m, 200);
        (m, format!("{was}->{now} osc {}", 0))
    };
    let jobs: Vec<(char, u8)> = (0..34)
        .map(|b| ('b', b))
        .chain((0..26).map(|k| ('k', k)))
        .collect();
    let part = |jobs: &[(char, u8)]| {
        jobs.iter()
            .map(|&(t, n)| {
                let (mut m, s) = boot();
                m.midi_out();
                let mut line = if n == 0 {
                    format!("[{s}] ")
                } else {
                    String::new()
                };
                for v in [900, 200, 600] {
                    if t == 'b' {
                        tap(&mut m, n);
                    } else {
                        m.knob(n as usize, v);
                        run(&mut m, 120);
                    }
                    let out = m.midi_out();
                    line += &format!("'{}' {:02x?}  ", m.panel.text(), &out[..out.len().min(24)]);
                }
                format!("{t}{n:02x}: {line}")
            })
            .collect::<Vec<_>>()
    };
    std::thread::scope(|s| {
        let h: Vec<_> = jobs
            .chunks(jobs.len().div_ceil(4))
            .map(|c| s.spawn(move || part(c)))
            .collect();
        for h in h {
            for l in h.join().unwrap() {
                println!("{l}");
            }
        }
    });
}
