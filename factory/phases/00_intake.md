# Phase 0: Intake, Workspace Bootstrap & Firmware Quarantine

## Goal
Establish a clean Git repository and Rust workspace, safely quarantine incoming copyrighted firmware/ROM files outside Git, and initialize `.synth-factory/state.json`.

## Inputs
- `synth_name` (e.g., `"Kawai K5000W"`, `"Sequential Evolver"`, `"Roland V-Synth XT"`)
- `plugin_slug` (lowercase crate/plugin id, e.g., `"k5000rs"`)
- `firmware_path` (path to `.bin`, `.rom`, `.sys`, `.syx`, `.hex`, `.mid`, or `.zip` OS update)
- Optional: `rom_paths` (PCM/wave/boot EPROMs), `device_photos` (local paths or reference URLs), `theme` (`"silver"` default, `"studio"`, `"blueprint"`, or `"custom"` `Skin::from_hex` palette for `zerosize-ui`)

## Steps
1. Run `factory/scripts/bootstrap_factory.sh` (or verify workspace already bootstrapped):
   - Initializes `git init` on `main` if not already a git repo.
   - Adds strict `.gitignore` rules excluding `private-os/`, `*.sys`, `*.syx`, `*.rom`, `*.eprom`, `*.bin`, `*.hex`, `*.mid`, `*.pdf`, `target/`, `screenshots/`, and `*.wav` (except tiny synthetic test fixtures if explicitly whitelisted).
   - Copies incoming firmware/ROM files into `private-os/` (never into `src/` or `assets/`). If input is a `.zip`, extracts its contents inside `private-os/extracted/`.
2. Record initial forensic fingerprint (filenames, byte sizes, SHA-256 hashes—never raw dumps) in `.synth-factory/state.json`.
3. Create the Rust workspace layout from `factory/templates/Cargo.workspace.toml.tmpl`:
   - `crates/<slug>-core` (pure silicon emulator library + headless CLI/bench)
   - `crates/<slug>-plugin` (`nih-plug` VST3 + CLAP + `egui` UI + OpenGL 3D background)
   - `xtask` (`nih_plug_xtask` bundler)
4. Run `factory/scripts/audit_clean_repo.sh`.

## Exit Gate
- `git status` shows zero firmware/ROM/PDF files tracked or untracked.
- `.synth-factory/state.json` exists with `phases.0.status = "done"`.
- `private-os/` holds the incoming firmware binary for local development & tests.
