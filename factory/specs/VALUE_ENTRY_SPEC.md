# Typed Value Entry Specification (`zerosize_ui::entry`)

Built directly on **`zerosize_ui::entry`** (from `https://github.com/zerosize-audio/ui`) plus small domain helpers in [`factory/templates/value_entry.rs`](../templates/value_entry.rs).

## 1. Unified Gesture Contract
| Gesture | Effect | Applies to |
| :--- | :--- | :--- |
| Drag ↕ | Adjust (`metrics::DRAG_PX = 220` px/range; `Shift` = `metrics::DRAG_FINE_PX = 900` px/range) | `Knob`, sliders, EQ/step bars |
| Scroll wheel | `±1` step per notch (raw scroll delta; swallows smooth scroll) | `Knob`, steppers, sliders, EQ/step bars |
| Click | Control's native action (step arrow, jump slider, toggle option) | Steppers, sliders, bars, `Segment` |
| **Double-click** | **Open `zerosize_ui::entry` foreground field over the value (all text selected)** | **Every `Knob` (built-in!) AND every custom numeric/named stepper, slider readout (`25%`), and EQ/step bar (`-3dB`)** |
| **Alt/Option-click** | **Reset to loaded program (`.stored(ref_val)` / `.default(ref_val)`) for patch controls, or fixed default for UI-only controls** | Every `Knob` (built-in!), stepper, slider, EQ/step bar |
| Right-click | Control-specific only (e.g. select harmonic envelope, toggle rest step) — never resets knobs | Specialized editors |

Rules:
- **Double-click NEVER resets a value** (only non-value gestures like the bottom-right resize grip reset on double-click).
- Plain click with `Alt` held performs ONLY the reset (never jumps a slider or toggles an option).
- `zerosize_ui::entry` guarantees strictly **one entry field open at a time** per `egui::Context`.

## 2. How `zerosize_ui::Knob` & `zerosize_ui::entry` Work
- **`zerosize_ui::Knob` already handles everything out of the box** (drag ↕, Shift fine, wheel ±1, Alt-click reset to `.default(v)` else `.stored(v)`, double-click `entry::open` + `entry::show`, label inversion via `entry::read`, and accent arc when dragged or `!= stored`).
- **Custom controls** (named/numeric steppers, `AmountSlider` `%` readout, GEQ bars, MIDI note controls) MUST call `zerosize_ui::entry` directly — never maintain a second text-edit state slot:
  ```rust
  use zerosize_ui::entry;

  let key = resp.id.with("typed");
  if resp.double_clicked() && !ui.input(|i| i.modifiers.alt) {
      entry::open(ui.ctx(), key, fmt(value));
  }
  if let Some(v) = entry::show(ui, key, value_rect, &|t| entry::read(t, lo, hi, &fmt)) {
      value = v;
  }
  ```
- Visuals (provided automatically by `zerosize_ui::entry::show`):
  - Rendered on `Order::Foreground` (`>= 76×30 pt`), backplated in `skin.ground`, recessed `skin.field()` fill, 1 px `skin.ink_3()` border (or `skin.danger` on bad input), centered `Geist Mono 15 pt`, text auto-selected on open.
  - `Enter` (parses) → commits clamped value as one host gesture (`begin → set → end`) and closes.
  - `Enter` (unrecognised) → turns `skin.danger`, stays open, re-focuses & re-selects until edited.
  - `Escape` or click elsewhere (focus lost) → cancels immediately without modifying the value.

## 3. General Label-Inverting Parser (`zerosize_ui::entry::read` + Extensions)
Never write per-parameter special-case parsers.
- **`zerosize_ui::entry::read(text, lo, hi, &label)`** inverts any display formatter in three passes:
  1. Exact normalised label match (case-insensitive, whitespace-collapsed, optional trailing `%` stripped).
  2. Finite number → nearest numeric label (or numeric tail like `CURVE 5`, `HARM 05`), automatically clamping out-of-range input.
  3. Unique label prefix (ambiguous prefixes return `None` → turns `skin.danger`).
- **Domain extensions in `factory/templates/value_entry.rs`:**
  - `read_with_units(text, lo, hi, &label)` — additionally strips `dB` and supports `<index> <name>` list labels (e.g. `"10 REVERSE"` matches `"reverse"`, `"rev"`, `"10"`, and `"10 reverse"`), delegating cleanly to `zerosize_ui::entry::read` when appropriate.
  - `parse_midi_note_range(lo, hi, zero_is_track, text)` — parses MIDI note names including sharps & enharmonic flats (`C4`, `F#3`, `Bb2`, `C-1`), `TRACK`/`OFF`, raw MIDI numbers (`0..=127` clamped), and unique label prefixes.

## 4. Press-to-Set Controls (`before_press`)
On sliders and EQ/step bars where the first press of a double-click moves the value before `double_clicked()` fires:
- Call `value_entry::before_press(ui, &resp, current_val)` to remember the value from before the first press (within `0.3 s`).
- On the double-click frame, restore that pre-press value, skip pointer-set logic, and call `zerosize_ui::entry::open(ui.ctx(), key, ...)` with the restored value so `Escape` truly restores the original value!
