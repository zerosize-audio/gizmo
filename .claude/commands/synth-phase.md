---
description: Execute or resume a single Synth Factory phase (0 through 7) and verify its exit gate.
argument-hint: "<phase-number 0..7>"
---

# `/synth-phase` — Run or Resume Single Factory Phase

Requested phase: `$ARGUMENTS`

1. Read `AGENTS.md`, `.synth-factory/state.json`, and the matching playbook in `factory/phases/`:
   - `0` → `factory/phases/00_intake.md`
   - `1` → `factory/phases/01_research.md` (`firmware-researcher`)
   - `2` → `factory/phases/02_emulation_core.md` (`silicon-emulator`)
   - `3` → `factory/phases/03_realtime_optimization.md` (`silicon-emulator`)
   - `4` → `factory/phases/04_sculta_3d_background.md` (`sculta-3d-artist`)
   - `5` → `factory/phases/05_plugin_shell_mandatory.md` (`ui-architect`)
   - `6` → `factory/phases/06_synth_specific_ui.md` (`ui-architect`)
   - `7` → `factory/phases/07_qa_bundle_release.md` (`qa-auditor`)
2. Verify prerequisite phase artifacts exist before starting.
3. Execute the phase completely, verify its Exit Gate, and update `.synth-factory/state.json`.
