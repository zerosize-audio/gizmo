---
name: synth-sculta-3d
description: >-
  Phase 4 of the Synth Emulator Software Factory. Use to model a hardware
  synthesizer from device photos in Sculta (watertight WT=ok NM=0 B=0 GLB +
  blueprint SVG) and build the skin-tinted OpenGL 3.2 Core architectural
  hidden-line 3D background (bg3d.rs) layered on zerosize_ui::faceplate.
---

# Sculta 3D CAD & Architectural Background Skill (Phase 4)

Read [`factory/phases/04_sculta_3d_background.md`](../../../factory/phases/04_sculta_3d_background.md), [`factory/specs/SCULTA_3D_SPEC.md`](../../../factory/specs/SCULTA_3D_SPEC.md), and [`factory/templates/synth.sculta.tmpl`](../../../factory/templates/synth.sculta.tmpl). Also activate the `sculta` skill/MCP tools when available.

## Checklist
1. Inspect device photos (front, rear, top/side) and verify exact millimeter dimensions (`W × D × H`).
2. Author parametric `cad/<slug>.sculta` (`units("mm")`, Z-up, named watertight parts).
3. Run strict evaluation: `sculta eval --strict --scene --out crates/<slug>-plugin/assets/<slug>_cad.glb --draw cad/<slug>_blueprint.svg cad/<slug>.sculta` and confirm **`WT=ok NM=0 B=0`** with zero warnings.
4. Render and visually verify `sculta_quad.png` and `sculta_back.png` against real photos.
5. Build `crates/<slug>-plugin/src/bg3d.rs` implementing `zerosize_ui::Backdrop` (`prepare`, `step`, `set_page`, `set_pointer`, `repaint_after`, `shape(rect, skin)` using `Skin::linear` for ground/line colors, `reset_gl_context()`, `release_callback`, per-tab `BgView` camera presets) so `zerosize_ui::faceplate_with` drives it automatically.
6. Update `.synth-factory/state.json` (`phases.4.status = "done"`, `metrics.sculta_watertight = true`).
