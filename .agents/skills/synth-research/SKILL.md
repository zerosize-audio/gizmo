---
name: synth-research
description: >-
  Phase 1 of the Synth Emulator Software Factory. Use to reverse-engineer
  quarantined synthesizer firmware, research service manuals and chip datasheets,
  disassemble boot/MIDI/ASIC routines, and write docs/ARCHITECTURE.md and
  docs/SYSEX_MAP.md.
---

# Synth Research Skill (Phase 1)

Follow [`factory/phases/01_research.md`](../../../factory/phases/01_research.md) and [`factory/specs/BYO_ROM_POLICY.md`](../../../factory/specs/BYO_ROM_POLICY.md).

## Checklist
1. Inspect binary containers in `private-os/` (never copy firmware or PDFs into tracked paths).
2. Identify CPU ISA, vector table, memory map, MMIO registers, audio ASIC(s), native sample rate, and PCM/Wave ROM structure.
3. Disassemble reset vector, timer/MIDI ISRs, voice allocator, and audio ASIC writers.
4. Write address-verified `docs/ARCHITECTURE.md` and `docs/SYSEX_MAP.md` (with every parameter's byte/bit offset, range, display format, and recommended synth-specific UI tabs).
5. Update `.synth-factory/state.json` (`hardware` + `phases.1.status = "done"`).
