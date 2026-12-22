//! Developer tool: peak output of every preset with a loud ten-note chord.
use gizmo_core::{machine::Machine, os_image, wave_rom};
fn main() {
    let f = os_image::load(&std::fs::read(std::env::args().nth(1).unwrap()).unwrap()).unwrap();
    let rom = wave_rom::synthesize(&f).unwrap();
    let play = |p: u8| {
        let mut m = Machine::new(f.clone(), rom.clone());
        m.boot();
        m.midi(&[0xC0, p]);
        m.skip(20000);
        for n in [36, 48, 52, 55, 60, 64, 67, 72, 76, 79] {
            m.midi(&[0x90, n, 127]);
        }
        let mut audio = vec![[0.0f32; 2]; 66150];
        let mut mix = 0;
        for part in audio.chunks_mut(64) {
            m.render(part);
            mix = m.board.esp.mix.iter().fold(mix, |a, x| a.max(x.abs()));
        }
        (
            p + 1,
            audio.iter().flatten().fold(0f32, |a, x| a.max(x.abs())),
            mix as f32 / 8_388_608.0,
        )
    };
    let play = &play;
    let mut all: Vec<_> = std::thread::scope(|s| {
        let h: Vec<_> = (0..4)
            .map(|t| s.spawn(move || (t..64).step_by(4).map(play).collect::<Vec<_>>()))
            .collect();
        h.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    all.sort_by(|a, b| b.1.total_cmp(&a.1));
    println!(
        "loudest {:.3?}\nmedian {:.3?}\nquietest {:.4?}",
        &all[..5],
        all[32],
        &all[60..]
    );
}
