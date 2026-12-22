# Gizmo

The Ensoniq Fizmo (1998) as a VST3 and CLAP plugin. Gizmo emulates the hardware: the
MC68340 processor, the 48-voice OTTO48 and the ESP2 effects chip. The instrument's own
operating system runs on it, unmodified.

![Home page](docs/screenshots/home.png)

## Obtaining & Loading Firmware / ROMs

This repository and its plugins contain no Ensoniq software, sounds or documents.

1. **Operating system (needed).** Gizmo runs Fizmo OS 1.10, which Ensoniq published as a
   free update for owners: a zip archive with a MIDI file in it. Use the copy that belongs to
   your instrument.
2. Open the plugin and press **CHOOSE OS FILE**. The zip, the MIDI file and an unpacked
   1 MB image all work. Gizmo checks every block and keeps a copy in its data folder, which
   SETUP shows and opens.
3. **Wave ROM (optional).** The update does not contain the 4 MB sample ROM. Gizmo has
   its own, newly generated and in the public domain (CC0 1.0). It is in tune and has all 58
   waves, but **the factory presets will not sound like a real Fizmo with it**. If you
   have dumped the ROM of your own instrument, load it on the ROM page. You can also
   replace single waves with WAV files there.

## Pages

| Page | |
|---|---|
| HOME | Preset, randomizer with undo, signal chain, eight knobs a DAW can automate (F, I, Z, M, O, mod wheel, pressure, volume) |
| PRESETS | All 64 presets, yours in place of the factory's once saved |
| WAVE, FILTER, ENV, MOD, MIX | Every parameter of the four sounds' two oscillators |
| FX, ARP | Insert effect, reverb, arpeggiator |
| PANEL | The instrument's display, lamps, 34 buttons and MIDI menu |
| ANALYZER | Spectrum, levels, oscilloscope |
| ROM, SETUP | Waves, files, SysEx import and export, window size |

Double-click a value to type it. Alt-click returns to the preset's value.

![Panel page](docs/screenshots/panel.png)

## Building

Rust 1.94 or newer. On Linux also:

```bash
sudo apt install libgl-dev libx11-xcb-dev libxcb-icccm4-dev libxcb-dri2-0-dev libxkbcommon-x11-dev libxcursor-dev libwayland-dev
```

```bash
cargo xtask bundle gizmo-plugin --release
```

The plugins appear in `target/bundled`.

Tests that need the operating system are skipped unless they find it:

```bash
SYNTH_FW_PATH=/path/to/os.zip cargo test --workspace --release
```

## State of things

- Developed and tested on Linux without a DAW or a display: headless host, editor and
  engine tests. macOS and Windows have not been built.
- Not compared with a real Fizmo. [ARCHITECTURE.md](docs/ARCHITECTURE.md) lists what is
  inferred.
- Real-time speed is about 10 times on one core of a 2.1 GHz Xeon with all 48 voices.

## Licence

The source is MIT. The built-in waves are CC0 1.0. `vendor/` keeps its own licences. The
VST3 bindings that nih-plug uses are GPL-3.0, so a VST3 binary you pass on is too.

Ensoniq and Fizmo are trademarks of their owners, who have no part in this project.
