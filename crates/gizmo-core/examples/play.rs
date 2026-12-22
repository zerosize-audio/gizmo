//! Developer tool: plays a note over a test-tone ROM and writes raw f32 stereo.
use gizmo_core::machine::Machine;
use std::io::Write;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let img = std::fs::read(&a[1]).unwrap();
    let rom: Vec<i16> = (0..1 << 21)
        .map(|i| ((i as f32 * 0.02).sin() * 20000.0) as i16)
        .collect();
    let mut m = Machine::new(img.into(), rom.into());
    for _ in 0..44100 * 5 {
        m.frame();
    }
    println!("{:?}", String::from_utf8_lossy(&m.board.duart.take_sent(1)));
    m.midi(&[0x90, 60, 100]);
    let mut out = std::fs::File::create(&a[2]).unwrap();
    for s in 0..8 {
        let (mut pk, mut e, mut busp) = (0f32, 0f32, [0i32; 32]);
        for _ in 0..22050 {
            let [l, r] = m.frame();
            pk = pk.max(l.abs()).max(r.abs());
            e += l * l;
            for (peak, now) in busp.iter_mut().zip(m.board.esp.mix) {
                *peak = (*peak).max(now.abs());
            }
            out.write_all(&l.to_le_bytes()).unwrap();
            out.write_all(&r.to_le_bytes()).unwrap();
        }
        println!(
            "{s}: peak {pk:.4} rms {:.4} mix {:x?} esp {}",
            (e / 22050.0).sqrt(),
            &busp[..20],
            m.board.esp.peak_lines
        );
        for v in m.board.otto.v.iter().filter(|v| v.cr & 3 == 0) {
            print!(" cr={:04x} fc={:x} acc={:x}", v.cr, v.fc, v.acc >> 15);
        }
        println!();
        if s == 3 {
            m.midi(&[0x80, 60, 0]);
        }
    }
}
