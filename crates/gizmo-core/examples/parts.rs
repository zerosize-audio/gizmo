//! Developer tool: time spent in each chip under a full-polyphony load.
//! `parts <OS> [all|esp|otto|cpu]`
use gizmo_core::{machine::Machine, os_image, wave_rom};
use std::time::Instant;

#[inline(never)]
fn run_esp(m: &mut Machine, n: usize) {
    for _ in 0..n {
        m.board.esp.sample();
    }
}
#[inline(never)]
fn run_otto(m: &mut Machine, n: usize) {
    let mut b = [[0.0; 2]; 16];
    for _ in 0..n {
        m.board.otto.sample(&mut b);
    }
}
#[inline(never)]
fn run_cpu(m: &mut Machine, cycles: u64) -> u64 {
    let (c, mut n) = (m.cpu.cycles, 0);
    while m.cpu.cycles - c < cycles {
        m.step();
        n += 1;
    }
    n
}
#[inline(never)]
fn run_all(m: &mut Machine, n: usize) {
    m.skip(n);
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let only = a.get(2).map_or("", String::as_str);
    let scale: f64 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let f = os_image::load(&std::fs::read(&a[1]).unwrap()).unwrap();
    let rom = wave_rom::synthesize(&f).unwrap();
    let mut m = Machine::new(f, rom);
    m.boot();
    for k in 36..84 {
        m.midi(&[0x90, k, 100]);
    }
    run_all(&mut m, 22_050);
    let n = (44_100.0 * scale) as usize;
    let want = |s: &str| only.is_empty() || only == s;
    if only == "ops" {
        return print!("{}", m.board.esp.trace_listing());
    }
    // Best of five: the shared host adds noise in one direction only.
    let mut best = |name: &str, f: &mut dyn FnMut(&mut Machine)| {
        if want(name) {
            let t = (0..if scale < 1.0 { 1 } else { 5 })
                .map(|_| {
                    let t = Instant::now();
                    f(&mut m);
                    t.elapsed().as_secs_f64() * 1e3
                })
                .fold(f64::MAX, f64::min);
            println!("{name} {t:.0} ms, {} voices", m.voices());
        }
    };
    if only == "gap" {
        // How often does the CPU touch the audio chips?
        m.board.otto_log = Some(vec![]);
        let (mut touched, mut total) = (0, 0);
        for _ in 0..n {
            let k = m.board.otto_log.as_ref().map_or(0, Vec::len);
            run_all(&mut m, 1);
            let k2 = m.board.otto_log.as_ref().map_or(0, Vec::len);
            touched += usize::from(k2 != k);
            total += k2 - k;
        }
        return println!("{touched} of {n} frames see OTTO48 writes, {total} writes");
    }
    best("all", &mut |m| run_all(m, n));
    best("esp", &mut |m| run_esp(m, n));
    best("cpu", &mut |m| {
        let k = run_cpu(m, (16e6 * scale) as u64);
        if only == "cpu" {
            println!("{k} instructions");
        }
    });
    best("otto", &mut |m| run_otto(m, n));
}
