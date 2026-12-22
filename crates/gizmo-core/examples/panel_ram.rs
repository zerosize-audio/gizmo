//! Developer tool: drives every panel setting to both ends of its range.
use gizmo_core::{machine::Machine, os_image, settings::SETTINGS, wave_rom};
fn main() {
    let f = os_image::load(&std::fs::read(std::env::args().nth(1).unwrap()).unwrap()).unwrap();
    let rom = wave_rom::synthesize(&f).unwrap();
    let probe = |i: usize| {
        let s = &SETTINGS[i];
        let mut m = Machine::new(f.clone(), rom.clone());
        m.boot();
        let from = m.setting(s);
        let mut out = format!("{i:2} {:14} {from:4} |", s.name);
        for v in [s.min, s.max, s.min + (s.max - s.min) / 3] {
            let mut used = 0;
            let ok = m.set(s, v, &mut |m, n| {
                used += n;
                m.skip(n)
            });
            m.skip(44100);
            out += &format!(
                " {v}:{} {} {:?} {}ms",
                if ok { "ok" } else { "NO" },
                m.setting(s),
                m.panel.text(),
                used * 10 / 441
            );
        }
        out
    };
    let probe = &probe;
    std::thread::scope(|s| {
        let h: Vec<_> = (0..4)
            .map(|t| {
                s.spawn(move || {
                    (t..SETTINGS.len())
                        .step_by(4)
                        .map(|i| (i, probe(i)))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut all: Vec<_> = h.into_iter().flat_map(|h| h.join().unwrap()).collect();
        all.sort();
        for (_, l) in all {
            println!("{l}");
        }
    });
}
