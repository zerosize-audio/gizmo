# UI Design System — `zerosize-ui` (Zerosize Audio Line-Art Control Kit)

All Synth Factory plugin editors MUST be built directly on the shared **`zerosize-ui`** crate:

- **Repository:** `https://github.com/zerosize-audio/ui`
- **Cargo dependency (`Cargo.toml`):**
  ```toml
  zerosize-ui = { git = "https://github.com/zerosize-audio/ui.git", branch = "main" }
  ```
  *(Uses `egui 0.31`, matching `nih_plug_egui`, so `zerosize_ui` widgets take `nih_plug_egui::egui::Ui` directly. Requires Rust `>= 1.88`, edition 2024 in `zerosize-ui`; host crates can be edition 2021 or 2024. Embeds Geist + Geist Mono with SIL OFL 1.1 `OFL.txt` automatically.)*

**Strict Rule:** Never hand-roll duplicate knobs, buttons, capsules, segments, headers, tab bars, flow nodes, ADSR envelopes, dot graphs, text/number fields, waveform views, window scalers/resize grips, backdrop plumbing, or Geist font loaders. Always use `zerosize_ui` directly, and build any synth-specific custom graphics (harmonic drawpads, GEQ bars, live analyzer plots) using `zerosize_ui::{Skin, Type, metrics, text, paint_tracked, tracked_width, entry}`.

---

## 1. Initialization, Backdrop & `nih-plug` Wiring

Call `zerosize_ui::install(ctx, skin)` **once** inside `create_egui_editor`'s build closure to install both fonts and the `Skin`:

```rust
use nih_plug_egui::{create_egui_editor, egui};
use zerosize_ui::{Knob, Skin, metrics, window};

const DESIGN: (u32, u32) = (metrics::CANVAS_W as u32, metrics::CANVAS_H as u32);

create_egui_editor(
    editor_state,
    (),
    |ctx, _| zerosize_ui::install(ctx, Skin::SILVER), // or Skin::STUDIO / Skin::BLUEPRINT / Skin::from_hex(...)
    move |ctx, setter, _| {
        window::apply_zoom(ctx, editor_state.size(), DESIGN);
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
            // 1. Fill ground, step & paint Backdrop layers (e.g. Sculta Bg3d, Scanlines), draw faceplate frame:
            let plate = zerosize_ui::faceplate_with(ui, page, &mut [&mut bg3d]);
            let screen = ui.max_rect();
            // 2. Lay out Header in metrics::header_rect(screen), content in metrics::content_rect(screen),
            //    and TabBar in metrics::tabbar_rect(screen) (or Chrome::tabbar(screen)).
            // 3. Wire Knob edits into ParamSetter:
            let param = &params.cutoff;
            let mut v = param.value();
            let resp = ui.add(
                Knob::new(&mut v, 0..=127)
                    .label("CUTOFF")
                    .slot("E1")
                    .stored(stored.cutoff),
            );
            if resp.drag_started() { setter.begin_set_parameter(param); }
            if resp.changed() {
                if !resp.dragged() { setter.begin_set_parameter(param); }
                setter.set_parameter(param, v);
                if !resp.dragged() { setter.end_set_parameter(param); }
            }
            if resp.drag_stopped() { setter.end_set_parameter(param); }

            // 4. Bottom-right aspect-locked resize grip (double-click resets to default scale):
            let grip = window::resize_grip(ui, editor_state.size(), DESIGN, 0.625);
            if let Some(size) = grip.request {
                let _ = editor_state.set_requested_size(size);
            }
            if let Some(scale) = grip.settled {
                save_default_scale(scale);
            }
        });
    },
)
```

---

## 2. Three-Input `Skin` Colour System

A plugin picks three colours (`ground`, `ink`, `accent`). Every neutral is an **opaque mix** of `ground` toward `ink` via `skin.mix(a)`, keeping anti-aliased hairlines razor-sharp over busy backgrounds:

| Preset / Constructor | `ground` | `ink` | `accent` | Example |
| :--- | :--- | :--- | :--- | :--- |
| `Skin::STUDIO` | `#0A0A0A` | `#EDEDED` | `#FF5A1F` | V-Synth XT (near-black studio) |
| `Skin::BLUEPRINT` | `#1E4DA8` | `#F4F7FF` | `#FF7A3D` | Bluebox (blueprint blue) |
| `Skin::SILVER` | `#D6DAE0` | `#0D0F14` | `#C4381C` | K5000RS (satin aluminum silver) |
| `Skin::from_hex(g, i, a)` | custom | custom | custom | Any synth-specific signature palette |

Derived colour methods on `Skin` (from `Skin::current(ui.ctx())`):
- `skin.ink_2()` (78%) — captions, button labels, idle tabs
- `skin.ink_3()` (72%) — sub-labels, idle segment options
- `skin.line_hi()` (52%) — control outlines, knob track, slider track, signal-chain wire
- `skin.ink_off()` (34%) — disabled text & controls
- `skin.grid()` (30%) — graph dots, off dot inside `Node`
- `skin.line()` (20%) — 1 px faceplate frame, tab-bar rule, dividers
- `skin.press()` (10%) — pressed button wash
- `skin.field()` (7%) — recessed wells (`Field`, `NumberField`, typed-value entry)
- `skin.well()` (−3% away from ink) — sunken drawing containers (waveforms, spectrum/scope plots, sequencer grids)
- `skin.danger` — invalid typed-entry red (auto-selected for light/dark ground, overridable via `.with_danger(hex)`)
- `Skin::linear(c) -> [f32; 3]` — linear-light RGB in `0..=1` for OpenGL/shader backdrops (`bg3d.rs`)

**Contrast Rule:** Every custom `Skin::from_hex(...)` MUST pass a unit test asserting:
```rust
assert!(Skin::contrast(skin.ground, skin.ink) >= 7.0);
assert!(Skin::contrast(skin.ground, skin.ink_3()) >= 4.5);
assert!(Skin::contrast(skin.ground, skin.line_hi()) >= 3.0);
assert!(Skin::contrast(skin.ground, skin.accent) >= 3.0);
```
**Accent Discipline:** `skin.accent` marks *one* thing at a time: active tab dot, switched-on capsule LED, active signal-flow node dot, slider fill, a knob being dragged or differing from `.stored(...)`, or a peak/phase warning. Never fill a button with accent.

---

## 3. Fixed Layout Rules, Metrics & Window Scale (`metrics` + `window`)

Editors are a fixed logical canvas (`metrics::CANVAS_W = 1280.0`, `metrics::CANVAS_H = 960.0`), scaled as a whole via `zerosize_ui::window::{apply_zoom, resize_grip, scaled_size}` — **never reflow layouts**.

| Rule | Constant / Helper |
| :--- | :--- |
| Window margins | Content `40 px` (`metrics::SPACE_10`) from window edge on every side; header tools end `40 px` from right edge |
| Header | `metrics::HEADER_H = 60.0` (`metrics::header_rect(screen)`); readouts start `48 px` after wordmark, `40 px` apart |
| Faceplate / Content | `metrics::plate_rect(screen)` (`PLATE_INSET = 10.0`), `metrics::content_rect(screen)` |
| Tab bar | Hairline `80 px` above window bottom (`metrics::TABBAR_FROM_BOTTOM`, `metrics::tabbar_rect(screen)` / `Chrome::tabbar(screen)`); active dot `18 px` under hairline, labels centred `44 px` under it |
| Text in a row | Shared baseline via `text::row_baseline` / `text::center_for_baseline` (no optical cap drop; egui centres Geist caps natively) |
| Heights | `metrics::BUTTON_H = 36.0` (buttons, capsules, `AmountSlider`), `metrics::ROW_H = 30.0` (settings switches/number fields), `metrics::FIELD_H = 40.0` (standalone fields) |
| Radii | `RADIUS_SM = 2` (switch inner cells, icons), `RADIUS_MD = 3` (pressed/typed/picked controls), `RADIUS_LG = 4` (containers: faceplate frame, pads, wells, nav box) |
| Knobs | `KNOB_LG = 112`, `KNOB_MD = 88`, `KNOB_SM = 64`, `KNOB_MINI = 20`; slot id `22 px` above ring, caption `18 px` below ring; `DRAG_PX = 220`, `DRAG_FINE_PX = 900` |
| Hover | Actions (`Button`, `Capsule`, `Pad`) brighten outline to `skin.ink`; value boxes (`Field`, `NumberField`) to `skin.ink_3()` |

### Per-Plugin Style Choices (Pick One Consistently per Plugin)
- **`KnobStyle::Arc`** (Bluebox, K5000RS: arc always drawn) vs **`KnobStyle::Dot`** (VXT, Digicore: dot only, accent arc when dragged or changed).
- **`Chrome::Frame`** (1 px faceplate frame) vs **`Chrome::Rules`** (full-width hairline under header, no frame) via `chrome_with`.
- **`Spread::Cells`** (`≥ 8` tabs) vs **`Spread::Edges`** (few tabs, flush with margins) on `TabBar`.

---

## 4. Complete `zerosize_ui` Widget & Module Catalog

| Widget / Module | Purpose |
| :--- | :--- |
| `Backdrop`, `faceplate_with`, `chrome_with`, `Chrome`, `Scanlines` | Ground fill + 3D hardware wireframe / scanline backdrop slot + frame/rules chrome + motion-driven repaints. |
| `window::{apply_zoom, resize_grip, scaled_size, current_scale}` | Whole-editor zoom scaling and bottom-right aspect-locked resize grip. |
| `Header`, `Readout`, `TabBar` (`Spread`), `nav_switch` | Top 60 px header bar, caption+value readouts, bottom 80 px tab bar, compact page+setup nav switch. |
| `Knob` (`KnobSize`, `KnobStyle`) | Value ring with built-in drag ↕, Shift fine, wheel ±1, Alt-click reset, double-click `entry`, accent edited/dragged arc. |
| `Button`, `Icon`, `Capsule` | 36 px outlined action buttons (`strong`, `active`, `Icon::Dice / Stop / Play / Gear / arrows`) and LED pill toggles. |
| `Segment` (`Mark::Underline` / `Mark::Accent`), `Switch` | Inline text choices (accent underline or compact accent text) and boxed settings choice rows (`HOST \| INTERNAL`). |
| `AmountSlider`, `patch_stepper` (`Step`), `NumberField` | 0..=1 randomise slider, huge `‹ 001 ›` program stepper, boxed integer field with knob gestures + MIDI-learn accent state. |
| `Node` (`NodeState`, `NodeLayout`), `signal_chain` | 56 px signal-flow blocks threaded on a 1 px wire. |
| `DotGraph`, `Envelope` | Dotted-grid plots (filter curves, waveshapers, breakpoint curves) and ADSR line drawings. |
| `Pad` (`PadState`), `led`, `led_rgb`, `LevelMeter`, `meter_ballistics` | Momentary pads with LEDs, glowing mono/RGB LEDs, output meters with peak hold & 0 dBFS tick. |
| `Waveform`, `Peaks`, `SliceRow` | Sample waveform bars with slice marks/playing highlight/crop handles (ideal for `ROM` Builder / samplers) and slice/step nodes on a hairline. |
| `table_header`, `TableRow`, `Columns` | Searchable patch/sample lists with selection, playing mark, and reorder arrows. |
| `Field`, `Label`, `body`, `rule`, `Bar`, `spinner`, `Link`, `note` | Recessed text fields, tracked labels, prose, dividers, capacity bars, busy spinner, accent links, small mono hints. |
| `paint_tracked`, `tracked_width`, `Type`, `text::row_baseline` | Exact tracked typography on the shared type scale. |
| `entry::{read, is_open, open, show}` | Shared `Order::Foreground` typed value entry (see `VALUE_ENTRY_SPEC.md`). |

For reference layouts and pixel-exact verification, consult `examples/snapshot.rs` and `examples/measure.rs` in `https://github.com/zerosize-audio/ui`.
