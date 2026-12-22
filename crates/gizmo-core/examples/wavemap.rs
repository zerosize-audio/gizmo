//! Developer tool: lists the wave number and checksum behind each panel wave.
use gizmo_core::machine::Machine;
fn run(m: &mut Machine, ms: u32) {
    for _ in 0..ms * 441 / 10 {
        m.frame();
    }
}
fn main() {
    let img = std::fs::read(std::env::args().nth(1).expect("flash image")).unwrap();
    let mut m = Machine::new(img.into(), vec![0i16; 1 << 21].into());
    run(&mut m, 2600);
    for _ in 0..40 {
        m.button(8, true);
        run(&mut m, 40);
        m.button(8, false);
        run(&mut m, 80);
        if m.panel.text() == "nrPn" {
            break;
        }
    }
    run(&mut m, 2500);
    for _ in 0..3 {
        m.button(13, true);
        run(&mut m, 40);
        m.button(13, false);
        run(&mut m, 300);
        if m.panel.text().starts_with("0n") {
            break;
        }
    }
    m.midi_out();
    let mut last = String::new();
    for k in (0..1024).step_by(6) {
        m.knob(10, k);
        run(&mut m, 60);
        let t = m.panel.text();
        let o = m.midi_out();
        if t != last {
            println!("{t} {:02x?}", o);
            last = t;
        }
    }
}
