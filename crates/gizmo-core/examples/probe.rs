//! Developer tool: exercises every button and knob and prints what changes.
use gizmo_core::{machine::Machine, panel::Led};
fn run(m: &mut Machine, ms: u32) {
    for _ in 0..ms * 441 / 10 {
        m.frame();
    }
}
fn leds(m: &Machine) -> String {
    m.panel
        .leds
        .iter()
        .enumerate()
        .filter(|l| *l.1 != Led::Off)
        .map(|(i, l)| format!("{i:x}{}", if *l == Led::Flash { "*" } else { "" }))
        .collect::<Vec<_>>()
        .join(",")
}
fn boot(img: &[u8]) -> Machine {
    let mut m = Machine::new(img.into(), vec![1000i16; 1 << 21].into());
    run(&mut m, 4000);
    m.midi_out();
    m
}
fn main() {
    let img = std::fs::read(std::env::args().nth(1).expect("flash image")).unwrap();
    let m = boot(&img);
    println!("boot '{}' leds {}", m.panel.text(), leds(&m));
    for b in 0..34 {
        let mut m = boot(&img);
        let mut line = format!("button {b:02x}: ");
        for _ in 0..3 {
            m.button(b, true);
            run(&mut m, 60);
            m.button(b, false);
            run(&mut m, 100);
            let a = m.panel.text();
            run(&mut m, 1200);
            line += &format!("['{a}'>'{}' {}] ", m.panel.text(), leds(&m));
        }
        println!("{line} midi {:02x?}", m.midi_out());
    }
    for k in 0..26 {
        let mut m = boot(&img);
        let mut line = format!("knob {k:2}: ");
        for v in [700, 1023, 0] {
            m.knob(k, v);
            run(&mut m, 150);
            line += &format!("{v}:'{}' ", m.panel.text());
        }
        println!("{line} leds {} midi {:02x?}", leds(&m), m.midi_out());
    }
}
