//! Prints the parameter tables of `docs/SYSEX_MAP.md`.

use gizmo_core::params::{
    ENVELOPES, FILTER_1, FILTER_2, KEYS, LEVEL, LFO, Labels, NOISE, PITCH, Param, WAVE, WAVES,
};
use gizmo_core::settings::{EFFECTS, PRESET_SETTINGS, SETTINGS, VARIATIONS};

fn section(title: &str, params: &[Param]) {
    println!("\n### {title}\n\n| No. | Name | Min | Max | Values |\n|---:|---|---:|---:|---|");
    for p in params {
        let values = match p.labels {
            Labels::Number => String::new(),
            Labels::Names(n) => n.join(", "),
        };
        println!(
            "| {} | {} | {} | {} | {values} |",
            p.id, p.name, p.min, p.max
        );
    }
}

fn main() {
    println!("## Oscillator parameters");
    for (title, params) in [
        ("Level and output", LEVEL),
        ("Keys and velocity", KEYS),
        ("Pitch", PITCH),
        ("Wave position", WAVE),
        ("Filter 1", FILTER_1),
        ("Filter 2", FILTER_2),
        ("Envelope 1", ENVELOPES[0]),
        ("Envelope 2", ENVELOPES[1]),
        ("Envelope 3", ENVELOPES[2]),
        ("LFO", LFO),
        ("Noise", NOISE),
    ] {
        section(title, params);
    }
    for (title, settings) in [
        ("Preset settings on the panel", &SETTINGS[..PRESET_SETTINGS]),
        ("MIDI Edit menu", &SETTINGS[PRESET_SETTINGS..]),
    ] {
        println!("\n## {title}\n\n| Name | Min | Max | Values |\n|---|---:|---:|---|");
        for s in settings {
            let values = if s.name == "Insert Effect" {
                "see below".into()
            } else {
                s.labels.join(", ")
            };
            println!("| {} | {} | {} | {values} |", s.name, s.min, s.max);
        }
    }
    println!("\n## Insert effects\n\n| No. | Name | Highest variation |\n|---:|---|---:|");
    for (i, (name, top)) in EFFECTS.iter().zip(VARIATIONS).enumerate() {
        println!("| {i} | {name} | {top} |");
    }
    println!("\n## Waves\n\n| No. | Name |\n|---:|---|");
    for (i, name) in WAVES.iter().enumerate() {
        println!("| {} | {name} |", i + 1);
    }
}
