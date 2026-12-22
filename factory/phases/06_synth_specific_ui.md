# Phase 6: Synth-Specific Editing Pages (+ Optional ROM Builder)

## Goal
Build every synth-specific UI page defined in `docs/SYSEX_MAP.md` using **`zerosize-ui`** widgets so **100% of hardware parameters** are cleanly editable in the same line-art family style, wired through the real OS/silicon protocol, persisted in DAW project state, and covered by `zerosize_ui::entry` typed value entry + Alt-click reset.

## Steps
1. **Tab Architecture Derived from `docs/SYSEX_MAP.md`:**
   Design a crisp, logical tab progression between `HOME` and `ANALYZER`/`SETUP` tailored to the target hardware architecture. Examples:
   - **Additive + PCM workstation (e.g. Kawai K5000W):** `PROGRAMS`, `SOURCE`, `HARMONICS`, `FORMANT`, `FILTER`, `AMP`, `MOD`, `FX`, `ROM`
   - **Hybrid Analog/Digital monosynth (e.g. Sequential Evolver):** `PROGRAMS`, `OSC`, `FILTER`, `AMP`, `MOD`, `SEQ`, `FX`
   - **VA / VariPhrase / Multi-card synth (e.g. Roland V-Synth XT):** `PROGRAMS`, `OSC`, `COSM`, `AMP`, `MOD`, `FX`, `CARD`
   - **FM / Vector / Wavetable synth:** `PROGRAMS`, `ALGO/OPS`, `ENV`, `LFO/MOD`, `FX`
   - **Sampler / Groovebox:** `PROGRAMS`, `PLAY`, `SLICE`, `BANK`, `FX`
2. **100% Parameter Coverage Using `zerosize-ui` & Real-Silicon Wiring:**
   - Every parameter in `docs/SYSEX_MAP.md` MUST have a visible, responsive control built from `zerosize-ui`:
     - Continuous & formatted values: `Knob::new(&mut v, lo..=hi).size(KnobSize::Medium | Small | Mini).style(plugin_knob_style).label(...).stored(ref_v).signed(...).format(...)` (gives drag ↕, Shift fine, wheel ±1, Alt-click reset to `stored`, double-click `zerosize_ui::entry`, and accent modified-arc automatically!).
     - 2–7 mutually exclusive modes: `Segment::new(&mut idx, &OPTS).caption(...)` (with `Mark::Underline` or compact `Mark::Accent`), or boxed `Switch` in settings/configuration rows (`ROW_H = 30`).
     - Boxed integers / MIDI note / CC fields: `NumberField` (built-in knob gestures + accent MIDI-learn state!).
     - Performance pads / triggers / step indicators: `Pad`, `led`, `led_rgb`, `SliceRow`.
     - Long list / discrete steppers (wave lists, EFX algorithms, mod destinations): compact custom stepper built with `Skin::current(ctx)`, `paint_tracked`, `zerosize_ui::entry` (double-click typed search/number via `value_entry::read_with_units` or `parse_midi_note_range`), and `Alt-click` reset to `reference`.
     - Text/search/rename inputs: `Field::editable(&mut buf)`.
   - Respect real hardware firmware constraints discovered in Phase 1 (e.g., valid wave ranges per patch mode, source enable bitmasks, multi-source "ALL" editing toggle, SysEx checksums, debounce/drain behavior).
   - Every edit immediately pushes the real SysEx / CC / MIDI message to the running OS firmware AND calls `persist_patch()` so DAW save/reload preserves edits.
3. **Interactive Domain Visualizations (`zerosize_ui::{DotGraph, Envelope, Waveform, SliceRow, TableRow, Node, signal_chain}`):**
   - `FILTER`: `DotGraph::new(&points).marker(cutoff_x).axis(&[(0.0, "20 HZ"), (0.5, "1K"), (1.0, "20K")])` for live filter magnitude curve + `Envelope` for filter envelope.
   - `AMP`: `Envelope::new(a, d, s, r)` paired with `KnobSize::Small` knobs in a 2×2 or 4-across grid.
   - `PROGRAMS`: searchable bank browser using `Field::editable`, `table_header` + `TableRow` (with selection & active mark), `Button`s, `patch_stepper`, inline patch rename, `REVERT TO SAVED`, `.syx` import/export.
   - `SEQ` / `SLICE`: `SliceRow` for step/slice nodes on a hairline, `Pad` for live triggers.
   - `HARMONICS` / `FORMANT` / `WAVETABLE` / `GEQ`: direct click-drag drawpads/bars drawn inside `skin.well()` containers (`RADIUS_LG`) using `Skin::current(ctx)` (`skin.grid()`, `skin.line_hi()`, `skin.ink`, `skin.accent`) with `value_entry::before_press` + `zerosize_ui::entry` where numeric editing applies.
4. **Optional `ROM` Builder Tab (For Sample/PCM-Based Synths):**
   - If the hardware uses a PCM/Wave ROM, add a `ROM` tab using `zerosize_ui` widgets (`Segment`/`Switch`, `Field`, `Button`, `table_header`/`TableRow`, `Bar` capacity meter, and **`Waveform` + `Peaks`** for real sample/loop preview!) allowing users to:
     - Use the built-in open **CC0 1.0 Default ROM** out of the box, OR
     - Load their own original hardware PCM ROM dump, OR
     - Build a custom ROM from user `.wav` files (decoding 8/16/24/32-bit PCM & 32/64-bit float + `WAVE_FORMAT_EXTENSIBLE`, RIFF `smpl` loop points, anti-aliased resampling, per-slot `LOOPED`/`ONE-SHOT`, real `Waveform`/`Peaks` preview, hot-rebuild & export!).
5. **Cross-Check Every Parameter:**
   - Audit `docs/SYSEX_MAP.md` line-by-line against `editor/pages_*.rs` — confirm zero unmapped or dead controls (no knob that changes UI state without affecting silicon audio!).

## Exit Gate
- 100% of parameters in `docs/SYSEX_MAP.md` are wired with `zerosize-ui` controls and verified against silicon.
- Every tab has a dedicated `BgView` camera angle in `bg3d.rs` (`Backdrop::set_page`).
- Full `cargo test --workspace --release` passes with zero warnings.
- `.synth-factory/state.json` updated with `phases.6.status = "done"`.
