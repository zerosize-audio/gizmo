---
description: Run the end-to-end Synth Emulator Software Factory from incoming synth firmware to a pure-silicon BYO-OS/ROM VST3/CLAP plugin with Sculta 3D background and zerosize-ui mandatory HOME/ANALYZER/SETUP + synth-specific UI.
argument-hint: "[firmware-path] [device-photos-or-url] [plugin-slug]"
---

# `/synth-factory` — End-to-End Synth Emulator Software Factory

Arguments received: `$ARGUMENTS`

You are orchestrating the **Synth Emulator Software Factory** defined in `AGENTS.md` and `factory/PIPELINE.md`.

## Mandatory Rules (Read First)
1. **Pure Silicon Emulation Only:** Never substitute hardware audio ASICs or firmware logic with modeled synthesis. The unmodified firmware MUST boot on emulated CPU + audio silicon.
2. **BYO OS / ROM Clean Repo:** Never commit vendor firmware, ROMs, EPROMs, `.syx` banks, or `.pdf` manuals to git. Quarantine incoming firmware in `private-os/` (gitignored).
3. **Performance Bar:** Reach **`>= 10× realtime`** in `--release` before starting UI phases.
4. **3D Background:** Build a watertight (`WT=ok NM=0 B=0`) Sculta 3D CAD model from device photos and embed it in OpenGL 3.2 Core `bg3d.rs`, tinted from `zerosize_ui::Skin` and layered inside `zerosize_ui::faceplate(ui)`.
5. **`zerosize-ui` + Mandatory UI Pages:** Build the entire UI on **`zerosize-ui`** (`https://github.com/zerosize-audio/ui`: `1280×960` fixed logical canvas, embedded Geist + Geist Mono, 3-colour `Skin`, shared `Knob`/`Header`/`TabBar`/`Node`/`signal_chain`/`DotGraph`/`Envelope`/`entry` kit), with mandatory **`HOME`**, **`ANALYZER`**, **`SETUP`**, then synth-specific tabs covering 100% of hardware parameters.

## Execution Protocol
1. Check `.synth-factory/state.json`. If missing, run Phase 0 (`factory/phases/00_intake.md`) using `$ARGUMENTS` (ask concise clarifying questions ONLY if firmware path or synth name cannot be inferred).
2. Read `factory/PIPELINE.md` and execute phases in DAG order, updating `.synth-factory/state.json` after each exit gate passes:
   - **Phase 0:** `factory/phases/00_intake.md` (run `factory/scripts/bootstrap_factory.sh` if needed)
   - **Phase 1:** Delegate to subagent `firmware-researcher` (`factory/phases/01_research.md`) → produces `docs/ARCHITECTURE.md` & `docs/SYSEX_MAP.md`.
   - **Phases 2 & 3 (sequential) || Phase 4 (can run in parallel!):**
     - Delegate Phases 2–3 to `silicon-emulator` (`factory/phases/02_emulation_core.md`, `03_realtime_optimization.md`) until real silicon boots, plays audio, responds to SysEx/CC, and runs **`>= 10× RT`**.
     - Delegate Phase 4 to `sculta-3d-artist` (`factory/phases/04_sculta_3d_background.md`) using device photos → watertight `*_cad.glb` (`WT=ok NM=0 B=0`) + skin-tinted `bg3d.rs`.
   - **Phases 5 & 6:** Delegate to `ui-architect` (`factory/phases/05_plugin_shell_mandatory.md`, `06_synth_specific_ui.md`) → `zerosize-ui` editor, BYO OS/ROM onboarding, mandatory `HOME`/`ANALYZER`/`SETUP`, synth-specific tabs, `zerosize_ui::entry` typed value entry, DAW state persistence.
   - **Phase 7:** Delegate to `qa-auditor` (`factory/phases/07_qa_bundle_release.md`) → pure-silicon & `zerosize-ui` audit, `audit_clean_repo.sh`, Retina OpenGL screenshots of EVERY tab (show `ANALYZER` & key pages for review), `verify_gate.sh --install`, and clean commit on `main`.
3. Never advance past a phase whose exit gate has not passed.
