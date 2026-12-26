# Gizmo

![The HOME page](docs/screenshots/home.png)

An Ensoniq Fizmo as a VST3 and CLAP plugin, and an Audio Unit on macOS. It emulates the hardware (the MC68340 processor, the 48-voice OTTO48 and the ESP2 effects chip) closely enough that Ensoniq's own OS boots inside it and makes the sound. The plugin ships none of Ensoniq's code: you give it the OS update, and it runs that.

It also comes with a wave ROM of its own, because the update doesn't contain the original one. That matters for the sound, see [The wave ROM](#the-wave-rom).

Watch the demo videos on YouTube to hear it. Every sound in them is Gizmo:

- **[Tokyo](https://www.youtube.com/watch?v=_cN8Sx85FIs)**, a slow cinematic piece with a flight over the city
- **[Patch demo](https://www.youtube.com/watch?v=MeA5PRxh-7A)**, a few patches played while the controls move

## Download

The [releases](https://github.com/zerosize-audio/gizmo/releases) have a zip for macOS (Intel and Apple Silicon), Windows and Linux, each with an `INSTALL.txt`. All have the VST3 and the CLAP; the one for macOS also has an Audio Unit (`Gizmo.component`) for Logic Pro and GarageBand.

The plugins aren't signed by Apple or Microsoft. macOS blocks them until you run the command in `INSTALL.txt`.

## Get the OS

Gizmo runs Fizmo OS 1.10, which Ensoniq published as a free update for owners: a zip with a MIDI file in it. The synthbin archive has a copy.

1. Download [Ensoniq FIZMO OS v1.10 flash update.zip](https://dbwbp.com/synthbin/Ensoniq%20FIZMO%20OS%20v1.10%20flash%20update.zip) (457 KB). If the link stops working, look for that name in the [archive's list](https://dbwbp.com/synthbin/).
2. Open the plugin and click **CHOOSE OS FILE**.
3. Pick the zip. Don't unzip it, though the MIDI file inside and an unpacked 1 MB image work too.

Gizmo checks every block of the file and keeps a copy in its data folder, so new instances find it. SETUP shows that folder and opens it. The OS boots from scratch each time, in about a tenth of a second.

## The wave ROM

The Fizmo plays its sounds from a 4 MB sample ROM that never appeared in an update. Gizmo has a newly generated one in its place, without any of Ensoniq's recordings. It is in tune, has all 58 waves and imitates each original: its colour, its motion, its chirps, steps and rhythms. Compared with recordings of all 58, the waveform of 53 matches by 98% or more; three rhythm waves and the noise in the drums are further off. **The factory presets come close to a real Fizmo with it, but aren't the same.** Against notes sampled from a real one in five presets it scores 97.8%, where 100% is as close as two takes of the same note are to each other.

The ROM page is where you change that:

- **CHOOSE TABLES** takes a zip of the Fizmo's waves as wavetables for Vital and puts them back where the ROM had them, 54 of the 58. [Nilamox](https://nilamox.com/mancave21/wavetables-and-transwaves-and-geoblend-oh-my/) offers such a set. It isn't part of Gizmo, and its page states no licence. Don't unzip it.
- **CHOOSE ZIP** gets closest without the hardware, with a zip that you [build from recordings](#build-the-closest-rom-yourself).
- **CHOOSE DUMP** loads the ROM of your own instrument, if you have dumped it.
- **CHOOSE WAV** replaces a single wave. A WAV with cycles of 2048 samples becomes a transwave; anything else is laid out the way the original wave was.
- **EXPORT ZIP** saves the ROM you are playing now, whichever it is, as a zip with a WAV for every wave and drum. Change any of them in a wavetable or audio editor, zip the folder again and load it with **CHOOSE ZIP**. Waves you didn't touch come back exactly as they were; a changed one is refitted to all the keys. The README.txt inside has the details. A zip made from a dump or from wavetables has their sounds in it, so keep that one to yourself.

Pick what to use at the top of the page and click **LOAD ROM**, which restarts the instrument with it.

### Build the closest ROM yourself

deepsonic.ch has recordings of all 58 waves, made on a real Fizmo. [`scripts/rom_from_recordings.py`](scripts/rom_from_recordings.py) works out from them which words the ROM must have held. With the result, every wave matches the recordings by 98% or more, 99.9% on average, and the presets above score 98.8%. You need Python 3.9 or newer, [numpy](https://numpy.org/install/) and [ffmpeg](https://ffmpeg.org/download.html), but not the source code of Gizmo.

1. Download the [recordings](https://www.deepsonic.ch/deep/audio_samples/ensoniq_fizmo_-_samples_-_all_waves.zip) (62 MB) and the [script](https://github.com/zerosize-audio/gizmo/raw/main/scripts/rom_from_recordings.py). Leave the recordings zipped.
2. On Gizmo's ROM page, load the built-in ROM and click **EXPORT ZIP**. Save it as `gizmo-export.zip` next to the other two.
3. Install numpy, if you don't have it:

   ```bash
   python3 -m pip install numpy
   ```

   If that says the environment is externally managed, make one of your own with `python3 -m venv env`, and use `env/bin/python` for `python3` here and below.

4. Run the script in that folder. It takes about six minutes on four cores:

   ```bash
   python3 rom_from_recordings.py ensoniq_fizmo_-_samples_-_all_waves.zip gizmo-export.zip fizmo-rom.zip
   ```

5. Load `fizmo-rom.zip` with **CHOOSE ZIP** and click **LOAD ROM**.

The recordings are all of middle C. For the zones of other keys, Gizmo refits what they show, except VOWELS, whose other zones stay generated. Partials above 19 kHz stay those of the built-in ROM. SAWTOOTH, SQUARE WAVE and 1K TEST SINE stay too, as they already match by 99%.

`fizmo-rom.zip` holds sounds of the instrument, so keep it to yourself. The recordings aren't part of Gizmo, and they come without a licence.

## The editor

HOME has the preset, a RANDOM button that rolls a new patch from the current one (with an amount, a scope and an undo), and eight knobs: F, I, Z, M, O, mod wheel, pressure and volume. All eight are host parameters you can automate.

WAVE, FILTER, ENV, MOD and MIX edit both oscillators of all four sounds, FX the insert effect and the reverb, ARP the arpeggiator. Double-click a value to type it, Alt-click to go back to the preset's.

![The ENV page](docs/screenshots/env.png)

PANEL is the instrument's front panel: its display, its lamps, all 34 buttons and its MIDI menu, for when you'd rather work the way the hardware does.

![The PANEL page](docs/screenshots/panel.png)

ANALYZER shows the spectrum, levels and waveform of what the plugin puts out.

![The ANALYZER page](docs/screenshots/analyzer.png)

Behind the pages a dim 3D model of the Fizmo turns to frame the controls each page is about. SETUP → 3D BACKGROUND turns it off, and then the plugin holds no 3D resources at all. The model is written in [Sculta](https://github.com/wrong-nebula/sculta), with the controls placed from photos of a real one.

SETUP → DAC EMULATION adds the converter at the Fizmo's output: a slight ripple in its filter, and its noise and distortion 90 to 100 dB down. It is off at first, and the difference is subtle. The chip is an AKM; [what is known about it](docs/ARCHITECTURE.md#output-converter-dacrs) and what isn't is written down.

## Audio input

The vocoder presets need audio coming in, and Gizmo has a stereo sidechain input for that. To send the input through the other insert effects as well, set **LINE INPUT** on the PANEL page to on.

## Presets and projects

![The PRESETS page](docs/screenshots/presets.png)

- PRESETS lists the presets of a bank. **FIZMO 1** and **FIZMO 2** are the instrument's own 64, with yours in place of the factory's once you save over one.
- **IMPORT .SYX** adds banks from files, several at a time if you like. Each file becomes a bank of its own, named after it, and never replaces one you have. It takes single presets, several in one file, and **a whole bank as a Fizmo sends it** when `bAn1` or `bAn2` is chosen for MIDI DUMP. Such a bank holds only the places you saved to, so the factory presets in between are left out. A file with a single preset goes to the bank SINGLES and plays at once.
- **MANAGE** opens, renames, moves, exports and removes banks. Your own banks are deleted for good, the instrument's banks can be put back. The arrows on HOME go through all banks in your order.
- **SAVE TO BANK** keeps the current sound with your edits, under a name you choose. It goes to the end of one of your banks, into a new one, or in place of the preset it was made from.
- **EXPORT .SYX** writes the current preset with your edits as a SysEx file, or a whole bank under MANAGE.
- Your DAW project keeps the preset, also one from an imported bank, and every value you edited. Removing the bank doesn't change the project.
- **SAVE** on the PANEL page, pressed twice, stores the preset the way the hardware does. It goes into the data folder, so every project sees it.

## Good to know

- The filter has been checked against notes sampled from a real Fizmo in five factory presets. It is close, but not the same. A few things are worked out from what the OS does, such as the CPU clock. [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) says how sure each part is.
- It has been developed and tested on Linux without a DAW: the engine, the editor and a host all run in tests. The macOS and Windows builds pass the automatic tests and load, but nobody has played them yet, so bug reports are welcome.
- The emulator has to run faster than real time. With all 48 voices and effects it does so about 10 times over on one core of a 2.1 GHz Xeon.
- Latency is about 12 ms, or the host's buffer plus 3 ms if that is more. The plugin reports it to the host.
- A program change keeps the OS busy for about a third of a second, so leave a gap before the next note.
- The plugin makes no network requests.

## Building

You need Rust 1.94 or newer.

```sh
cargo xtask bundle gizmo-plugin --release    # target/bundled/Gizmo.{vst3,clap}, plus .component on macOS
```

On Linux you also need the usual X11 and OpenGL headers:

```sh
sudo apt install libgl-dev libx11-xcb-dev libxcb-icccm4-dev libxcb-dri2-0-dev libxkbcommon-x11-dev libxcursor-dev libwayland-dev
```

Then copy the plugins to your plugin folders, `~/.vst3` and `~/.clap` on Linux. On macOS, `bundle-universal` builds for both kinds of Mac.

To release, set the version in `Cargo.toml` and push notes for it in `docs/releases` to `main`. GitHub then builds all three systems, tags the commit and publishes the release.

The tests that need the OS are skipped unless they find it:

```sh
SYNTH_FW_PATH=/path/to/os.zip cargo test --workspace --release
```

[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) covers the emulation and the plugin's internals, [docs/SYSEX_MAP.md](docs/SYSEX_MAP.md) the parameters. `cargo xtask cad` rebuilds the 3D model and needs Sculta.

## License and credits

The source is [MIT](LICENSE). `vendor/` keeps its own licenses. The VST3 bindings that nih-plug uses are GPL-3.0 and end up in every format, so the built plugins are under the GPL-3.0 as a whole.

The built-in waves are generated and hold no Ensoniq recordings. They imitate the originals, with settings fitted to wavetables and recordings of the Fizmo's sounds. The license covers the code and settings here, and claims and grants no rights in Ensoniq's material.

Plugin framework: [nih-plug](https://github.com/robbert-vdh/nih-plug). Interface: [zerosize-ui](https://github.com/zerosize-audio/ui). Audio Unit: [clap-wrapper](https://github.com/free-audio/clap-wrapper), with Apple's AudioUnitSDK.

This is an independent project, not affiliated with or endorsed by Ensoniq or its successors. Ensoniq and Fizmo are trademarks of their owners. Please don't redistribute the OS with this plugin.
