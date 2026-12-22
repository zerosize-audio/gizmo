# Synth Emulator Software Factory — Master Pipeline

This pipeline converts a hardware synthesizer firmware binary + device photos into a tested, release-bundled, BYO-OS/ROM Rust VST3/CLAP plugin with pure-silicon emulation, a Sculta 3D CAD background, and a unified **`zerosize-ui`** (`https://github.com/zerosize-audio/ui`) editor.

## Phase DAG

```text
Phase 0: Intake & Quarantine (private-os/, .gitignore, state.json)
   │
   ▼
Phase 1: Firmware & Hardware Research (docs/ARCHITECTURE.md, docs/SYSEX_MAP.md)
   │
   ├──────────────────────────────────────────────┐
   ▼                                              ▼
Phase 2: Pure Silicon Emulation Core         Phase 4: Sculta 3D CAD & bg3d.rs
   │  (NO modeled substitution!)               (from device photos, WT=ok NM=0 B=0)
   ▼                                              │
Phase 3: >= 10x Realtime Optimization             │
   │  (profile, hot/cold split, LUTs, batching)   │
   └──────────────────────┬───────────────────────┘
                          ▼
Phase 5: Plugin Shell + Mandatory Pages (zerosize-ui: HOME, ANALYZER, SETUP + BYO OS/ROM)
                          │
                          ▼
Phase 6: Synth-Specific Editing Pages (zerosize-ui + 100% SysEx Coverage + Optional ROM Builder)
                          │
                          ▼
Phase 7: QA Audit, Clean-Repo Check, Retina OpenGL Screenshots, Bundle & Local Install
```

Note: **Phase 4 (Sculta 3D CAD)** depends only on device photos/dimensions and can run **in parallel** with Phases 2–3!

## State Tracking (`.synth-factory/state.json`)
Every phase updates `.synth-factory/state.json` (see `factory/templates/state.schema.json`):
- `status`: `"pending" | "in_progress" | "done" | "blocked"`
- `metrics`: `boot_ms`, `realtime_x`, `test_count`, `sculta_watertight`, `clean_repo_ok`
- `artifacts`: paths to `ARCHITECTURE.md`, `SYSEX_MAP.md`, `*_cad.glb`, screenshots, bundles.

On resume, inspect `.synth-factory/state.json`, skip phases marked `"done"` whose artifacts still pass verification, and continue from the first incomplete phase.

## Mandatory Exit Gates
No phase may advance until its gate is objectively verified:
- **Gate 0:** `private-os/` is gitignored and `audit_clean_repo.sh` passes.
- **Gate 1:** `docs/ARCHITECTURE.md` and `docs/SYSEX_MAP.md` identify CPU ISA, reset vector, MMIO map, audio ASIC registers, MIDI/SysEx format, and patch byte layout.
- **Gate 2:** Unmodified firmware boots on emulated silicon; automated test triggers MIDI note-on, captures non-silent stereo audio, sends SysEx/CC parameter change, and proves both silicon register delta AND audible spectral/waveform delta.
- **Gate 3:** Release benchmark measures `>= 10.0×` realtime with polyphonic voices active and passes silicon equivalence/regression tests.
- **Gate 4:** `sculta eval --strict --scene` reports `WT=ok NM=0 B=0` with zero warnings; `sculta_quad.png` and `sculta_back.png` visually inspected; `bg3d.rs` compiles with `zerosize_ui::Skin` colors and per-tab camera views.
- **Gate 5:** Plugin uses **`zerosize-ui`**, boots cleanly with NO OS/ROM present (showing BYO onboarding), loads user OS/ROM from `SETUP` (including `.zip` extraction), renders `HOME`, `ANALYZER` (live FFT/1/3-OCT/meters/scope/correlation), and `SETUP`, and passes `zerosize_ui::entry` typed value entry + Alt-click reset headless UI tests.
- **Gate 6:** All synth-specific pages use `zerosize-ui` widgets, render cleanly, and control 100% of `docs/SYSEX_MAP.md` parameters; DAW project save/reload restores edited patch state.
- **Gate 7:** `verify_gate.sh` + `audit_clean_repo.sh` pass; Retina OpenGL screenshots of every tab visually inspected; VST3 & CLAP bundled, codesigned, and installed locally.
