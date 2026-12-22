"""Antigravity dynamic workflow (`run_workflow`) for the Synth Emulator Software Factory.

Orchestrates Phases 0 -> 7 with parallel execution of:
  - Track A: Pure-Silicon Emulation Core + >= 10x Realtime Optimization (Phases 2-3)
  - Track B: Sculta Parametric 3D CAD & Architectural bg3d.rs Background (Phase 4)
followed by Plugin Shell & Mandatory Pages built on `zerosize-ui` (Phase 5),
Synth-Specific UI (Phase 6), and QA Audit / Retina OpenGL Visual Verification /
Bundle & Local Install (Phase 7).
"""

import json

synth_name = args["synth_name"]
plugin_slug = args["plugin_slug"]
firmware_path = args["firmware_path"]
device_photos = args.get("device_photos", [])
theme = args.get("theme", "silver")
min_rt = float(args.get("min_realtime_x", 10.0))
install_local = bool(args.get("install_local", True))

photos_text = ", ".join(device_photos) if device_photos else "(search official product & rear-panel photos online)"

# --------------------------------------------------------------------------- Phase 0: Intake & Quarantine
phase("Phase 0: Intake & Firmware Quarantine")
intake = await agent(
    f"""Execute Phase 0 of the Synth Emulator Software Factory.
Read AGENTS.md and factory/phases/00_intake.md.

Inputs:
- Synth Name: {synth_name}
- Plugin Slug: {plugin_slug}
- Incoming Firmware: {firmware_path}
- Device Photos / Refs: {photos_text}
- zerosize-ui Skin Theme: {theme}
- Min Realtime Target: {min_rt}x

Steps:
1. Ensure git repo exists on branch main and .gitignore strictly excludes private-os/ and all firmware/ROM/SysEx/PDF extensions.
2. Quarantine the incoming firmware into private-os/ (extracting .zip if applicable) and create .synth-factory/state.json.
3. Scaffold the Rust workspace using factory/templates/Cargo.workspace.toml.tmpl (pre-wired with `zerosize-ui` from https://github.com/zerosize-audio/ui.git; crates/{plugin_slug}-core, crates/{plugin_slug}-plugin, xtask).
4. Run factory/scripts/audit_clean_repo.sh and verify exit code 0.
""",
    schema={
        "type": "object",
        "required": ["ok", "quarantined_files", "clean_repo"],
        "properties": {
            "ok": {"type": "boolean"},
            "quarantined_files": {"type": "array", "items": {"type": "string"}},
            "clean_repo": {"type": "boolean"},
        },
    },
    role="Phase 0: Intake & Quarantine",
)
log(f"Phase 0 done: quarantined={intake['quarantined_files']}, clean_repo={intake['clean_repo']}")
if not intake["ok"] or not intake["clean_repo"]:
    raise RuntimeError(f"Phase 0 exit gate failed: {intake}")

# --------------------------------------------------------------------------- Phase 1: Firmware & Hardware Research
phase("Phase 1: Firmware & Hardware Research")
research = await agent(
    f"""Execute Phase 1 (Research) for {synth_name} (`{plugin_slug}`).
Read AGENTS.md, factory/phases/01_research.md, and factory/specs/BYO_ROM_POLICY.md.

Inspect the quarantined firmware files in private-os/: {intake['quarantined_files']}.
Produce complete, address-verified:
- docs/ARCHITECTURE.md (CPU ISA, vector table, memory/MMIO map, audio ASICs, timers, MIDI UART, PCM/Wave ROM layout)
- docs/SYSEX_MAP.md (every MIDI/SysEx message, patch byte layout, min/max/signed/display format for every parameter, and exact list of synth-specific UI tabs beyond mandatory HOME, ANALYZER, SETUP)
Update .synth-factory/state.json with hardware details and phases.1.status = 'done'.
""",
    schema={
        "type": "object",
        "required": ["cpu_isa", "audio_asics", "native_sample_rate_hz", "has_pcm_rom", "synth_tabs"],
        "properties": {
            "cpu_isa": {"type": "string"},
            "audio_asics": {"type": "array", "items": {"type": "string"}},
            "native_sample_rate_hz": {"type": "integer"},
            "has_pcm_rom": {"type": "boolean"},
            "synth_tabs": {"type": "array", "items": {"type": "string"}},
            "summary": {"type": "string"},
        },
    },
    role="Phase 1: Firmware Researcher",
)
log(
    f"Phase 1 done: ISA={research['cpu_isa']}, ASICs={research['audio_asics']}, "
    f"SR={research['native_sample_rate_hz']}Hz, tabs={research['synth_tabs']}"
)

# --------------------------------------------------------------------------- Phases 2-3 (Silicon) || Phase 4 (Sculta 3D)
phase("Phases 2-3 (Pure Silicon >=10x RT) || Phase 4 (Sculta 3D CAD)")

async def run_silicon_track():
    core = await agent(
        f"""Execute Phase 2 (Pure Silicon Emulation Core) for {synth_name} (`{plugin_slug}`).
Read AGENTS.md, docs/ARCHITECTURE.md, docs/SYSEX_MAP.md, and factory/phases/02_emulation_core.md.

IRON RULE: ZERO modeled substitution. The unmodified firmware in private-os/ MUST execute on the emulated
{research['cpu_isa']} CPU, handle real MIDI/timer interrupts, and drive emulated {research['audio_asics']} silicon.
If PCM ROM is needed (has_pcm_rom={research['has_pcm_rom']}), also implement a CC0 1.0 procedural default ROM.
Write and pass crates/{plugin_slug}-core/tests/silicon_verify.rs proving boot, MIDI audio, and SysEx/CC silicon register + spectral delta.
Update .synth-factory/state.json (phases.2.status = 'done').
""",
        schema={
            "type": "object",
            "required": ["ok", "boot_ms", "baseline_realtime_x", "tests_passed"],
            "properties": {
                "ok": {"type": "boolean"},
                "boot_ms": {"type": "number"},
                "baseline_realtime_x": {"type": "number"},
                "tests_passed": {"type": "integer"},
            },
        },
        role="Phase 2: Pure Silicon Core",
    )
    log(f"Phase 2 done: boot={core['boot_ms']:.1f}ms, baseline={core['baseline_realtime_x']:.1f}x RT")
    if not core["ok"]:
        raise RuntimeError(f"Phase 2 failed: {core}")

    opt = await agent(
        f"""Execute Phase 3 (>= {min_rt}x Realtime Optimization) for {synth_name} (`{plugin_slug}`).
Read AGENTS.md and factory/phases/03_realtime_optimization.md.

Baseline speed: {core['baseline_realtime_x']:.1f}x RT. Target: >= {min_rt}x RT sustained polyphonic playback in --release.
Apply silicon-safe optimizations (hot/cold bus split, safe cycle batching, static LUTs, fast FFT/IFFT, active voice bitmasks, zero audio-loop allocations).
Re-run cargo test -p {plugin_slug}-core --release and confirm zero regression in silicon fidelity.
Update .synth-factory/state.json (phases.3.status = 'done', metrics.realtime_x).
""",
        schema={
            "type": "object",
            "required": ["ok", "realtime_x", "boot_ms"],
            "properties": {
                "ok": {"type": "boolean"},
                "realtime_x": {"type": "number"},
                "boot_ms": {"type": "number"},
            },
        },
        role="Phase 3: Realtime Optimizer",
    )
    log(f"Phase 3 done: speed={opt['realtime_x']:.1f}x RT, boot={opt['boot_ms']:.1f}ms")
    if not opt["ok"] or opt["realtime_x"] < min_rt:
        raise RuntimeError(f"Phase 3 failed to reach {min_rt}x RT: {opt}")
    return opt

async def run_sculta_track():
    tabs_all = ["HOME"] + research["synth_tabs"] + ["ANALYZER", "SETUP"]
    cad = await agent(
        f"""Execute Phase 4 (Sculta 3D CAD & Architectural bg3d.rs) for {synth_name} (`{plugin_slug}`).
Read AGENTS.md, factory/phases/04_sculta_3d_background.md, factory/specs/SCULTA_3D_SPEC.md, and factory/templates/synth.sculta.tmpl.

Device photos / references: {photos_text}
zerosize-ui Skin Theme: {theme}
UI Tabs needing BgView camera presets: {tabs_all}

Steps:
1. Study front, rear, and top device photos + official millimeter dimensions.
2. Author parametric cad/{plugin_slug}.sculta and evaluate strictly via Sculta until WT=ok NM=0 B=0 with zero warnings.
3. Export crates/{plugin_slug}-plugin/assets/{plugin_slug}_cad.glb and cad/{plugin_slug}_blueprint.svg.
4. Render and visually inspect sculta_quad.png and sculta_back.png against the real hardware.
5. Implement crates/{plugin_slug}-plugin/src/bg3d.rs implementing `zerosize_ui::Backdrop` (`prepare`, `step`, `set_page`, `set_pointer`, `repaint_after`, `shape(rect, skin)` using `Skin::linear` for shader-ready ground/line colors, `reset_gl_context()`, `release_callback`, BgView preset for every tab) so `zerosize_ui::faceplate_with(ui, page, &mut [&mut self.bg3d])` drives it automatically.
6. Update .synth-factory/state.json (phases.4.status = 'done', metrics.sculta_watertight = true).
""",
        schema={
            "type": "object",
            "required": ["ok", "watertight", "glb_path", "part_count"],
            "properties": {
                "ok": {"type": "boolean"},
                "watertight": {"type": "boolean"},
                "glb_path": {"type": "string"},
                "part_count": {"type": "integer"},
            },
        },
        role="Phase 4: Sculta 3D CAD",
    )
    log(f"Phase 4 done: watertight={cad['watertight']}, parts={cad['part_count']}, glb={cad['glb_path']}")
    if not cad["ok"] or not cad["watertight"]:
        raise RuntimeError(f"Phase 4 watertight gate failed: {cad}")
    return cad

track_results = await parallel([0, 1], lambda i: run_silicon_track() if i == 0 else run_sculta_track())
silicon_res, sculta_res = track_results[0], track_results[1]

# --------------------------------------------------------------------------- Phase 5: Plugin Shell & Mandatory Pages
phase("Phase 5: Plugin Shell (`zerosize-ui`), BYO OS/ROM & Mandatory Pages (HOME, ANALYZER, SETUP)")
ui_shell = await agent(
    f"""Execute Phase 5 for {synth_name} (`{plugin_slug}`).
Read AGENTS.md, factory/phases/05_plugin_shell_mandatory.md, and ALL specs in factory/specs/.
Build the UI directly on `zerosize-ui` (https://github.com/zerosize-audio/ui) and reuse factory/templates/{{scale.rs,value_entry.rs,analyzer.rs}}.

zerosize-ui Skin Theme: {theme} (Skin::SILVER, Skin::STUDIO, Skin::BLUEPRINT, or validated Skin::from_hex)
Has PCM ROM (CC0 default needed): {research['has_pcm_rom']}
Planned synth-specific tabs: {research['synth_tabs']}

Implement:
1. nih-plug VST3 + CLAP plugin shell depending on `zerosize-ui`, with dedicated worker thread, lock-free stereo audio ring + 16384-frame AnalyzerRing, cubic Hermite resampler, DAW #[persist] patch state, and macOS-safe non-blocking rfd dialogs.
2. Call `zerosize_ui::install(ctx, skin)` once on editor open (embeds Geist + Geist Mono + Skin). Use `zerosize_ui::faceplate_with` / `chrome_with` (`Backdrop`), `zerosize_ui::window::{{apply_zoom, resize_grip}}`, and `zerosize_ui::metrics::{{header_rect, plate_rect, tabbar_rect, content_rect}}`. Never hand-roll duplicate knobs, buttons, capsules, segments, switches, number fields, headers, tab bars, flow nodes, window scalers, or font loaders.
3. BYO OS/ROM onboarding screen, runtime file picker with .zip auto-extraction, and settings persistence.
4. Typed value entry via `zerosize_ui::entry` (built-in on `Knob`; custom controls reuse `zerosize_ui::entry` + `value_entry::{{before_press,read_with_units,parse_midi_note_range}}`) + Alt-click reset to loaded program (`stored`).
5. Mandatory HOME (`patch_stepper`, `Label::title`, `AmountSlider`, `Button::icon(Icon::Dice)`, `Segment`, `Node`/`signal_chain`, 8 `Knob`s), ANALYZER (4096 Hann FFT + 31-band 1/3-OCT + L/R meters + 24-tap LP triggered scope + stereo correlation + LIVE/HOLD), and SETUP pages.
6. Pass headless unit tests for skin contrast, value entry, analyzer FFT/correlation, and plugin engine.
Update .synth-factory/state.json (phases.5.status = 'done').
""",
    schema={
        "type": "object",
        "required": ["ok", "tests_passed"],
        "properties": {
            "ok": {"type": "boolean"},
            "tests_passed": {"type": "integer"},
        },
    },
    role="Phase 5: Plugin Shell & Mandatory UI",
)
log(f"Phase 5 done: tests_passed={ui_shell['tests_passed']}")
if not ui_shell["ok"]:
    raise RuntimeError(f"Phase 5 failed: {ui_shell}")

# --------------------------------------------------------------------------- Phase 6: Synth-Specific Editing Pages
phase("Phase 6: Synth-Specific Editing Pages (`zerosize-ui`)")
ui_synth = await agent(
    f"""Execute Phase 6 for {synth_name} (`{plugin_slug}`).
Read AGENTS.md, docs/SYSEX_MAP.md, and factory/phases/06_synth_specific_ui.md.

Build every synth-specific page ({research['synth_tabs']}) using `zerosize-ui` widgets (`Knob`, `Segment`, `Switch`, `NumberField`, `Button`, `Capsule`, `Pad`, `DotGraph`, `Envelope`, `Waveform`, `SliceRow`, `table_header`/`TableRow`, `Field`, `Label`, `Node`, `signal_chain`, `Bar`, `rule`) covering 100% of docs/SYSEX_MAP.md parameters:
- Wire every control through real OS/silicon SysEx/CC + persist_patch().
- Pass loaded program reference values (`self.reference`) via `.stored(...)` on every `Knob` (and `default` on custom controls) for Alt-click reset and accent edited-arc display.
- Ensure double-click typed value entry works via `zerosize_ui::entry` on every numeric & named list control.
- If has_pcm_rom={research['has_pcm_rom']}, include the ROM Builder tab (CC0 default / external hardware ROM / custom WAV builder).
- Verify cargo test --workspace --release passes with zero warnings.
Update .synth-factory/state.json (phases.6.status = 'done').
""",
    schema={
        "type": "object",
        "required": ["ok", "implemented_tabs", "tests_passed"],
        "properties": {
            "ok": {"type": "boolean"},
            "implemented_tabs": {"type": "array", "items": {"type": "string"}},
            "tests_passed": {"type": "integer"},
        },
    },
    role="Phase 6: Synth-Specific UI",
)
log(f"Phase 6 done: tabs={ui_synth['implemented_tabs']}, tests={ui_synth['tests_passed']}")
if not ui_synth["ok"]:
    raise RuntimeError(f"Phase 6 failed: {ui_synth}")

# --------------------------------------------------------------------------- Phase 7: QA Audit, Retina Screenshots, Bundle & Install
phase("Phase 7: QA Audit, Retina Visual Verification, Bundle & Release")
install_flag = "--install" if install_local else ""
qa = await agent(
    f"""Execute Phase 7 (QA, Retina Screenshots, Bundle & Release) for {synth_name} (`{plugin_slug}`).
Read AGENTS.md and factory/phases/07_qa_bundle_release.md.

Steps:
1. Perform a pure-silicon & `zerosize-ui` audit (confirm zero modeled substitution anywhere, `zerosize-ui` used consistently with zero duplicate hand-rolled core widgets/fonts, and `Skin::contrast` passes).
2. Run factory/scripts/audit_clean_repo.sh (confirm zero copyrighted firmware/ROM/SysEx/PDF tracked or bundled).
3. Adapt factory/templates/screenshots.rs to examples/screenshots.rs, capture Retina OpenGL screenshots of 00_onboarding.png and every live tab (including analyzer.png fed with real silicon audio), and visually inspect every PNG. Fix any visual defects and re-capture.
4. Run factory/scripts/verify_gate.sh {install_flag} (workspace release tests, Sculta strict check, xtask VST3+CLAP bundle, codesign, local install={install_local}).
5. Verify README.md documents legal BYO OS/ROM acquisition and setup.
6. Update .synth-factory/state.json (phases.7.status = 'done', metrics.clean_repo_ok = true).
""",
    schema={
        "type": "object",
        "required": ["ok", "clean_repo", "tests_passed", "screenshots", "bundles"],
        "properties": {
            "ok": {"type": "boolean"},
            "clean_repo": {"type": "boolean"},
            "tests_passed": {"type": "integer"},
            "screenshots": {"type": "array", "items": {"type": "string"}},
            "bundles": {"type": "array", "items": {"type": "string"}},
        },
    },
    role="Phase 7: QA & Release Auditor",
)

summary = {
    "synth_name": synth_name,
    "plugin_slug": plugin_slug,
    "realtime_x": silicon_res["realtime_x"],
    "boot_ms": silicon_res["boot_ms"],
    "sculta_watertight": sculta_res["watertight"],
    "tabs": ["HOME"] + ui_synth["implemented_tabs"] + ["ANALYZER", "SETUP"],
    "tests_passed": qa["tests_passed"],
    "clean_repo": qa["clean_repo"],
    "bundles": qa["bundles"],
    "screenshots": qa["screenshots"],
}
log("Synth Factory complete!")
print(json.dumps(summary, indent=2))
