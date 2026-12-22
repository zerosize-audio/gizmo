# Sculta 3D CAD & Architectural Background Specification (`zerosize_ui::Backdrop`)

Derived from the multi-synth Sculta workflow proven in thread `f15f714b-d8ff-4010-b769-4b19645dd44c` (Sequential Evolver, Roland V-Synth XT, Kawai K5000R) and integrated directly into **`zerosize_ui::Backdrop`**. Starter template: [`factory/templates/synth.sculta.tmpl`](../templates/synth.sculta.tmpl).

## 1. Coordinate & Modeling Conventions (Sculta-Pipe)
- **Units:** `units("mm")`, Z-up (`+X` right, `-Y` front face, `+Y` rear panel, `+Z` up).
- **Front-panel local helper:** Author front controls in natural `(u, v, w)` panel coordinates (`+Z` outward from faceplate, `+Y` up, `+X` right) and place them via:
  ```sculta
  def to_front(m) = m | rot(90, 0, 0) | move(0, Y_FRONT, Z_MID)
  ```
- **Modular Named Assemblies:** Split into crisp named solids (`front_faceplate`, `chassis_body`, `lcd_bezel`, `knobs`, `buttons`, `rear_io`, `feet`, etc.) so both the CAD GLB and optional PBR studio handover preserve clean part boundaries.
- **Real Hardware Accuracy from Device Photos:**
  - Always verify official width × depth × height in millimeters from the service/owner manual.
  - Cut real recesses for displays, floppy/card drives, rack slots, rear DIN MIDI jacks, 1/4" audio jacks, and IEC/DC power inlets using `cut(...)` and crisp `bevel(...)`.
  - Include tactile landmarks (knurled jog wheels, slider caps, angled desktop chassis wedges, side ventilation louvers, rear screws & jacks) — these give the hidden-line 3D CAD background unmistakable silhouette recognition on every tab!

## 2. Mandatory Watertight Export Gate
Evaluate via Sculta MCP (`sculta::eval`, `sculta::inspect`, `sculta::export`) or CLI:
```bash
sculta eval --strict --scene \
  --out crates/<slug>-plugin/assets/<slug>_cad.glb \
  --draw cad/<slug>_blueprint.svg \
  cad/<slug>.sculta
```
Required metrics:
- **`WT=ok`** (100% watertight)
- **`NM=0`** (zero non-manifold edges)
- **`B=0`** (zero boundary/open edges)
- Zero Sculta warnings.
- Render and visually inspect `sculta_quad.png` (4-view preview) and `sculta_back.png` (rear I/O view) against the real hardware photos before moving on!

## 3. Native OpenGL 3.2 Core Background (`bg3d.rs`) Implementing `zerosize_ui::Backdrop`
- Embed `crates/<slug>-plugin/assets/<slug>_cad.glb` via `include_bytes!`.
- Parse glTF binary mesh positions/indices (glTF Y-up meters), center and normalize bounding box to unit scale.
- Extract **vertex-welded architectural crease edges** (dihedral angle threshold) + GPU silhouette contours.
- **Implement `zerosize_ui::Backdrop` directly on `Bg3d`:**
  ```rust
  impl zerosize_ui::Backdrop for Bg3d {
      fn prepare(&mut self, ctx: &egui::Context) {
          self.set_backing_scale(ctx.pixels_per_point());
      }
      fn step(&mut self, dt: f32) {
          Bg3d::step(self, dt);
      }
      fn set_page(&mut self, page: usize) {
          self.set_view(BgView::from_page(page));
      }
      fn set_pointer(&mut self, x: f32, y: f32) {
          Bg3d::set_pointer(self, x, y);
      }
      fn repaint_after(&self) -> Option<std::time::Duration> {
          self.needs_repaint().then(|| std::time::Duration::from_millis(33))
      }
      fn shape(&mut self, rect: egui::Rect, skin: &zerosize_ui::Skin) -> Option<egui::Shape> {
          if self.is_visible() {
              let ground_lin = zerosize_ui::Skin::linear(skin.ground);
              let line_lin = zerosize_ui::Skin::linear(skin.mix(0.22));
              Some(egui::Shape::Callback(self.paint_callback(rect, ground_lin, line_lin)))
          } else if self.has_gl_resources() {
              Some(egui::Shape::Callback(self.release_callback(rect)))
          } else {
              None
          }
      }
  }
  ```
- **Render every frame with one call:**
  ```rust
  let plate = zerosize_ui::faceplate_with(ui, page_idx, &mut [&mut self.bg3d]);
  // Or add optional Bluebox-style scanlines: &mut [&mut self.bg3d, &mut self.scanlines]
  ```
  `faceplate_with` (or `chrome_with`) automatically fills `skin.ground`, calls `prepare` / `set_page` (on change) / `set_pointer` (`-1..=1`) / `step(dt)` / `shape(screen, &skin)`, schedules repaints via `repaint_after`, and draws the faceplate frame on top!
- **Skin-Driven Two-Pass Hidden-Line Rendering (works with ANY `zerosize_ui::Skin`):**
  - Never hardcode light/dark RGB constants — pass `Skin::linear(skin.ground)` for the depth-occluder fill and `Skin::linear(skin.mix(0.18..0.28))` for hidden-line crease & silhouette edges (small clip-space Z-bias `-0.0008`), so the 3D machine reads like a crisp engineering drafting blueprint behind foreground `zerosize_ui` widgets on `STUDIO`, `BLUEPRINT`, `SILVER`, or custom skins!
- **Per-Tab `BgView` Camera Presets:**
  - `Home`: classic 3/4 hero overview
  - `Source` / `Osc`: close-up on oscillator/wave controls
  - `Filter` / `Amp`: close-up on filter/LCD or amp controls (with subtle cutoff reactivity)
  - `Fx`: rear-panel audio output jacks
  - `Analyzer`: elevated rear-panel I/O & chassis overview
  - `Setup`: rear MIDI / power / regulatory plate
- **DAW Reliability Rules:**
  - Call `bg3d.reset_gl_context()` inside `create_egui_editor`'s init closure (DAWs destroy and recreate GL contexts on window close/reopen!).
  - When toggled off in `SETUP`, `shape()` returns `release_callback(rect)` while `has_gl_resources()` is true so GPU memory is cleanly freed.
  - Clamp `dt <= 0.05s` inside `step()` so pausing/resuming never causes camera jumps or jank.
