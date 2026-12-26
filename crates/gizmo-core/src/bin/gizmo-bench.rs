//! Command-line renderer and benchmark for the emulation core.
//!
//! ```text
//! gizmo-bench <OS file> [--rom <4 MB dump>] [--preset N] [--notes 60,64,67]
//!             [--seconds S] [--hold S] [--wav out.wav] [--bench] [--dac]
//! ```

use std::error::Error;
use std::process::ExitCode;
use std::time::Instant;

use gizmo_core::dac::Dac;
use gizmo_core::machine::{Machine, SAMPLE_RATE};
use gizmo_core::{os_image, wave_rom};

/// Frames per call, as a typical audio host would ask for.
const BLOCK: usize = 256;

struct Options {
    os: String,
    rom: Option<String>,
    preset: u8,
    notes: Vec<u8>,
    seconds: f32,
    hold: f32,
    wav: Option<String>,
    dac: bool,
}

fn options() -> Result<Options, Box<dyn Error>> {
    let mut o = Options {
        os: String::new(),
        rom: None,
        preset: 0,
        notes: vec![48, 60, 64, 67],
        seconds: 4.0,
        hold: 2.5,
        wav: None,
        dac: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "--rom" => o.rom = Some(value()?),
            "--preset" => o.preset = value()?.parse()?,
            "--notes" => {
                o.notes = value()?
                    .split(',')
                    .map(str::parse)
                    .collect::<Result<_, _>>()?
            }
            "--seconds" => o.seconds = value()?.parse()?,
            "--hold" => o.hold = value()?.parse()?,
            "--wav" => o.wav = Some(value()?),
            // The output converter as well, at the instrument's own rate.
            "--dac" => o.dac = true,
            // Full polyphony: as many held notes as the instrument has voices.
            "--bench" => {
                o.notes = (36..84).collect();
                o.hold = f32::MAX;
            }
            _ if o.os.is_empty() && !a.starts_with('-') => o.os = a,
            _ => return Err(format!("unknown argument {a}").into()),
        }
    }
    if o.os.is_empty() {
        Err(
            "usage: gizmo-bench <OS file> [--bench] [--preset N] [--notes 60,64] [--wav out.wav]"
                .into(),
        )
    } else {
        Ok(o)
    }
}

fn wav(audio: &[[f32; 2]]) -> Vec<u8> {
    let bytes = audio.len() as u32 * 4;
    let mut f = Vec::with_capacity(44 + bytes as usize);
    f.extend(b"RIFF");
    f.extend((36 + bytes).to_le_bytes());
    f.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    f.extend(SAMPLE_RATE.to_le_bytes());
    f.extend((SAMPLE_RATE * 4).to_le_bytes());
    f.extend(b"\x04\0\x10\0data");
    f.extend(bytes.to_le_bytes());
    f.extend(
        audio
            .iter()
            .flatten()
            .flat_map(|x| ((x * 32_767.0) as i16).to_le_bytes()),
    );
    f
}

fn run() -> Result<(), Box<dyn Error>> {
    let o = options()?;
    let flash = os_image::load(&std::fs::read(&o.os)?)?;
    let rom = match &o.rom {
        Some(p) => wave_rom::from_dump(&std::fs::read(p)?).ok_or("not a 4 MB wave ROM dump")?,
        None => wave_rom::synthesize(&flash).ok_or("no wave directory in this OS")?,
    };
    let t = Instant::now();
    let mut m = Machine::new(flash, rom);
    let boot = m.boot();
    let boot_ms = t.elapsed().as_secs_f64() * 1e3;
    if !boot {
        return Err("the OS did not finish booting".into());
    }
    m.midi(&[0xC0, o.preset]);
    m.skip(SAMPLE_RATE as usize / 2);
    for &n in &o.notes {
        m.midi(&[0x90, n, 100]);
    }
    let total = (o.seconds * SAMPLE_RATE as f32) as usize;
    let release = (o.hold * SAMPLE_RATE as f32) as usize;
    let mut audio = vec![[0.0; 2]; total];
    let mut voices = 0;
    let mut dac = o.dac.then(|| Dac::new(f64::from(SAMPLE_RATE)));
    let t = Instant::now();
    let mut at = 0;
    while at < total {
        if at == release {
            for &n in &o.notes {
                m.midi(&[0x80, n, 64]);
            }
        }
        let end = (at + BLOCK)
            .min(total)
            .min(if at < release { release } else { total });
        m.render(&mut audio[at..end]);
        if let Some(dac) = &mut dac {
            for x in &mut audio[at..end] {
                dac.push(*x);
                *x = dac.output(0, 0.0);
            }
        }
        voices = voices.max(m.voices());
        at = end;
    }
    let speed = f64::from(o.seconds) / t.elapsed().as_secs_f64();
    let peak = audio.iter().flatten().fold(0f32, |p, x| p.max(x.abs()));
    let hash = audio
        .iter()
        .flatten()
        .fold(0xCBF2_9CE4_8422_2325u64, |h, x| {
            (h ^ u64::from(x.to_bits())).wrapping_mul(0x100_0000_01B3)
        });
    println!(
        "boot_ms={boot_ms:.0} realtime_x={speed:.1} voices={voices} peak={peak:.4} hash={hash:016x} display='{}' strays={}",
        m.panel.text(),
        m.board.strays.len()
    );
    if let Some(p) = o.wav {
        std::fs::write(p, wav(&audio))?;
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("gizmo-bench: {e}");
            ExitCode::FAILURE
        }
    }
}
