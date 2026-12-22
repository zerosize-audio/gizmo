---
name: synth-factory
description: >-
  Master Synth Emulator Software Factory workflow for Antigravity. Use when the
  user provides hardware synthesizer firmware (plus optional device photos) and
  wants to research the hardware, build a pure-silicon emulator (>=10x realtime),
  generate a watertight Sculta 3D CAD background, and ship a BYO-OS/ROM VST3/CLAP
  plugin built on zerosize-ui with mandatory HOME, ANALYZER, SETUP and synth-specific UI pages.
---

# Synth Emulator Software Factory (Antigravity Master Skill)

Read [`AGENTS.md`](../../../AGENTS.md) and [`factory/PIPELINE.md`](../../../factory/PIPELINE.md) first.

## Two Ways to Run

### Option A — Automated Orchestration via `run_workflow` (Recommended)
Run [`.agents/workflows/synth-factory/workflow.py`](../../workflows/synth-factory/workflow.py) with `run_workflow(ScriptPath=..., Args={...})`:
- Automatically executes Phases 0 → 1, fans out **Phases 2–3 (Silicon Emulation + ≥10× RT)** in parallel with **Phase 4 (Sculta 3D CAD)**, then runs Phases 5 → 6 (`zerosize-ui` Plugin Shell, Mandatory Pages, Synth-Specific UI) and Phase 7 (QA, Retina Screenshots, Bundle & Install).

### Option B — Step-by-Step Interactive Execution
Execute phases sequentially using the specialized skills and phase runbooks in `factory/phases/`:
1. **Phase 0 (Intake):** Run `factory/scripts/bootstrap_factory.sh` to quarantine incoming firmware into gitignored `private-os/` and initialize `.synth-factory/state.json`.
2. **Phase 1 (Research):** Load `synth-research` (`factory/phases/01_research.md`) → `docs/ARCHITECTURE.md` & `docs/SYSEX_MAP.md`.
3. **Phases 2–3 (Pure Silicon + ≥10× RT):** Load `synth-silicon` (`factory/phases/02_emulation_core.md`, `03_realtime_optimization.md`).
4. **Phase 4 (Sculta 3D CAD):** Load `synth-sculta-3d` (`factory/phases/04_sculta_3d_background.md`).
5. **Phases 5–6 (Plugin UI on `zerosize-ui`):** Load `synth-plugin-ui` (`factory/phases/05_plugin_shell_mandatory.md`, `06_synth_specific_ui.md`).
6. **Phase 7 (QA & Release):** Follow `factory/phases/07_qa_bundle_release.md`, run `factory/scripts/audit_clean_repo.sh` and `factory/scripts/verify_gate.sh --install`, and inspect Retina OpenGL screenshots of every page before committing.
