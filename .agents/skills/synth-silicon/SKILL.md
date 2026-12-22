---
name: synth-silicon
description: >-
  Phases 2-3 of the Synth Emulator Software Factory. Use to implement pure-silicon
  CPU, bus, peripheral, and audio ASIC emulation for unmodified synthesizer firmware
  (zero modeled substitution) and optimize it until >= 10x realtime.
---

# Pure Silicon Emulation Skill (Phases 2–3)

Follow [`AGENTS.md`](../../../AGENTS.md), [`factory/phases/02_emulation_core.md`](../../../factory/phases/02_emulation_core.md), and [`factory/phases/03_realtime_optimization.md`](../../../factory/phases/03_realtime_optimization.md).

## Iron Rule
**Zero modeled substitution.** The unmodified firmware MUST execute on the emulated CPU, service real interrupts, and write real MMIO registers to the emulated audio silicon.

## Checklist
1. Implement CPU ISA, memory/MMIO bus, UART MIDI + timer IRQs, real sound ASIC(s), and optional CC0 1.0 procedural PCM ROM (`cc0_rom.rs`).
2. Pass `tests/silicon_verify.rs` proving firmware boot, MIDI note audio output, and SysEx/CC silicon register + spectral delta.
3. Optimize hot paths (hot/cold bus split, safe cycle batching, static LUTs, fast FFT/IFFT, active voice bitmasks, zero audio-loop allocations) until `--release` polyphonic benchmark hits **`>= 10.0× realtime`**.
4. Update `.synth-factory/state.json` (`phases.2`, `phases.3`, `metrics.boot_ms`, `metrics.realtime_x`).
