# GEMINI.md — Synth Emulator Software Factory (Antigravity)

Read and obey [`AGENTS.md`](./AGENTS.md) as the engineering constitution for this workspace.

## Antigravity Entrypoints
1. **Dynamic Orchestration (`run_workflow`):** Run [`.agents/workflows/synth-factory/workflow.py`](./.agents/workflows/synth-factory/workflow.py) using `run_workflow(ScriptPath=..., Args=...)` validated against [`.agents/workflows/synth-factory/workflow.json`](./.agents/workflows/synth-factory/workflow.json).
2. **Progressive-Disclosure Skills (`.agents/skills/`):**
   - `synth-factory` — Master orchestrator across Phases 0–7.
   - `synth-research` — Phase 1 firmware & hardware forensics.
   - `synth-silicon` — Phases 2–3 pure silicon emulation & `≥ 10× RT` optimization.
   - `synth-sculta-3d` — Phase 4 Sculta 3D CAD from device photos & skin-tinted OpenGL `bg3d.rs`.
   - `synth-plugin-ui` — Phases 5–6 `nih-plug` UI built on **`zerosize-ui`** (`https://github.com/zerosize-audio/ui`: `HOME`/`ANALYZER`/`SETUP` + synth tabs + `zerosize_ui::entry` + BYO OS/ROM).

## Single Source of Truth
All phase playbooks, specs, templates, and scripts live in [`factory/`](./factory/PIPELINE.md).
