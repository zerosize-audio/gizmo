# Phase 7: QA Audit, Retina Visual Verification, Bundle & Release

## Goal
Perform a rigorous final engineering audit across silicon fidelity, BYO OS/ROM legal cleanliness, `zerosize-ui` consistency & skin contrast, visual polish of every screen, release bundling, codesigning, and local installation.

## Steps
1. **Pure-Silicon & `zerosize-ui` Integrity Audit:**
   - Verify no modeled/bypass oscillator, filter, or synth engine replaces the emulated audio ASICs.
   - Confirm every UI control drives the running hardware OS via real MIDI/SysEx/MMIO paths.
   - Confirm the editor depends on `zerosize-ui` (`https://github.com/zerosize-audio/ui`), uses `zerosize_ui::install(ctx, skin)`, `zerosize_ui::Backdrop` (`faceplate_with`/`chrome_with`), `zerosize_ui::window::{apply_zoom, resize_grip}`, and `zerosize_ui` core widgets (no duplicate hand-rolled knobs/buttons/headers/tabs/window scalers/font loaders), and passes `Skin::contrast` checks (`ground↔ink >= 7.0`, `ground↔accent >= 3.0`).
   - Verify headless `cargo test --workspace --release` passes all CPU, ASIC, SysEx, ROM/WAV, typed-entry, analyzer, and plugin tests with zero warnings.
2. **BYO OS/ROM Clean-Repo Audit:**
   - Run `factory/scripts/audit_clean_repo.sh`.
   - Confirm zero vendor firmware, mask ROMs, EPROM images, `.syx` factory banks, or vendor PDFs exist in git history, working tree, or bundled `.vst3`/`.clap` resources!
   - Verify `README.md` clearly documents where users obtain/dump their own legal OS/ROM files and where to load them in `SETUP`.
3. **Retina OpenGL Visual QA (`examples/screenshots.rs`):**
   - Adapt `factory/templates/screenshots.rs` to capture Retina 2× OpenGL 3.2 Core screenshots of:
     - `00_onboarding.png` (first-launch BYO OS prompt, no firmware loaded)
     - Every live tab (`home`, all synth-specific tabs, `analyzer` driven by real silicon audio, `setup`).
   - **Visually inspect EVERY screenshot** for:
     - Clipped or cramped labels, overlapping widgets, unreadable 3D background contrast
     - Proper alignment on the `1280 × 960` `zerosize_ui::metrics` grid and clean `TabBar` spacing
     - Live audio curves on `ANALYZER`, realistic `DotGraph`/`Envelope` curves on `FILTER`/`AMP`/etc.
   - Fix any visual defects and re-capture until every page is gallery-grade.
4. **Bundle, Codesign & Local Install:**
   - Run `factory/scripts/verify_gate.sh --install` (runs tests, `cargo xtask bundle <slug>-plugin --release`, ad-hoc macOS `codesign --force --deep --sign -`, and installs VST3 + CLAP to `~/Library/Audio/Plug-Ins/{VST3,CLAP}/`).
   - Verify `codesign -v` succeeds on installed bundles.
5. **Final Clean Git Commit:**
   - Remove temporary `screenshots/` output (keep gitignored), verify `git status` is spotless, update `.synth-factory/state.json` (`phases.7.status = "done"`), and commit cleanly to `main`.

## Exit Gate
- `factory/scripts/audit_clean_repo.sh` exits `0`.
- `factory/scripts/verify_gate.sh --install` exits `0` with `>= 10.0× RT` and all tests passing.
- Every page screenshot inspected and approved.
- Clean `git status` on `main`.
