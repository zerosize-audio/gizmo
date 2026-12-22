---
description: Run the full Synth Factory Phase 7 verification gate (silicon audit, BYO-ROM clean-repo scan, release tests, Retina screenshots, bundle & local install).
argument-hint: "[--install]"
---

# `/synth-verify` — Full Silicon, UI & BYO-ROM Release Gate

Run the `qa-auditor` checklist (`factory/phases/07_qa_bundle_release.md`):
1. Run `factory/scripts/audit_clean_repo.sh`.
2. Audit codebase for pure silicon emulation (zero modeled audio substitution).
3. Run `factory/scripts/verify_gate.sh $ARGUMENTS` (release tests, Sculta watertight check, VST3/CLAP bundle, codesign, optional local install).
4. Render and visually inspect Retina OpenGL screenshots via `examples/screenshots.rs`.
5. Report exact metrics (`boot_ms`, `realtime_x`, test count, clean-repo status, bundle paths) and update `.synth-factory/state.json`.
