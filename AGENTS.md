# Synth Emulator Software Factory — Engineering Constitution

These non-negotiable rules govern every agent (Claude Code, Antigravity, and all subagents) operating inside a Synth Factory workspace.

## 1. Iron Rule: Pure Silicon Emulation (Zero Modeled Substitution)
- **NEVER substitute hardware audio ASICs, DSPs, or firmware behavior with modeled, approximated, or behavioral DSP.**
- The unmodified manufacturer firmware MUST execute on the emulated CPU, write real hardware MMIO registers, and drive the emulated sound silicon (e.g., FM/PCM/additive/DSP ASICs + DAC path).
- If a sound chip feature is undocumented, disassemble the firmware's driver routines and deduce exact register semantics, bit widths, clocks, and memory layouts. Do not bypass the firmware or synthesize audio from patch structs directly.
- Every patch parameter edit from the UI MUST travel through the hardware's real communication path (MIDI SysEx / CC / panel scan / shared RAM protocol) so the running OS firmware itself updates the sound silicon.

## 2. Bring-Your-Own OS / ROM Legal Cleanliness
- **ZERO copyrighted firmware, OS binaries, mask ROMs, EPROM dumps, factory SysEx banks, or vendor PDFs may EVER be committed to git or bundled into release plugin binaries.**
- Incoming user firmware lives strictly in `private-os/` (listed in `.gitignore`) or an explicit env var (`SYNTH_FW_PATH` / `SYNTH_ROM_PATH`) for local testing.
- The plugin MUST compile and launch cleanly without any OS/ROM present, showing an onboarding prompt on first run and loading user-supplied files (including automatic `.zip` extraction) into the OS application support directory at runtime.
- For sample/PCM-based synths where a mask ROM is hard to source, provide an open-license (CC0 1.0) default PCM ROM synthesizer + optional ROM Builder tab so the synth plays immediately once the user supplies their OS, while still allowing users to load their original hardware ROM.

## 3. Performance Bar: ≥ 10× Realtime
- Headless audio rendering of polyphonic firmware + silicon execution MUST reach **≥ 10× realtime** in `--release` before entering the plugin UI phase.
- Optimize the emulator without sacrificing silicon fidelity: hot/cold MMIO path splitting, safe cycle batching, static LUTs, exact fast IFFT/FFT/DSP math, and zero heap allocations in inner loops.

## 4. 3D Hardware Background (Sculta CAD + `zerosize_ui::Backdrop`)
- Build a watertight parametric 3D CAD model (`WT=ok NM=0 B=0`) of the target synthesizer in **Sculta** from real device photos (front, rear, top/side) and official millimeter dimensions.
- Plug the OpenGL 3.2 Core renderer (`bg3d.rs`) directly into **`zerosize_ui::Backdrop`** (`prepare`, `step`, `set_page`, `set_pointer`, `repaint_after`, `shape(rect, skin)`) and paint it via `zerosize_ui::faceplate_with(ui, page, &mut [&mut self.bg3d])` (or `chrome_with`), taking shader-ready line and ground/fog colours from `Skin::linear(...)` so the 3D machine automatically follows any `zerosize_ui::Skin`.

## 5. UI Kit (`zerosize-ui`) & Mandatory Pages
- **Mandatory UI Library:** Build the entire plugin editor on **`zerosize-ui`** (`https://github.com/zerosize-audio/ui`, Rust crate `zerosize-ui`, `egui 0.31` compatible with `nih_plug_egui`).
  - Call `zerosize_ui::install(ctx, skin)` once on editor open (embeds Geist + Geist Mono fonts and installs the `Skin`).
  - Pick a `zerosize_ui::Skin` preset (`Skin::STUDIO`, `Skin::BLUEPRINT`, `Skin::SILVER`) or a custom 3-colour `Skin::from_hex(ground, ink, accent)` vetted with `Skin::contrast` (`ground↔ink ≥ 7:1`, `ground↔accent ≥ 3:1`).
  - Use `zerosize_ui` widgets, layout rects, backdrop slot, and window scaler directly: `faceplate_with` / `chrome_with` (`Chrome::{Frame, Rules}`, `Scanlines`), `window::{apply_zoom, resize_grip, scaled_size}`, `metrics::{header_rect, plate_rect, tabbar_rect, content_rect}`, `Header`, `Readout`, `TabBar` (`Spread::{Cells, Edges}`), `Knob` (`KnobStyle::{Arc, Dot}`), `Button`, `Icon`, `Capsule`, `Segment` (`Mark::{Underline, Accent}`), `AmountSlider`, `patch_stepper`, `Node`, `signal_chain`, `DotGraph`, `Envelope`, `Field`, `Label`, `body`, `rule`, `Switch`, `NumberField`, `Pad`, `led`/`led_rgb`, `LevelMeter`, `Waveform`/`Peaks`, `SliceRow`, `table_header`/`TableRow`, `nav_switch`, `Bar`, `spinner`, `Link`, `note` — **never hand-roll duplicate controls, window scalers, or font loaders.**
  - Build custom synth visualizations (harmonic drawpads, GEQ bars, live FFT/scope plots) using `zerosize_ui::{Skin, Type, metrics, text::row_baseline, paint_tracked, tracked_width, entry}` so they match the family seamlessly.
- Fixed `1280 × 960` logical canvas (`zerosize_ui::metrics::{CANVAS_W, CANVAS_H}`), scaled as a whole via `zerosize_ui::window::{apply_zoom, resize_grip}` (default `800 × 600` window) — never reflow.
- **Mandatory pages (always present):**
  1. **`HOME`** — Patch hero (`patch_stepper`, `Label::title`), interactive `Node` / `signal_chain` flow, scoped randomizer (`AmountSlider`, `Button::icon(Icon::Dice)`, `Segment`) + undo, 8 master performance `Knob` encoders (`E1–E8`).
  2. **`ANALYZER`** — Lock-free stereo audio ring, 4096-pt Hann `FFT` + 31-band `1/3-OCT`, dominant frequency marker, L/R RMS & peak meters (exponent `1.6`), 24-tap LP triggered oscilloscope (`RISE`/`FALL`, `L+R`/`L`/`R`), stereo correlation bar, `LIVE`/`HOLD` freeze, `RESET PEAKS`.
  3. **`SETUP`** — BYO OS/ROM `Field` + file pickers (with `.zip` extraction), engine telemetry (CPU status, active voices, realtime speed `× RT`, underruns), 3D background toggle, UI scale `Switch`/`Segment`, SysEx import/export.
- **Synth-specific pages:** Derived from `docs/SYSEX_MAP.md` so 100% of hardware parameters are editable, persisted in DAW project state, and synced with host automation.
- **Universal Typed Value Entry & Reset:** Every `zerosize_ui::Knob` and `NumberField` includes drag ↕ (Shift fine), wheel ±1, `Alt/Option-click` reset to `default` (else `stored`), and double-click typed value entry via `zerosize_ui::entry`. Custom continuous/list controls MUST reuse `zerosize_ui::entry::{is_open, open, show, read}` (plus `before_press` on press-to-set sliders/bars) so gestures are 100% uniform everywhere.

## 6. Verification & Clean Delivery
- Track progress in `.synth-factory/state.json`. Never mark a phase complete until its exit gate passes.
- Always run `factory/scripts/audit_clean_repo.sh`, `cargo test --workspace --release`, and capture Retina OpenGL screenshots of every page before shipping.
- Commit cleanly under the user's git identity without AI attribution trailers.
