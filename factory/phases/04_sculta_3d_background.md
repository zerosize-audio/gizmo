# Phase 4: Sculta 3D CAD Model & Architectural Background (`bg3d.rs`)

> Derived directly from the Sculta-from-device-photos pipeline proven on Sequential Evolver, Roland V-Synth XT, and Kawai K5000R, plugged into `zerosize_ui::Backdrop`. See [`factory/specs/SCULTA_3D_SPEC.md`](../specs/SCULTA_3D_SPEC.md) and [`factory/templates/synth.sculta.tmpl`](../templates/synth.sculta.tmpl).

## Goal
Author a watertight parametric 3D CAD model of the physical synthesizer from real device photos & official dimensions in **Sculta**, export `assets/<slug>_cad.glb` (`WT=ok NM=0 B=0`), and implement `zerosize_ui::Backdrop` on a subtle, skin-driven OpenGL 3.2 Core architectural hidden-line renderer (`bg3d.rs`) with per-tab camera views.

## Steps
1. **Visual & Dimensional Study from Device Photos:**
   - Collect or inspect front, rear, top/angled, and close-up photos of the exact synthesizer hardware (from user-supplied paths or official manufacturer/reverb/brochure photos).
   - Record official millimeter dimensions (`W × D × H`), chassis form factor (desktop wedge, 19" EIA 2U/3U/4U rackmount, keyboard, desktop tilted module), bezel bevels, rack ears/end-cheeks, rubber feet, and physical control positions:
     - Displays (LCD / OLED / 7-segment LED bezels & recesses)
     - Rotary knobs, knurled jog/value dials, pitch/mod wheels, sliders
     - Pushbutton arrays, keypad clusters, status LEDs, power switch
     - Storage slots (floppy, PC Card, smartmedia, SD)
     - Rear panel I/O (IEC AC / DC inlet, 5-pin DIN MIDI In/Out/Thru, 1/4" TRS main/individual outputs, headphones, pedals, vents, screws)
2. **Author Parametric `cad/<slug>.sculta`:**
   - Start from `factory/templates/synth.sculta.tmpl` (`units("mm")`, Z-up, `-Y` front face, `+Y` rear face).
   - Use helper transforms (`to_front(m) = m | rot(90, 0, 0) | move(0, Y_FRONT, Z_MID)`) so every front-panel control is positioned cleanly in faceplate `(u, v)` coordinates.
   - Keep every sub-assembly as a clean named watertight solid (`front_faceplate`, `chassis_body`, `knobs`, `buttons`, `lcd_bezel`, `rear_io`, etc.) using `bevel()`, `cut()`, `mat()`, and `flat()`.
3. **Strict Watertight Evaluation & Visual Inspection:**
   - Evaluate via Sculta MCP (`sculta::eval` / `sculta::inspect` / `sculta::export`) OR CLI:
     ```bash
     sculta eval --strict --scene \
       --out crates/<slug>-plugin/assets/<slug>_cad.glb \
       --draw cad/<slug>_blueprint.svg \
       cad/<slug>.sculta
     ```
   - **Mandatory check:** Inspect output metrics and verify **`WT=ok NM=0 B=0`** (watertight, zero non-manifold edges, zero open boundaries, zero warnings).
   - Render `sculta_quad.png` (4-view studio CAD preview) and `sculta_back.png` (rear I/O view) and **visually inspect both images** against the reference device photos! Iterate dimensions/proportions until every major knob, screen, button group, and rear jack matches the real hardware.
4. **Implement `zerosize_ui::Backdrop` on `Bg3d` (`bg3d.rs`):**
   - Embed `<slug>_cad.glb` via `include_bytes!("../assets/<slug>_cad.glb")`.
   - Implement `zerosize_ui::Backdrop` (`prepare`, `step`, `set_page`, `set_pointer`, `repaint_after`, `shape(rect, skin)`) so `zerosize_ui::faceplate_with(ui, page, &mut [&mut self.bg3d])` drives animation, parallax, page-view transitions, repaints, and rendering automatically!
   - Drive all shader colours from the `skin: &zerosize_ui::Skin` passed to `shape()` using `Skin::linear(skin.ground)` (depth-occluder fill) and `Skin::linear(skin.mix(0.22))` (hidden-line crease & silhouette edges with clip-space Z-bias) so `bg3d.rs` works seamlessly across `Skin::STUDIO`, `Skin::BLUEPRINT`, `Skin::SILVER`, and custom skins!
   - Keep line contrast **subtly translucent** so foreground `zerosize_ui` knobs, labels, and graphs remain 100% legible at all zoom levels.
   - Smoothly interpolated per-tab `BgView` camera presets (`Home`, `Source`/`Osc`, `Filter`, `Fx`, `Analyzer`, `Setup`, etc.) + subtle audio-energy/cutoff reactivity.
   - Clean GL lifecycle: `reset_gl_context()` on DAW editor reopen, and `release_callback(rect)` when the 3D background is toggled off in `SETUP`.

## Exit Gate
- `crates/<slug>-plugin/assets/<slug>_cad.glb` exists and passed `sculta eval --strict` with **`WT=ok NM=0 B=0`**.
- `sculta_quad.png` & `sculta_back.png` visually verified against hardware photos.
- `bg3d.rs` implements `zerosize_ui::Backdrop`, compiles cleanly with `Skin::linear` tinting, and has a `BgView` variant for every mandatory & synth-specific tab.
- `.synth-factory/state.json` updated with `phases.4.status = "done"` and `metrics.sculta_watertight = true`.
