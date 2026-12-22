//! Domain extensions on top of `zerosize_ui::entry` (from `https://github.com/zerosize-audio/ui`).
//!
//! - `zerosize_ui::Knob` already includes typed value entry and `Alt-click` reset out of the box.
//! - Custom controls (steppers, `AmountSlider` `%`, GEQ bars, MIDI note controls) MUST call
//!   `zerosize_ui::entry::{is_open, open, show, read}` directly so strictly one foreground entry
//!   field exists per `egui::Context`.
//! - This module adds:
//!   1. `before_press()` for press-to-set controls (sliders, EQ/step bars) so double-click
//!      restores the pre-press value before opening `zerosize_ui::entry::open`.
//!   2. `read_with_units()` extending `zerosize_ui::entry::read` for `dB` suffixes and indexed
//!      enum labels like `"10 REVERSE"` (matches `"10"`, `"reverse"`, `"rev"`, `"10 reverse"`).
//!   3. `parse_midi_note_range()` for MIDI note names (`C4`, `F#3`, `Bb2`, `C-1`, `TRACK`/`OFF`).

use nih_plug_egui::egui;

fn norm_label(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_uppercase()
}

fn strip_unit(s: &str) -> &str {
    let t = s.trim();
    if let Some(x) = t.strip_suffix('%') {
        x.trim()
    } else if t.len() >= 2 && t[t.len() - 2..].eq_ignore_ascii_case("DB") {
        t[..t.len() - 2].trim()
    } else {
        t
    }
}

fn name_part(l: &str) -> &str {
    let end = l.find(|c: char| !c.is_ascii_digit()).unwrap_or(0);
    if end > 0 && end < l.len() && l.as_bytes()[end] == b' ' {
        l[end..].trim_start()
    } else {
        l
    }
}

/// General label-inverting parser extending `zerosize_ui::entry::read`:
/// strips `%` and `dB`, matches full labels or the name after a leading numeric index
/// (e.g. `"10 REVERSE"`), matches nearest number (`whole`, `tail`, or `lead` → auto-clamp),
/// and matches unique prefixes (ambiguous prefixes return `None`).
#[must_use]
pub fn read_with_units(
    text: &str,
    lo: i32,
    hi: i32,
    format: &dyn Fn(i32) -> String,
) -> Option<i32> {
    let typed = norm_label(strip_unit(text));
    if typed.is_empty() {
        return None;
    }
    let labels: Vec<(i32, String)> = (lo..=hi)
        .map(|v| (v, norm_label(strip_unit(&format(v)))))
        .collect();
    if let Some((v, _)) = labels
        .iter()
        .find(|(_, l)| *l == typed || name_part(l) == typed)
    {
        return Some(*v);
    }
    if let Ok(x) = typed.replace([' ', '+'], "").parse::<f64>() {
        if x.is_finite() {
            let n = x.round();
            let whole = |l: &str| l.trim_start_matches('+').parse::<i32>().ok();
            let tail = |l: &str| {
                let start = l
                    .rfind(|c: char| !c.is_ascii_digit() && c != '-')
                    .map_or(0, |i| i + 1);
                if start < l.len() {
                    l[start..].parse::<i32>().ok()
                } else {
                    None
                }
            };
            let lead = |l: &str| {
                let end = l.find(|c: char| !c.is_ascii_digit()).unwrap_or(l.len());
                if end > 0 && end < l.len() && l.as_bytes()[end] == b' ' {
                    l[..end].parse::<i32>().ok()
                } else {
                    None
                }
            };
            for read in [whole, lead, tail] {
                let nearest = labels
                    .iter()
                    .filter_map(|(v, l)| read(l).map(|k| (*v, f64::from(k))))
                    .min_by(|a, b| (a.1 - n).abs().total_cmp(&(b.1 - n).abs()));
                if let Some((v, _)) = nearest {
                    return Some(v);
                }
            }
            return None;
        }
    }
    let mut starts = labels
        .iter()
        .filter(|(_, l)| l.starts_with(&typed) || name_part(l).starts_with(&typed));
    match (starts.next(), starts.next()) {
        (Some((v, _)), None) => Some(*v),
        _ => None,
    }
}

/// Standard MIDI note formatter (`60` -> `"C4"`, `0` -> `"C-1"` or `"TRACK"` when `zero_is_track`).
#[must_use]
pub fn format_midi_note(note: i32, zero_is_track: bool) -> String {
    if zero_is_track && note == 0 {
        return "TRACK".to_owned();
    }
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    let n = note.clamp(0, 127);
    let oct = (n / 12) - 1;
    format!("{}{}", NAMES[(n % 12) as usize], oct)
}

/// Parses MIDI note names (`C4`, `F#3`, `Bb2`, `C-1`), `TRACK`/`OFF` (when `zero_is_track`),
/// raw MIDI integers (`0..=127`, clamped), or unique label prefixes.
#[must_use]
pub fn parse_midi_note_range(lo: i32, hi: i32, zero_is_track: bool, text: &str) -> Option<i32> {
    let typed = norm_label(text);
    if typed.is_empty() {
        return None;
    }
    if zero_is_track && (typed == "TRACK" || typed == "OFF") {
        return Some(0.clamp(lo, hi));
    }
    // Parse sharp/flat note name (e.g. C4, F#3, Bb2, C-1)
    let bytes = typed.as_bytes();
    let base: Option<i32> = match bytes[0] {
        b'C' => Some(0),
        b'D' => Some(2),
        b'E' => Some(4),
        b'F' => Some(5),
        b'G' => Some(7),
        b'A' => Some(9),
        b'B' => Some(11),
        _ => None,
    };
    if let Some(mut semi) = base {
        let mut idx = 1usize;
        if idx < bytes.len() && bytes[idx] == b'#' {
            semi += 1;
            idx += 1;
        } else if idx < bytes.len() && bytes[idx] == b'B' {
            semi -= 1;
            idx += 1;
        }
        if idx < bytes.len() {
            if let Ok(oct) = typed[idx..].trim().parse::<i32>() {
                let midi = (oct + 1) * 12 + semi;
                return Some(midi.clamp(lo, hi));
            }
        }
    }
    if let Ok(x) = typed.replace(' ', "").parse::<f64>() {
        if x.is_finite() {
            return Some((x.round() as i32).clamp(lo, hi));
        }
    }
    zerosize_ui::entry::read(text, lo, hi, &|v| format_midi_note(v, zero_is_track))
}

/// For press-to-set controls (sliders, EQ/step bars): remembers the value from before the first
/// press of a double-click (within 0.3 s) so the double-click frame can restore it before calling
/// `zerosize_ui::entry::open(...)`.
#[must_use]
pub fn before_press(ui: &egui::Ui, resp: &egui::Response, v: i32) -> Option<i32> {
    let id = resp.id.with("zs-before-press");
    let (pressed, now) = ui.input(|i| (i.pointer.primary_pressed(), i.time));
    if pressed && resp.hovered() {
        let last = ui.memory(|m| m.data.get_temp::<(i32, f64)>(id));
        if last.is_none_or(|(_, t)| now - t > 0.3) {
            ui.memory_mut(|m| m.data.insert_temp(id, (v, now)));
        }
    }
    if resp.double_clicked() {
        ui.memory(|m| m.data.get_temp::<(i32, f64)>(id))
            .map(|(v, _)| v)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_units_indexed_enums_and_midi_notes() {
        let db = |v: i32| format!("{v:+}dB");
        assert_eq!(read_with_units("-3db", -6, 6, &db), Some(-3));
        assert_eq!(read_with_units("99", -6, 6, &db), Some(6));

        let fx = |v: i32| match v {
            0 => "01 HALL 1".to_owned(),
            1 => "02 ROOM".to_owned(),
            _ => "03 REVERSE".to_owned(),
        };
        assert_eq!(read_with_units("reverse", 0, 2, &fx), Some(2));
        assert_eq!(read_with_units("rev", 0, 2, &fx), Some(2));
        assert_eq!(read_with_units("2", 0, 2, &fx), Some(1));
        assert_eq!(read_with_units("r", 0, 2, &fx), None); // ambiguous ROOM vs REVERSE

        let curve = |v: i32| format!("CURVE {}", v + 1);
        assert_eq!(read_with_units("5", 0, 11, &curve), Some(4));
        assert_eq!(read_with_units("curve 12", 0, 11, &curve), Some(11));

        assert_eq!(parse_midi_note_range(0, 127, true, "C4"), Some(60));
        assert_eq!(parse_midi_note_range(0, 127, true, "Bb2"), Some(46));
        assert_eq!(parse_midi_note_range(0, 127, true, "track"), Some(0));
        assert_eq!(parse_midi_note_range(0, 127, false, "200"), Some(127));
    }
}
