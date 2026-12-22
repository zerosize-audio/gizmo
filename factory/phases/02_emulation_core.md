# Phase 2: Pure Silicon Emulation Core

## Iron Rule Reminder
**ZERO modeled substitution.** The unmodified manufacturer firmware MUST execute on the emulated CPU, service its real timer/MIDI interrupts, write real MMIO registers, and drive the emulated sound ASIC(s).

## Goal
Boot the real firmware cleanly on emulated silicon, respond to MIDI Note On/Off, Program Change, CC, and SysEx edits, and render genuine stereo audio from the emulated sound ASICs.

## Steps
1. **CPU Core (`crates/<slug>-core/src/cpu.rs`):**
   - Implement the exact ISA instructions, condition flags, addressing modes, exception/interrupt stacking, and cycle accounting required by the firmware.
   - Add an unimplemented-opcode panic/trace trap during bring-up so every opcode executed by the real OS is implemented accurately (never silently skipped!).
2. **Bus, Memory & Peripherals (`bus.rs`):**
   - Implement exact memory map (ROM, RAM, SRAM, wave ROM, MMIO).
   - Stub only non-audio physical peripherals (LCD busy flag, watchdog, floppy/card detect, panel key scan idle state) accurately enough for the OS main loop to enter normal playable state cleanly.
   - Implement real MIDI UART RX/TX FIFO + interrupt generation + timer IRQs at hardware clock ratios.
3. **Audio Silicon ASIC(s) & Hardware FX (`asic_*.rs`, `fx.rs`):**
   - Implement every sound-generating chip from `docs/ARCHITECTURE.md` at its true register interface, sample rate, bit precision, envelope/LFO/filter/modulation/panning/ring-mod/effect architecture.
   - If the hardware uses a PCM/Wave mask ROM and no user ROM is supplied, implement a clean CC0 1.0 procedural PCM ROM generator (`cc0_rom.rs`) conforming to the hardware's exact wave-table header & sample encoding so the emulated ASIC reads real ROM data without any copyrighted bytes!
4. **Boot-to-Audio Proof & Silicon Verification Tests (`tests/silicon_verify.rs`):**
   Write automated integration tests (skipped gracefully when `SYNTH_FW_PATH` / `private-os/` is absent in CI, mandatory locally):
   - **Boot test:** Firmware boots to idle/ready state in bounded emulated time (no infinite loops, no unimplemented opcodes).
   - **Audio test:** Send MIDI Note On (`C4`, vel `108`) → verify non-zero stereo audio RMS & expected fundamental/harmonic content from the emulated ASIC.
   - **SysEx / Control Silicon Proof:** Send parameter SysEx & live CCs (e.g., filter cutoff, resonance, wave/oscillator change, pan, FX) → assert BOTH that the emulated audio ASIC registers changed AND that the rendered audio spectrum/waveform audibly changed!
   - **Multi-patch demo render:** Render a short WAV demo across multiple factory/bank patches into a gitignored temp folder and verify zero NaN/Inf/clipping explosions.

## Exit Gate
- `cargo test -p <slug>-core --release` passes all silicon verification tests with real firmware.
- Zero modeled/bypass audio paths exist anywhere in the codebase.
- `.synth-factory/state.json` updated with `phases.2.status = "done"` and `boot_ms`.
