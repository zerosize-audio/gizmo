# Phase 3: ≥ 10× Realtime Performance Optimization

## Goal
Profile and optimize the pure-silicon emulator until sustained polyphonic playback + live MIDI/SysEx runs at **≥ 10.0× realtime** in `--release` (target `15–25× RT` for comfortable DAW headroom), **without sacrificing silicon accuracy**.

## Steps
1. **Baseline Benchmark:**
   - Add a reproducible release benchmark (e.g. `cargo run --release -p <slug>-core -- --bench`) that boots the firmware, plays a multi-note polyphonic chord + modulation + FX for 4+ seconds of emulated audio, and prints:
     - `boot_ms`
     - `realtime_x` (`emulated_audio_seconds / wall_seconds`)
     - `active_voices`, `peak_l`, `peak_r`, and deterministic audio hash / RMS checksum.
   - Record baseline metrics before optimizing.
2. **High-Leverage Silicon-Safe Optimizations (iterate until `realtime_x >= 10.0`):**
   - **Hot / Cold Bus Split:** Inline fast RAM/ROM reads & writes (`#[inline(always)]`) and outline rare MMIO peripheral paths (`#[cold] #[inline(never)]`) to shrink I-cache footprint.
   - **Safe Cycle Batching:** Compute `max_safe_batch_cycles()` until the next timer IRQ, MIDI event, or audio sample boundary so the CPU runs tight inner blocks without per-cycle peripheral polling.
   - **CPU Dispatch Tuning:** Outline cold/rare opcodes (`#[cold] #[inline(never)]`), keep ALU/branch/load/store hot, eliminate bounds checks via power-of-two masks where hardware mirrors memory.
   - **Audio ASIC Fast Math:**
     - Replace inner-loop `powf`/`exp`/`sin`/`cos` with precomputed static LUTs (`OnceLock` / `const`) matching exact hardware curve precision.
     - Use real-packed radix-2 FFT/IFFT where applicable (e.g., additive synthesis ASICs).
     - Track active-voice / active-EQ-band bitmasks so silent voices/flat bands cost zero cycles.
     - Hoist per-block / per-register filter coefficients out of per-sample loops; dispatch on register index changes rather than recomputing every sample.
   - **Zero Allocations:** Verify zero `Vec`/`Box` allocations inside the audio sample loop.
3. **Regression & Fidelity Guard:**
   - Re-run all `tests/silicon_verify.rs` tests after every optimization pass.
   - Assert RMS / spectral / register parity against the pre-optimization baseline so no optimization ever degrades audio fidelity.

## Exit Gate
- Sustained polyphonic release benchmark achieves **`>= 10.0× realtime`** (logged in `.synth-factory/state.json`).
- All silicon verification tests pass with zero warnings.
- `.synth-factory/state.json` updated with `phases.3.status = "done"` and `metrics.realtime_x`.
