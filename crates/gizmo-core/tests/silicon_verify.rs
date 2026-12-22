//! End-to-end checks with the genuine operating system. They need the owner's
//! own firmware file and pass vacuously without it.

use gizmo_core::{
    machine::{Machine, SAMPLE_RATE},
    os_image,
    params::{self, preset},
    wave_rom,
};
use std::{path::PathBuf, sync::OnceLock};

type Images = (Box<[u8]>, Box<[i16]>);

/// Flash and wave ROM images, from `SYNTH_FW_PATH`/`SYNTH_ROM_PATH` or
/// `private-os/`. `None` skips the test.
fn images() -> Option<&'static Images> {
    static IMAGES: OnceLock<Option<Images>> = OnceLock::new();
    IMAGES
        .get_or_init(|| {
            let private = PathBuf::from(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../private-os/os/fizmo.img"
            ));
            let path = std::env::var_os("SYNTH_FW_PATH").map_or(private, PathBuf::from);
            let Ok(file) = std::fs::read(&path) else {
                eprintln!("skipped: no firmware at {}", path.display());
                return None;
            };
            let flash = os_image::load(&file).expect("the firmware file should be readable");
            let rom = match std::env::var_os("SYNTH_ROM_PATH") {
                Some(p) => wave_rom::from_dump(&std::fs::read(p).expect("wave ROM file")),
                None => wave_rom::synthesize(&flash),
            };
            Some((flash, rom.expect("a usable wave ROM")))
        })
        .as_ref()
}

fn booted() -> Option<Machine> {
    let (flash, rom) = images()?;
    let mut m = Machine::new(flash.clone(), rom.clone());
    assert!(m.boot(), "the panel never showed a preset");
    Some(m)
}

const fn ms(n: usize) -> usize {
    n * SAMPLE_RATE as usize / 1000
}

fn listen(m: &mut Machine, n: usize) -> Vec<[f32; 2]> {
    let mut audio = vec![[0.0; 2]; n];
    m.render(&mut audio);
    audio
}

fn rms(audio: &[[f32; 2]]) -> f32 {
    (audio.iter().map(|[l, r]| l * l + r * r).sum::<f32>() / audio.len() as f32).sqrt()
}

/// Share of the energy that sits in sample-to-sample changes: a cheap measure
/// of brightness.
fn brightness(audio: &[[f32; 2]]) -> f32 {
    let changes: Vec<_> = audio
        .array_windows()
        .map(|[a, b]| [b[0] - a[0], b[1] - a[1]])
        .collect();
    rms(&changes) / rms(audio)
}

/// Leaves only sound 1 playing, with a sustained saw on both oscillators.
fn plain_saw(m: &mut Machine) {
    for s in 1..4 {
        m.edit_preset(preset::enable(s), 0);
    }
    m.skip(ms(60));
    for osc in 0..2 {
        m.aim_wave(0, osc);
        m.skip(ms(60));
        m.turn_wave(1);
        m.skip(ms(60));
        for (id, v) in [(32, 127), (36, 0), (34, 0), (118, 127), (111, 0)] {
            m.edit(0, osc, id, v);
        }
        m.skip(ms(100));
    }
}

#[test]
fn boots_to_the_first_preset() {
    let Some(m) = booted() else { return };
    assert_eq!(m.panel.text(), "P 01");
    assert!(
        m.board.strays.is_empty(),
        "accesses outside the memory map: {:x?}",
        m.board.strays
    );
    assert!(!m.preset_name().is_empty());
    assert_eq!(m.preset_name(), m.preset_names()[0]);
}

#[test]
fn notes_sound_and_release() {
    let Some(mut m) = booted() else { return };
    assert_eq!(
        rms(&listen(&mut m, ms(50))),
        0.0,
        "silent before the first note"
    );
    m.midi(&[0x90, 60, 100]);
    let held = rms(&listen(&mut m, ms(500)));
    assert!(held > 1e-4, "level {held}");
    assert!(m.voices() > 0);
    m.midi(&[0x80, 60, 64]);
    m.skip(ms(6000));
    assert_eq!(rms(&listen(&mut m, ms(200))), 0.0, "silent again");
    assert_eq!(m.voices(), 0);
}

#[test]
fn every_parameter_reads_back_what_was_sent() {
    if images().is_none() {
        return;
    }
    let check = |sound: usize| {
        let mut m = booted().expect("checked above");
        for osc in 0..params::OSCILLATORS {
            for round in 0..2 {
                // Limits in one round, swapped in the other, so each value changes.
                let want =
                    |i: usize, p: &params::Param| if (i + round) % 2 == 0 { p.max } else { p.min };
                for (i, p) in params::all().enumerate() {
                    m.edit(sound, osc, p.id, want(i, p));
                    m.skip(ms(params::EDIT_MS));
                }
                m.skip(ms(60));
                for (i, p) in params::all().enumerate() {
                    let got = m.value(sound, osc, p);
                    assert_eq!(
                        got,
                        want(i, p),
                        "sound {sound} osc {osc} parameter {} {}",
                        p.id,
                        p.name
                    );
                }
            }
        }
    };
    std::thread::scope(|s| {
        (0..params::SOUNDS).for_each(|sound| drop(s.spawn(move || check(sound))))
    });
}

#[test]
fn the_wave_knob_reaches_every_wave() {
    let Some(mut m) = booted() else { return };
    let mut seen = std::collections::HashSet::new();
    let other = m.wave(1, 0);
    m.aim_wave(1, 1);
    m.skip(ms(60));
    for n in 1..=params::WAVES.len() {
        m.turn_wave(n);
        m.skip(ms(40));
        assert_eq!(m.panel.text().trim(), n.to_string());
        assert!(seen.insert(m.wave(1, 1)), "wave {n} repeats an earlier one");
    }
    assert_eq!(m.wave(1, 0), other, "the other oscillator keeps its wave");
}

#[test]
fn cutoff_edits_reach_the_chip_and_the_spectrum() {
    let Some(mut m) = booted() else { return };
    plain_saw(&mut m);
    let mut play = |cutoff: i16| {
        m.edit(0, 0, 32, cutoff);
        m.edit(0, 1, 32, cutoff);
        m.skip(ms(60));
        m.midi(&[0x90, 48, 100]);
        m.skip(ms(150));
        let k: u32 = {
            let playing = (0..48)
                .find(|&i| m.board.otto.v[i].cr & 3 == 0)
                .expect("a playing voice");
            m.board.otto.filter_registers(playing).0
        };
        let sound = listen(&mut m, ms(300));
        m.midi(&[0x80, 48, 64]);
        m.skip(ms(1500));
        (k, brightness(&sound))
    };
    let (open, closed) = (play(127), play(30));
    assert!(
        open.0 > closed.0,
        "K1 register {:x} against {:x}",
        open.0,
        closed.0
    );
    assert!(
        open.1 > 1.5 * closed.1,
        "brightness {} against {}",
        open.1,
        closed.1
    );
}

#[test]
fn presets_differ_and_all_of_them_play() {
    if images().is_none() {
        return;
    }
    // Independent instruments, so the presets can be checked side by side.
    let play = |program: u8| {
        let mut m = booted().expect("checked above");
        m.midi(&[0xC0, program]);
        m.skip(ms(400));
        assert_eq!(m.panel.text(), format!("P {:02}", program + 1));
        m.midi(&[0x90, 48, 110, 0x90, 60, 110, 0x90, 72, 110]);
        let audio = listen(&mut m, ms(900));
        assert!(
            audio
                .iter()
                .flatten()
                .all(|x| x.is_finite() && x.abs() <= 1.0)
        );
        assert!(m.board.strays.is_empty());
        (program, m.preset_name(), rms(&audio), brightness(&audio))
    };
    let mut heard: Vec<_> = std::thread::scope(|s| {
        let lanes: Vec<_> = (0..4)
            .map(|t| {
                s.spawn(move || {
                    (t..params::PRESETS as u8)
                        .step_by(4)
                        .map(play)
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        lanes
            .into_iter()
            .flat_map(|l| l.join().expect("no preset may fail"))
            .collect()
    });
    heard.sort_by_key(|h| h.0);
    let silent: Vec<_> = heard
        .iter()
        .filter(|h| h.2 < 1e-5)
        .map(|h| (h.0 + 1, &h.1))
        .collect();
    assert!(silent.is_empty(), "silent presets: {silent:?}");
    let distinct: std::collections::HashSet<_> = heard
        .iter()
        .map(|h| (h.2.to_bits(), h.3.to_bits()))
        .collect();
    assert!(
        distinct.len() > params::PRESETS / 2,
        "only {} different results",
        distinct.len()
    );
}
