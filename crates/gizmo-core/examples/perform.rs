//! Developer tool: plays a list of timed events and writes the result as WAV,
//! for comparisons with recordings of the instrument.
//!
//! ```text
//! perform <OS file> <score> <seconds> <out.wav> [--regs] [--rom <4 MB dump or zip of wavetables>]
//! ```
//!
//! A line of the score is a time in seconds and one of `midi <hex bytes>`,
//! `button <n> <0|1>`, `knob <n> <position>`,
//! `edit <sound> <oscillator> <parameter> <value>` or `show`, which lists the
//! parameters of the sounds that play. Times before zero happen while
//! nothing is recorded. `--regs` lists the filter and volume registers of the
//! voices. The built-in demo songs start with buttons 25 and 13 held together,
//! then 13 again.
use gizmo_core::machine::Machine;
use gizmo_core::params::{
    ENVELOPES, FILTER_1, FILTER_2, LEVEL, LFO, OSCILLATORS, PITCH, SOUNDS, WAVE,
};
use gizmo_core::tables::Tables;
use gizmo_core::{os_image, wave_rom};

fn show(m: &Machine) {
    for (s, o) in (0..SOUNDS).flat_map(|s| (0..OSCILLATORS).map(move |o| (s, o))) {
        let values = [LEVEL, PITCH, WAVE, FILTER_1, FILTER_2, ENVELOPES[1], LFO]
            .into_iter()
            .flatten()
            .map(|p| format!("{} {}={}", p.id, p.name, m.value(s, o, p)));
        eprintln!("S{s}.{o} {}", values.collect::<Vec<_>>().join(", "));
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let [os, score, seconds, out, rest @ ..] = &a[..] else {
        return Err("usage: perform <OS file> <score> <seconds> <out.wav> [--regs]".into());
    };
    let flash = os_image::load(&std::fs::read(os)?)?;
    let own = rest.iter().skip_while(|r| *r != "--rom").nth(1);
    let rom = match own.map(std::fs::read).transpose()? {
        Some(file) if file.starts_with(b"PK") => {
            wave_rom::synthesize_from(&flash, &Tables::read(&file)?)
        }
        Some(file) => wave_rom::from_dump(&file),
        None => wave_rom::synthesize(&flash),
    }
    .ok_or("no wave ROM")?;
    let score = std::fs::read_to_string(score)?;
    let mut events: Vec<(i64, Vec<&str>)> = vec![];
    for line in score.lines().filter(|l| !l.trim().is_empty()) {
        let mut words = line.split_whitespace();
        let at: f64 = words.next().ok_or("no time")?.parse()?;
        events.push(((at * 44_100.0) as i64, words.collect()));
    }
    events.sort_by_key(|e| e.0);
    let mut m = Machine::new(flash, rom);
    assert!(m.boot(), "the operating system does not start");
    let mut now = events.first().map_or(0, |e| e.0.min(0));
    let end = (seconds.parse::<f64>()? * 44_100.0) as i64;
    let mut audio = vec![];
    let mut next = events.iter().peekable();
    let mut frame = [[0.0f32; 2]; 32];
    while now < end {
        while let Some((_, e)) = next.next_if(|e| e.0 <= now) {
            match e[..] {
                ["midi", ref bytes @ ..] => {
                    let bytes: Result<Vec<u8>, _> =
                        bytes.iter().map(|b| u8::from_str_radix(b, 16)).collect();
                    m.midi(&bytes?);
                }
                ["button", n, down] => m.button(n.parse()?, down == "1"),
                ["knob", n, to] => m.knob(n.parse()?, to.parse()?),
                ["edit", s, o, p, v] => m.edit(s.parse()?, o.parse()?, p.parse()?, v.parse()?),
                ["show"] => show(&m),
                _ => return Err(format!("unknown event {e:?}").into()),
            }
            if now < 0 {
                m.skip(4_410);
                eprintln!("{e:?} [{}]", m.panel.text());
            }
        }
        m.render(&mut frame);
        if now >= 0 {
            audio.extend_from_slice(&frame);
        }
        if rest.iter().any(|r| r == "--regs") && now >= 0 && now % 11_040 < 32 {
            for (i, v) in m
                .board
                .otto
                .v
                .iter()
                .enumerate()
                .filter(|(_, v)| v.cr & 3 == 0)
            {
                let (k1, k2) = m.board.otto.filter_registers(i);
                let mut chip = m.board.otto.clone();
                chip.write(0x7C, i as u32);
                println!(
                    "{:.2} {i} {:x} {} {k1} {k2} {:x} {} {}",
                    now as f64 / 44_100.0,
                    v.cr,
                    v.fc,
                    v.res(),
                    chip.read(0x08),
                    chip.read(0x10)
                );
            }
        }
        now += 32;
    }
    let bytes = audio.len() as u32 * 8;
    let mut wav = [b"RIFF".as_slice(), &(36 + bytes).to_le_bytes(), b"WAVEfmt "].concat();
    for x in [16u32, 3 | 2 << 16, 44_100, 44_100 * 8, 8 | 32 << 16] {
        wav.extend(x.to_le_bytes());
    }
    wav.extend(b"data");
    wav.extend(bytes.to_le_bytes());
    wav.extend(audio.iter().flatten().flat_map(|x| x.to_le_bytes()));
    std::fs::write(out, wav)?;
    Ok(())
}
