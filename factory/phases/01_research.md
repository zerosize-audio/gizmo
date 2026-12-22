# Phase 1: Firmware & Hardware Research

## Goal
Produce complete, verified hardware & firmware specifications in `docs/ARCHITECTURE.md` and `docs/SYSEX_MAP.md` before writing emulator code.

## Steps
1. **Binary Forensics on `private-os/`:**
   - Inspect file format: raw ROM image, split even/odd EPROMs (interleave if 16/32-bit bus!), Intel HEX, Motorola S-record, SysEx-packed OS update (unpack 7-bit-to-8-bit MIDI frames), or compressed update container.
   - Compute section entropy, ASCII string table (OS version, copyright, patch/wave names, debug menu strings, error messages), and endianness.
   - Identify CPU ISA and entry/vector table (e.g., Fujitsu FR30, Hitachi SH-2/SH-4, Motorola 68000/68020/68HC11, H8/300H, Z80, PIC/dsPIC, DSP56300, ARM, NEC V50, TMS320).
2. **Hardware Documentation & Service Manual Research:**
   - Research official service manuals, schematics, chip datasheets, and MIDI implementation charts (web search / public docs—never commit vendor PDFs!).
   - Document EVERY chip on the board:
     - Main MCU/CPU clock frequency, bus widths, wait states, interrupt sources & timers.
     - Memory map (Flash/Boot ROM, OS RAM, battery-backed SRAM/NVRAM, PCM/Wave ROM bank switching, MMIO peripheral ranges).
     - Sound generator ASIC(s) & DSP(s): exact chip part numbers, register maps, voice counts, sample rates, envelope/filter/oscillator/FX pipelines, DAC format.
     - UI/I/O peripherals: UART/MIDI RX+TX, LCD controller, front-panel matrix/encoders, floppy/storage/LEDs, watchdogs.
3. **Disassembly & Driver Deduction:**
   - Disassemble reset vector, boot sequence, timer ISRs, MIDI/SysEx RX/TX parser, note-on/note-off voice allocator, and sound-ASIC register writer routines.
   - Verify exact hardware clamping/quirks (e.g., valid wave ID ranges per patch type, bit-packed fields, checksums, SRAM magic headers).
   - Map how the host OS updates sound silicon when a MIDI Note, CC, Program Change, or SysEx parameter edit arrives.
4. **Write Deliverables:**
   - `docs/ARCHITECTURE.md`: CPU ISA, complete memory & MMIO map, IRQ/timer schedule, audio ASIC register specification, boot handshakes, and PCM/Wave ROM layout (including whether an open CC0 default PCM ROM is needed).
   - `docs/SYSEX_MAP.md`: Complete SysEx/MIDI protocol, patch binary structure, every editable parameter (name, byte/bit offset, min/max, signed/bipolar center, display format, default), and proposed **synth-specific UI tabs** (in addition to mandatory `HOME`, `ANALYZER`, `SETUP`).

## Exit Gate
- Both `docs/ARCHITECTURE.md` and `docs/SYSEX_MAP.md` are written and cross-checked against actual disassembled firmware addresses.
- Reset vector, MIDI RX register/IRQ, audio ASIC base address, and native audio sample rate are confirmed.
- `.synth-factory/state.json` updated with `phases.1.status = "done"`.
