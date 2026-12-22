# Phase 5: Plugin Shell, `zerosize-ui`, BYO OS/ROM & Mandatory Pages (`HOME`, `ANALYZER`, `SETUP`)

> Read [`factory/specs/UI_DESIGN_SYSTEM.md`](../specs/UI_DESIGN_SYSTEM.md), [`factory/specs/VALUE_ENTRY_SPEC.md`](../specs/VALUE_ENTRY_SPEC.md), [`factory/specs/ANALYZER_TAB_SPEC.md`](../specs/ANALYZER_TAB_SPEC.md), and [`factory/specs/BYO_ROM_POLICY.md`](../specs/BYO_ROM_POLICY.md) before implementing.

## Goal
Build the `nih-plug` VST3 + CLAP plugin shell on top of **`zerosize-ui`** (`https://github.com/zerosize-audio/ui`) with dedicated worker-thread silicon execution, lock-free stereo audio & analyzer taps, Bring-Your-Own OS/ROM onboarding & persistence, `zerosize_ui::Backdrop` 3D background integration, `zerosize_ui::window` scaling, universal typed value entry via `zerosize_ui::entry`, and the **3 mandatory pages**: `HOME`, `ANALYZER`, and `SETUP`.

## Steps
1. **Dependencies (`crates/<slug>-plugin/Cargo.toml`):**
   - Depend on `zerosize-ui = { workspace = true }` (`git = "https://github.com/zerosize-audio/ui.git", branch = "main"`).
   - **Never** embed or duplicate Geist font files manually (`zerosize_ui::install(ctx, skin)` embeds and installs Geist + Geist Mono with `OFL.txt` automatically).
   - **Never** hand-roll duplicate `Knob`, `Button`, `Capsule`, `Segment`, `Switch`, `NumberField`, `AmountSlider`, `Header`, `Readout`, `TabBar`, `Node`, `signal_chain`, `DotGraph`, `Envelope`, `Waveform`, `Field`, `Label`, `window` zoom/resize grip, or `entry` widgets.
2. **Audio Engine & Threading (`engine.rs`, `resampler.rs`, `lib.rs`, `params.rs`):**
   - Dedicated background emulation thread driving the Phase 2–3 pure-silicon core, feeding a lock-free stereo audio ring buffer (`rtrb`) to `process()` with cubic Hermite host-rate resampling and accurate PDC latency reporting (`set_latency_samples`).
   - Sample-accurate MIDI forwarding (`NoteOn`, `NoteOff`, `CC`, `PitchBend`, `ProgramChange`, `ChannelPressure`) with zero heap allocations in `process()`.
   - Lock-free 16,384-frame `AnalyzerRing` tapped directly from `process()` output (`factory/templates/analyzer.rs`).
   - DAW state persistence (`#[persist = "..."]`): save active bank/program index AND full current edited patch bytes so DAW project save/reload preserves every knob edit and random roll!
   - Non-blocking file dialogs (`rfd`): on macOS, always dispatch `AsyncFileDialog` eagerly via `dispatch2::DispatchQueue::main().exec_async(...)` so `baseview`'s `RefCell` never re-enters on `resignKeyWindow`!
3. **Bring-Your-Own OS / ROM Management (`os_files.rs`):**
   - Persist user settings in `~/Library/Application Support/<slug>/settings.json` (macOS) / XDG config (Linux) / `%APPDATA%` (Windows).
   - Auto-extract `.zip` OS updates when selected in the file picker; validate checksums/sizes/headers with clear error messages.
   - If OS is missing on launch, display a clean `zerosize-ui` onboarding screen (`Label::title`, `body`, `Field`, `Button::strong(true)`, `note`) explaining BYO OS/ROM, with buttons to choose the OS file/zip or open `SETUP` (and `ROM` builder if applicable).
4. **Editor Chrome, Window Scaling & `zerosize-ui` Wiring (`editor/mod.rs`, `scale.rs`):**
   - Call `zerosize_ui::install(ctx, skin)` once inside `create_egui_editor`'s build closure (`Skin::SILVER`, `Skin::STUDIO`, `Skin::BLUEPRINT`, or validated `Skin::from_hex(...)`).
   - Use `zerosize_ui::window::{apply_zoom, resize_grip, scaled_size}` via the thin `factory/templates/scale.rs` `EguiState` adapter (default `800 × 600` = `0.625×`, aspect-locked bottom-right resize grip, double-click grip resets scale, save `grip.settled` as default scale).
   - Each frame:
     1. `scale::apply_zoom(ctx, &editor_state);`
     2. `let plate = zerosize_ui::faceplate_with(ui, page_idx, &mut [&mut self.bg3d]);` (or `chrome_with` with `Chrome::Rules` + optional `&mut self.scanlines`).
     3. Draw `Header::new(BRAND).status(&status_line).show(ui, readouts, tools)` in `metrics::header_rect(screen)` with `Readout`s (`PROG`, `VOICES`), debounced (500 ms) `× RT` status, `Button::new("INIT")`, `Capsule::new(&mut audition, "AUDITION")`, `Capsule::new(&mut fx, "FX RACK")`, `Button::new("PANIC")`.
     4. Draw active page content inside `metrics::content_rect(screen)`.
     5. Draw `TabBar::new(&mut page, &TABS).spread(Spread::Cells)` (or `Spread::Edges` for compact tab counts) in `metrics::tabbar_rect(screen)` (`HOME`, synth-specific tabs, `ANALYZER`, `SETUP`).
     6. Draw `scale::grip(ui, &editor_state)` (delegating to `zerosize_ui::window::resize_grip`).
   - Typed value entry & Alt-click reset:
     - `zerosize_ui::Knob` and `NumberField` already handle drag ↕, Shift fine, wheel ±1, Alt-click reset to `.default()` / `.stored()`, and double-click `zerosize_ui::entry`!
     - Use `factory/templates/value_entry.rs` (`before_press`, `read_with_units`, `parse_midi_note_range`) on top of `zerosize_ui::entry` for custom steppers, sliders (`AMOUNT` `%`), MIDI note dials, and GEQ/step bars.
5. **Mandatory Page 1 — `HOME`:**
   - Follow the reference `HOME` composition from `zerosize-ui/examples/snapshot.rs`:
     - Bank caption (`Label::caption`) + `patch_stepper(ui, number, 110.0)`
     - Patch title (`Label::title`), category/modified sub-line (`Label::sub`)
     - Scoped Randomizer: `AmountSlider::new(&mut amount)` (aligned at `BUTTON_H`, with double-click `%` entry + `before_press` + Alt-click reset), `Button::new("RANDOM").strong(true).icon(Icon::Dice)`, `Button::new("UNDO")`, `Segment::new(&mut scope, &SCOPES).caption("SCOPE")`
     - Interactive signal-flow blocks (`Node` + `signal_chain` — clicking any block navigates straight to its editing tab; clicking `OUT` jumps to `ANALYZER`)
     - `zerosize_ui::rule` divider
     - 8 large Master Performance Encoders (`Knob::new(...).size(KnobSize::Large).slot("E1".."E8").stored(...)`) wired bidirectionally to both silicon SysEx/CC AND DAW `IntParam` automation!
6. **Mandatory Page 2 — `ANALYZER`:**
   - Adapt `factory/templates/analyzer.rs` (built directly on `zerosize_ui::{Skin, Segment, Button, Capsule, Label, Readout, Type, metrics, paint_tracked, rule}` with `skin.well()` sunken plot wells and `RADIUS_LG` container radii):
     - `1/3-OCT` (31 ISO bands) & `FFT` (4096-pt Hann, 220 log points, ±1/7-oct averaging, +3 dB/oct tilt, 7-tap smooth, `-84..-6 dB`, rise 65% / fall 18%, peak-hold `-0.35 dB/frame`).
     - `IN` (`L+R` / `L` / `R`), live `SR` `Readout`, `RESET PEAKS` `Button`, `LIVE`/`HOLD` `Capsule`.
     - Dominant frequency dashed marker + `skin.accent` label (`40 Hz .. 12 kHz`).
     - L/R RMS & peak-dot level meters (exponent `1.6` scale, `-60..0 dB`, `skin.accent` peak dot above `-6 dB`).
     - Triggered oscilloscope (`640` samples, 24-tap LP trigger finder with `RISE`/`FALL` `Segment`, 9-tap trace smooth, auto-scale floor `0.25` / 3% decay, `skin.accent` trigger dot).
     - Stereo correlation bar + `L`, `R`, `CORR` footer readouts; 60 fps live repaint while visible and not frozen.
7. **Mandatory Page 3 — `SETUP`:**
   - Built with `Label::title`, `Label::section`, `body`, `Field` (path display), `Button`, `Capsule`, `Switch`, `Segment`, `NumberField`, `note`, and `rule`:
     - BYO OS/firmware status, file path `Field`, `CHOOSE OS / .ZIP` `Button::strong(true)`, `RELOAD` button, optional external ROM/EPROM picker.
     - Engine telemetry (`Readout`s for CPU status, active voices, `× RT`, audio underruns, MIDI/SysEx RX/TX counters).
     - Display controls: 3D CAD background `Switch`/`Capsule`, UI zoom `Switch`/`Segment` (`60%`, `75%`, `100%`, `125%`).
     - Patch SysEx `.syx` Import / Export `Button`s & data folder reveal button.

## Exit Gate
- Plugin compiles with `zerosize-ui` as VST3 + CLAP with zero warnings (and passes `Skin::contrast` check for any custom skin).
- Headless unit tests pass for:
  - `value_entry` (`zerosize_ui::entry::read`, `read_with_units`, `parse_midi_note_range`, clamping, ambiguity, bad-text red stay-open, Escape & click-away cancel, Alt-click reset to `stored`).
  - `analyzer` (4096-pt FFT 1 kHz sine peak accuracy, RMS dB, stereo correlation `+1.0` / `-1.0`).
  - `engine` (BYO OS boot, audio output, SysEx edit, DAW state restore).
- `.synth-factory/state.json` updated with `phases.5.status = "done"`.
