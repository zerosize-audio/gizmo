//! The wave ROM as an archive, with the zones of a real operating system.

use std::io::{Cursor, Read, Write};
use std::path::PathBuf;

use gizmo_core::{os_image, rom_set, wav, wave_rom};
use zip::write::SimpleFileOptions;

fn flash() -> Option<Box<[u8]>> {
    let private = concat!(env!("CARGO_MANIFEST_DIR"), "/../../private-os/os/fizmo.img");
    let os = std::env::var_os("SYNTH_FW_PATH").map_or(private.into(), PathBuf::from);
    let Ok(file) = std::fs::read(&os) else {
        eprintln!("skipped: no firmware at {}", os.display());
        return None;
    };
    Some(os_image::load(&file).unwrap())
}

type Files = Vec<(String, Vec<u8>)>;

fn unpack(zip: &[u8]) -> Files {
    let mut zip = zip::ZipArchive::new(Cursor::new(zip)).unwrap();
    (0..zip.len())
        .map(|i| {
            let mut file = zip.by_index(i).unwrap();
            let mut data = vec![];
            file.read_to_end(&mut data).unwrap();
            (file.name().to_owned(), data)
        })
        .collect()
}

fn pack(files: &Files) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(vec![]));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, data) in files {
        zip.start_file(name.as_str(), options).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn file<'a>(files: &'a mut Files, start: &str) -> &'a mut (String, Vec<u8>) {
    let path = format!("waves/{start}");
    files.iter_mut().find(|f| f.0.starts_with(&path)).unwrap()
}

/// Whether two stretches of ROM differ by more than `by` anywhere.
fn differ(a: &[i16], b: &[i16], by: i32) -> bool {
    a.iter()
        .zip(b)
        .any(|(a, b)| (i32::from(*a) - i32::from(*b)).abs() > by)
}

#[test]
fn an_archive_comes_back_as_the_same_rom() {
    let Some(flash) = flash() else { return };
    let built_in = wave_rom::synthesize(&flash).unwrap();
    // Any other ROM as well: here one of noise.
    let mut x = 1u32;
    let noise: Box<[i16]> = (0..built_in.len())
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 16) as i16 / 2
        })
        .collect();
    for rom in [built_in, noise] {
        let start = std::time::Instant::now();
        let zip = rom_set::export(&flash, &rom).unwrap();
        let out = start.elapsed();
        let (back, changed) = rom_set::import(&flash, &zip).unwrap();
        eprintln!(
            "{} bytes, {out:?} out, {:?} both",
            zip.len(),
            start.elapsed()
        );
        assert_eq!(changed, 0);
        assert!(back == rom);
        // Without the files that have not changed, too.
        let mut files = unpack(&zip);
        assert_eq!(files.len(), 2 + 56 + 8);
        files.retain(|f| f.0 == "wave-rom.bin");
        assert!(rom_set::import(&flash, &pack(&files)).unwrap().0 == rom);
    }
}

#[test]
fn a_changed_file_changes_its_wave_alone() {
    let Some(flash) = flash() else { return };
    let rom = wave_rom::synthesize(&flash).unwrap();
    let waves = wave_rom::directory(&flash).unwrap();
    let exported = unpack(&rom_set::export(&flash, &rom).unwrap());
    for part in 0..2 {
        // Every other wave; the drums are plain recordings.
        let edited = |n: usize| n % 2 == part && ![3, 20].contains(&n);
        let mut files = exported.clone();
        for number in (1..=58).filter(|&n| edited(n)) {
            // A change too small to hear, in the last sample.
            let wav = &mut file(&mut files, &format!("{number:02}")).1;
            let last = wav.last_chunk_mut().unwrap();
            *last = (i16::from_le_bytes(*last) + 40).to_le_bytes();
        }
        let (new, changed) = rom_set::import(&flash, &pack(&files)).unwrap();
        assert_eq!(changed, (1..=58).filter(|&n| edited(n)).count());
        for (i, zones) in waves.iter().enumerate() {
            let number = i + 1;
            let far = |z: &wave_rom::Zone, by| {
                differ(&rom[z.loop_start..z.end], &new[z.loop_start..z.end], by)
            };
            // Waves 12 and 20 have the same words.
            if !edited(if number == 20 { 12 } else { number }) {
                assert!(!zones.iter().any(|z| far(z, 0)), "wave {number}");
                continue;
            }
            assert!(zones.iter().any(|z| far(z, 0)), "wave {number}");
            // The zone the file was made from stays as it was, but for rounding.
            assert!(!zones.iter().all(|z| far(z, 48)), "wave {number}");
            // The others are made anew at their old level.
            let power = |r: &[i16], z: &wave_rom::Zone| {
                let words = r[z.loop_start..z.end].iter();
                words.map(|&w| f64::from(w).powi(2)).sum::<f64>()
            };
            // Those of the voice differ in more than their length.
            let most = if number == 21 { 3.0 } else { 1.5 };
            for z in zones {
                let db = 10.0 * (power(&new, z) / power(&rom, z)).log10();
                assert!(db.abs() < most, "wave {number} key {}: {db} dB", z.top_key);
            }
        }
    }
}

#[test]
fn waves_and_drums_can_be_replaced() {
    let Some(flash) = flash() else { return };
    let rom = wave_rom::synthesize(&flash).unwrap();
    let waves = wave_rom::directory(&flash).unwrap();
    let mut files = unpack(&rom_set::export(&flash, &rom).unwrap());
    // One cycle of a sine, at full scale and so twice as loud as the ROM can be.
    let sine: Vec<i16> = (0u16..2048)
        .map(|i| ((f32::from(i) * std::f32::consts::TAU / 2048.0).sin() * 32_767.0) as i16)
        .collect();
    file(&mut files, "13_").1 = wav::write(&sine, 48_000);
    // A short drum, under another name.
    let drum = file(&mut files, "03-2");
    *drum = (
        "Folder/03-2 click.WAV".into(),
        wav::write(&[8_000; 100], 44_100),
    );
    files.push(("__MACOSX/waves/._01_SAWTOOTH.wav".into(), vec![0; 10]));
    let (new, changed) = rom_set::import(&flash, &pack(&files)).unwrap();
    assert_eq!(changed, 2);
    for z in &waves[12] {
        let cycle = z.frame().unwrap() / 2;
        let peak = new[z.loop_start..z.end]
            .iter()
            .map(|w| w.unsigned_abs())
            .max();
        let level = f64::from(peak.unwrap());
        assert!(level > 5_000.0);
        for (i, &w) in new[z.loop_start..z.end].iter().enumerate() {
            let want = (i as f64 * std::f64::consts::TAU / cycle as f64).sin() * level;
            assert!(
                (f64::from(w) - want).abs() < level / 20.0,
                "{i}: {w} {want}"
            );
        }
    }
    let z = &waves[2][1];
    assert!(new[z.start..z.start + 100].iter().all(|&w| w == 16_000));
    assert!(new[z.start + 100..z.end].iter().all(|&w| w == 0));
}

#[test]
fn unusable_archives_say_what_is_wrong() {
    let Some(flash) = flash() else { return };
    let rom = wave_rom::synthesize(&flash).unwrap();
    let good: Files = vec![(
        "wave-rom.bin".into(),
        rom.iter().flat_map(|w| w.to_be_bytes()).collect(),
    )];
    let fails = |extra: &[(&str, Vec<u8>)]| {
        let mut files = good.clone();
        files.extend(extra.iter().map(|(n, d)| ((*n).to_owned(), d.clone())));
        rom_set::import(&flash, &pack(&files)).unwrap_err()
    };
    let wav = || wav::write(&[1; 2048], 44_100);
    assert!(fails(&[("59.wav", wav())]).contains("59.wav"));
    assert!(fails(&[("saw.wav", wav())]).contains("saw.wav"));
    assert!(fails(&[("03_drum.wav", wav())]).contains("03-8"));
    assert!(fails(&[("01.wav", vec![0; 99])]).contains("not a WAV"));
    let twice = fails(&[("12 a.wav", wav()), ("20 b.wav", wav())]);
    assert!(twice.contains("same wave"));
    assert!(rom_set::import(&flash, b"junk").is_err());
    let none = pack(&vec![("01.wav".into(), wav())]);
    assert!(
        rom_set::import(&flash, &none)
            .unwrap_err()
            .contains("wave-rom.bin")
    );
    let short = pack(&vec![("wave-rom.bin".into(), vec![0; 4])]);
    assert!(rom_set::import(&flash, &short).is_err());
    assert!(rom_set::export(&[], &rom).is_err());
}
