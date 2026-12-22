---
name: synth-factory
description: >-
  End-to-end Synth Emulator Software Factory for Claude Code. Activate when the user
  provides hardware synthesizer firmware (plus optional device photos) and wants to
  research, emulate genuine silicon (>=10x realtime), build a Sculta 3D CAD background,
  and ship a BYO-OS/ROM VST3/CLAP plugin built on zerosize-ui with mandatory HOME,
  ANALYZER, SETUP and synth-specific pages.
---

# Synth Emulator Software Factory (Claude Code Skill)

Follow `AGENTS.md` and `factory/PIPELINE.md`.

## Workflow
1. Read `.synth-factory/state.json` (or run Phase 0 via `factory/scripts/bootstrap_factory.sh` to quarantine incoming firmware in gitignored `private-os/`).
2. Progress through `factory/phases/00_intake.md` → `07_qa_bundle_release.md`, delegating specialized stages to `.claude/agents/{firmware-researcher,silicon-emulator,sculta-3d-artist,ui-architect,qa-auditor}.md`.
3. Build all plugin UI on **`zerosize-ui`** (`https://github.com/zerosize-audio/ui`), enforce every spec in `factory/specs/` (`UI_DESIGN_SYSTEM.md`, `VALUE_ENTRY_SPEC.md`, `ANALYZER_TAB_SPEC.md`, `SCULTA_3D_SPEC.md`, `BYO_ROM_POLICY.md`), and reuse working templates in `factory/templates/`.
4. Run `factory/scripts/audit_clean_repo.sh` and `factory/scripts/verify_gate.sh --install` before final commit.
