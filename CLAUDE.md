# CLAUDE.md — Synth Emulator Software Factory

Read and obey [`AGENTS.md`](./AGENTS.md) as the engineering constitution for this workspace.

## Claude Code Entrypoints
- **Full factory run:** `/synth-factory <firmware-path> [device-photos-or-url] [plugin-slug]`
- **Single phase / resume:** `/synth-phase <0..7>`
- **Verification & release gate:** `/synth-verify`

## Specialized Subagents (`.claude/agents/`)
Delegate deep work to the matching agent while coordinating phase gates via `.synth-factory/state.json`:
1. `firmware-researcher` — Phase 1: Binary RE, service manual research, ISA/MMIO/ASIC/SysEx mapping.
2. `silicon-emulator` — Phases 2–3: Pure silicon CPU + ASIC emulation and `≥ 10× RT` optimization.
3. `sculta-3d-artist` — Phase 4: Parametric Sculta CAD from device photos → watertight GLB + skin-tinted `bg3d.rs`.
4. `ui-architect` — Phases 5–6: `nih-plug` VST3/CLAP built on **`zerosize-ui`** (`https://github.com/zerosize-audio/ui`), BYO OS/ROM, mandatory `HOME`/`ANALYZER`/`SETUP` + synth-specific pages, `zerosize_ui::entry` typed value entry.
5. `qa-auditor` — Phase 7: Pure-silicon & `zerosize-ui` audit, clean-repo ROM check, Retina screenshots, bundle & local install.

## Single Source of Truth
All phase playbooks, specs, templates, and scripts live in [`factory/`](./factory/PIPELINE.md). Never duplicate rules across prompts—always read the phase file before executing a stage.
