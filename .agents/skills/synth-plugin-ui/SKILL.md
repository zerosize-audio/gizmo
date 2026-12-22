---
name: synth-plugin-ui
description: >-
  Phases 5-6 of the Synth Emulator Software Factory. Use to build the nih-plug
  VST3/CLAP plugin on zerosize-ui (https://github.com/zerosize-audio/ui) with
  BYO OS/ROM onboarding, zerosize_ui::entry typed value entry + Alt-click reset,
  mandatory HOME/ANALYZER/SETUP pages, and 100% synth-specific editing pages (+ optional ROM Builder).
---

# Plugin Shell & `zerosize-ui` Skill (Phases 5–6)

Read:
- [`factory/phases/05_plugin_shell_mandatory.md`](../../../factory/phases/05_plugin_shell_mandatory.md)
- [`factory/phases/06_synth_specific_ui.md`](../../../factory/phases/06_synth_specific_ui.md)
- [`factory/specs/UI_DESIGN_SYSTEM.md`](../../../factory/specs/UI_DESIGN_SYSTEM.md)
- [`factory/specs/VALUE_ENTRY_SPEC.md`](../../../factory/specs/VALUE_ENTRY_SPEC.md)
- [`factory/specs/ANALYZER_TAB_SPEC.md`](../../../factory/specs/ANALYZER_TAB_SPEC.md)
- [`factory/specs/BYO_ROM_POLICY.md`](../../../factory/specs/BYO_ROM_POLICY.md)

Depend on **`zerosize-ui`** (`git = "https://github.com/zerosize-audio/ui.git", branch = "main"`) and reuse working templates in `factory/templates/{scale.rs,value_entry.rs,analyzer.rs,screenshots.rs}`.

## Checklist
1. Implement lock-free audio worker + `AnalyzerRing`, DAW `#[persist]` patch state, macOS-safe `rfd` dialogs, and BYO OS/ROM onboarding + `.zip` auto-extraction.
2. Call `zerosize_ui::install(ctx, skin)` once on editor open; use `zerosize_ui` (`faceplate_with`/`chrome_with` + `Backdrop`, `window::{apply_zoom, resize_grip}`, `metrics::{header_rect, plate_rect, tabbar_rect, content_rect}`, `Header`, `Readout`, `TabBar`, `Knob`, `Button`, `Icon`, `Capsule`, `Segment`, `Switch`, `NumberField`, `AmountSlider`, `patch_stepper`, `Node`, `signal_chain`, `DotGraph`, `Envelope`, `Pad`, `Waveform`, `SliceRow`, `table_header`/`TableRow`, `Field`, `Label`, `body`, `rule`, `entry`) everywhere.
3. Build custom controls (steppers, sliders, GEQ/step bars) on `zerosize_ui::entry` + `value_entry::{before_press,read_with_units,parse_midi_note_range}` with `Alt-click` reset to loaded program (`.stored(...)`).
4. Build mandatory **`HOME`**, **`ANALYZER`**, and **`SETUP`** pages plus all synth-specific pages covering 100% of `docs/SYSEX_MAP.md` (+ `ROM` Builder if PCM-based).
5. Pass `Skin::contrast`, value-entry, analyzer, and plugin engine unit/integration tests and update `.synth-factory/state.json`.
