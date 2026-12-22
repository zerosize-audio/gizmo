//! End-to-end checks with the genuine operating system. They need the owner's
//! own firmware file and pass vacuously without it.

use gizmo_core::{
    machine::{Machine, SAMPLE_RATE},
    os_image,
    params::{self, preset},
    settings::{self, EFFECT, EFFECTS, FX_MIX, SETTINGS, Setting, VARIATION, VARIATIONS},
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
                let want = |i: usize, p: &params::Param| {
                    if (i + round).is_multiple_of(2) {
                        p.max
                    } else {
                        p.min
                    }
                };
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
    let other = m.wave(1, 0);
    m.aim_wave(1, 1);
    m.skip(ms(60));
    for n in 1..=params::WAVES.len() {
        m.turn_wave(n);
        m.skip(ms(40));
        assert_eq!(m.panel.text().trim(), n.to_string());
        assert_eq!(m.wave(1, 1), n);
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

#[test]
fn every_panel_setting_can_be_reached_with_the_buttons() {
    if images().is_none() {
        return;
    }
    let check = |s: &Setting| -> Option<String> {
        let mut m = booted()?;
        // The number of variations depends on the effect; four always exist.
        let max = if s.name == "Variation" { 3 } else { s.max };
        // Only a preset brings its own effect settings, -1.
        let min = if s.name == "Variation" { 0 } else { s.min };
        [min, max, i16::midpoint(min, max)]
            .into_iter()
            .find_map(|v| {
                let there = m.set(s, v, &mut |m, n| m.skip(n));
                (!there || m.setting(s) != v)
                    .then(|| format!("{}: wanted {v}, got {}", s.name, m.setting(s)))
            })
    };
    let failures: Vec<String> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..4)
            .map(|t| {
                scope.spawn(move || {
                    let own = SETTINGS.iter().skip(t).step_by(4);
                    own.filter_map(check).collect::<Vec<_>>()
                })
            })
            .collect();
        threads
            .into_iter()
            .flat_map(|t| t.join().expect("no panic in a checking thread"))
            .collect()
    });
    assert!(failures.is_empty(), "{failures:#?}");
}

fn press(m: &mut Machine, button: u8) {
    m.button(button, true);
    m.skip(400);
    m.button(button, false);
    m.skip(4000);
}

/// The boot sector's burn routine is ours; the rest of Save is the firmware's.
#[test]
fn save_keeps_an_edited_preset_in_flash() {
    let Some(mut m) = booted() else { return };
    m.midi(&[0xC0, 4]);
    m.skip(9000);
    let cutoff = &params::FILTER_1[1];
    let mix = &SETTINGS[settings::FX_MIX];
    m.edit(0, 0, cutoff.id, 17);
    m.skip(4000);
    assert!(m.set(mix, 99, &mut |m, n| m.skip(n)));
    (0..2).for_each(|_| press(&mut m, 0x0B));
    m.skip(2 * SAMPLE_RATE as usize);
    assert_eq!(m.panel.text(), "P 05", "the panel is alive after saving");
    assert!(m.board.flash_dirty);

    let (_, rom) = images().expect("booted from them");
    let mut again = Machine::new(m.board.flash.clone(), rom.clone());
    assert!(again.boot());
    again.midi(&[0xC0, 4]);
    again.skip(9000);
    assert_eq!(again.value(0, 0, cutoff), 17);
    assert_eq!(again.setting(mix), 99);
}

#[test]
fn both_factory_banks_have_names_and_known_waves() {
    let Some(mut m) = booted() else { return };
    let names = m.preset_names();
    assert_eq!(names.len(), 64);
    for (i, name) in names.iter().enumerate() {
        m.midi(&[0xC0, i as u8]);
        m.skip(3000);
        assert_eq!((m.preset(), &m.preset_name()), (i, name));
        for (s, o) in (0..4).flat_map(|s| [(s, 0), (s, 1)]) {
            assert_ne!(m.wave(s, o), 0, "{name}, sound {s}, oscillator {o}");
        }
    }
}

/// Both directions of the instrument's own System Exclusive format.
#[test]
fn an_exported_preset_loads_into_another_machine() {
    let Some(mut m) = booted() else { return };
    m.midi(&[0xC0, 40]);
    m.skip(9000);
    let cutoff = &params::FILTER_1[1];
    m.edit(2, 1, cutoff.id, 33);
    m.skip(4000);
    let syx = m.export().expect("the firmware dumps a saved preset");
    assert_eq!(syx[..5], [0xF0, 0x0F, 0x11, 0x01, 0x00]);

    let mut other = booted().expect("booted before");
    assert_ne!(other.preset_name(), m.preset_name());
    for b in syx {
        other.midi(&[b]);
        other.skip(15);
    }
    other.skip(SAMPLE_RATE as usize);
    assert_eq!(other.preset_name(), m.preset_name());
    assert_eq!(other.value(2, 1, cutoff), 33);
}

/// A preset gets its own effect program right after the start and whenever
/// the firmware takes effects, but not while it is still loading one.
#[test]
fn a_preset_brings_its_effect_unless_another_is_loading() {
    let Some(fresh) = booted() else { return };
    let after = |busy: bool, presets: &[u8]| {
        let mut m = fresh.clone();
        for &p in presets {
            while !busy && !m.takes_effects() {
                m.skip(64);
            }
            m.midi(&[0xC0, p]);
            m.skip(ms(100));
        }
        m.skip(ms(1500));
        assert!(m.takes_effects());
        (0..300)
            .map(|i| m.board.esp.instruction(i))
            .collect::<Vec<_>>()
    };
    let (rotary, plate) = (after(false, &[56]), after(false, &[33]));
    assert!(rotary != plate, "two different effects");
    assert!(after(false, &[56, 33]) == plate);
    assert!(after(true, &[56, 33]) == rotary, "the firmware's own habit");
}

/// Every effect is taken over by the edited preset, with its last variation
/// and its own mix, and stays when something else is pressed.
#[test]
fn every_insert_effect_is_kept_by_the_preset() {
    if images().is_none() {
        return;
    }
    let check = |t: usize| -> Vec<String> {
        let mut m = booted().expect("checked above");
        let mut failures = vec![];
        for e in (0..41).skip(t).step_by(4) {
            let wanted = [
                (EFFECT, e),
                (VARIATION, VARIATIONS[e as usize]),
                (FX_MIX, 40 + e),
            ];
            for (i, v) in wanted {
                m.set(&SETTINGS[i], v, &mut |m, n| m.skip(n));
            }
            press(&mut m, 0x01);
            for (i, v) in wanted {
                let got = m.setting(&SETTINGS[i]);
                if got != v {
                    failures.push(format!(
                        "{}: {} {v}, got {got}",
                        EFFECTS[e as usize], SETTINGS[i].name
                    ));
                }
            }
        }
        failures
    };
    let failures: Vec<String> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..4).map(|t| scope.spawn(move || check(t))).collect();
        threads
            .into_iter()
            .flat_map(|t| t.join().expect("no panic in a checking thread"))
            .collect()
    });
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Presses buttons by number and checks which parameter moves, so that the
/// editor's front panel can name them.
#[test]
fn panel_buttons_do_what_their_labels_say() {
    let Some(mut fresh) = booted() else { return };
    listen(&mut fresh, ms(500));
    // Preset 1 opens with its fourth sound selected.
    let value = |m: &Machine, id| m.value(3, 0, params::all().find(|p| p.id == id).unwrap());
    for (button, id, name) in [
        (0x17, 26, "pitch modulation"),
        (0x15, 57, "wave modulation"),
        (0x11, 35, "cutoff modulation"),
        (0x1F, 16, "glide mono"),
        (0x14, 37, "filter key track"),
        (0x18, 91, "envelope mode"),
        (0x1A, 88, "envelope velocity"),
        (0x1B, 126, "LFO shape"),
        (0x13, 20, "effect bus"),
    ] {
        let mut m = fresh.clone();
        // The first press of some buttons only shows the setting.
        let moved = (0..3).any(|_| {
            press(&mut m, button);
            listen(&mut m, ms(200));
            value(&m, id) != value(&fresh, id)
        });
        assert!(moved, "{name}");
    }
    // Compare brings the saved sound back, then the edited one. The firmware
    // offers it only after a change made on the panel, not for NRPN edits.
    let mut m = fresh.clone();
    let saved = value(&m, 32);
    for position in [100, 800] {
        m.knob(22, position);
        listen(&mut m, ms(200));
    }
    let edited = value(&m, 32);
    assert_ne!(edited, saved);
    for expected in [saved, edited] {
        press(&mut m, 0x20);
        listen(&mut m, ms(500));
        assert_eq!(value(&m, 32), expected);
    }
}
