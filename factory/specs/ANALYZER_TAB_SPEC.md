# Live `ANALYZER` Tab Specification

Reference implementation: [`factory/templates/analyzer.rs`](../templates/analyzer.rs) (built directly on **`zerosize-ui`** so it adapts automatically to `Skin::STUDIO`, `Skin::BLUEPRINT`, `Skin::SILVER`, or any custom `Skin::from_hex`).

Every plugin produced by the Synth Factory MUST include a live **`ANALYZER`** tab (placed right after `FX` and before `ROM`/`SETUP`) driven by a lock-free stereo audio ring tapped directly from `process()`.

## 1. Lock-Free Audio Tap (`AnalyzerRing`)
- Power-of-two capacity: **`16,384` stereo frames** (`~341 ms` at 48 kHz; covers 4096-pt FFT, 200 ms RMS/correlation, and 2400-sample scope trigger lookback).
- Audio thread pushes `(out_l, out_r)` via `AtomicU32::store(f32::to_bits(), Relaxed)` + `write_pos.store(wp + 1, Release)` — **zero locks, zero allocations**.
- Stores host sample rate (`sample_rate_hz: AtomicU32`) in `initialize()`.
- UI thread snapshots latest `16,384` frames chronologically via `Acquire` load into pre-allocated scratch buffers.

## 2. Signal Processing Parameters (Exact Parity)
- **FFT Spectrum (`FFT` mode):**
  - `4096`-point radix-2 Hann-windowed real FFT on the latest 4096 samples.
  - `220` log-spaced display points across `20 Hz .. 20 kHz`.
  - Power averaged over `±1/7` octave around each display point (linear bin interpolation when narrower than 1 FFT bin).
  - `+3 dB/octave` pink-tilt (`3.0 * log2(f / 1000.0)`) so musical spectra read flat.
  - `7`-tap edge-padded moving average across the 220 display points.
  - Display range: **`-84 dB` to `-6 dB`**.
  - Ballistics: rising `+65%` toward new value per frame, falling `-18%`; peak-hold decays `-0.35 dB/frame`.
- **1/3-Octave Spectrum (`1/3-OCT` mode):**
  - 31 ISO center frequencies (`20 Hz .. 20 kHz`), `±1/6`-octave power average, same `+3 dB/oct` tilt & ballistics, crisp architectural bars with `skin.accent` peak-hold caps.
- **Dominant Frequency Marker:**
  - Strongest display point in `40 Hz .. 12 kHz` when `> -72 dB` (`DB_BOT + 12`): vertical dashed hairline + `skin.accent` label (`440 HZ` / `2.0K`).
- **Stereo L / R Level Meters:**
  - Computed over latest `800` samples (`±400`) per channel.
  - RMS: instant attack, `12%/frame` release.
  - Peak dot: instant attack, `-0.4 dB/frame` decay; turns `skin.accent` above **`-6 dB`**.
  - Nonlinear scale: `t = ((db.clamp(-60.0, 0.0) + 60.0) / 60.0).powf(1.6)` with tick marks at `-60, -40, -24, -12, -6, 0`.
  - Subtitle RMS: `200 ms` window smoothed `0.9 / 0.1`.
- **Stereo Phase Correlation:**
  - Pearson correlation over `200 ms` window, smoothed `0.92 / 0.08`, displayed as `-1 .. 0 .. +1` bar (turns `skin.accent` when `< 0.0`) + numeric `CORR +0.93`.
- **Triggered Oscilloscope:**
  - `640` samples (`13.3 ms` at 48 kHz / `14.5 ms` at 44.1 kHz) across width.
  - Trigger: rising or falling (`TRIG RISE / FALL` `Segment`) zero crossing nearest center of lookback window, found on a **24-tap boxcar low-passed copy** of the signal to eliminate trace jitter.
  - Trace smoothing: **9-tap moving average**.
  - Auto-ranging amplitude scale: floor `0.25`, decays `3%/frame` (`max(amp, prev * 0.97)`).
  - Horizontal center datum line + `skin.accent` trigger dot at exact trigger X position.

## 3. `zerosize-ui` Controls & Repaint Behavior
- Top row uses `zerosize_ui` widgets directly:
  - `Segment` for `1/3-OCT` / `FFT`
  - `Segment` with `.caption("IN")` for `L+R` / `L` / `R`
  - `Readout::new("SR", &sr_txt)`
  - `Button::new("RESET PEAKS")`
  - `Capsule::new(&mut live, if live { "LIVE" } else { "HOLD" })`
- Plot chrome & typography use `Skin::current(ui.ctx())`, `Label`, `rule`, `Type`, and `paint_tracked`.
- While `Page::Analyzer` is active and `!frozen`, request repaint every **`16 ms`** (~60 fps) so traces animate smoothly even without mouse movement.
