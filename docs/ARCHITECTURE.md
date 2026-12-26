# Architecture

Gizmo runs the unmodified Ensoniq Fizmo OS 1.10 on an emulated mainboard. No part
of the synthesizer is modelled: envelopes, modulation, voice allocation, the
arpeggiator and the effect microcode are the firmware's own.

```text
host MIDI, knobs, buttons ──► MC68340 ──registers──► OTTO48 ──15 mix words──► ESP2 ──► 44.1 kHz stereo
                              (CPU32)                48 voices                 effects
                                 │                      │                         │
                       flash 1 MB, RAM 256 KB     wave ROM 4 MB            DRAM 64K words
```

The Fizmo has no analogue oscillators or filters. All sound starts as samples in the
wave ROM.

## How sure each part is

| Item | Source |
|---|---|
| CPU32 instruction set, MC68340 timer, UARTs, DMA | Motorola's public manuals; the firmware's use of them |
| ESP2 | Ensoniq's ESP2 programmer's and hardware specification |
| OTTO48 registers | Read out of the OS driver; what matches the ES5506 follows its specification |
| Memory map, panel protocol, presets | Disassembly, then checked by running the OS |
| **CPU clock 16 MHz** | Inferred: the 1 ms timer is loaded with 8000 counts of clock/2 |
| **Bus timing, 3 clocks per 16-bit access** | Assumed: the MC68340's normal cycle without wait states. The sector that would settle it is missing, and recorded notes do not tell this speed from slower ones |
| **OTTO48 resonant filter mode** | Low-pass, band-pass and bypass are named by the OS; two resonant pairs in series agree best with real notes (both below) |
| **Level of the mix busses** | Measured: the noise floor of recorded notes |
| **Output converter** | An AKM codec by its marking; its filter was measured in recordings. The rest of its figures come from the datasheet, the order of its distortion is assumed ([below](#output-converter-dacrs)) |
| **Boot sector** | Missing from the update; replaced by our own code, below |

No service manual, schematic or wave ROM dump was found; a set of wavetables was, see
[Wave ROM](#wave-rom-wave_romrs).

## Compared with a real Fizmo

The best reference is SKYLIFE's free
[sample package](https://samplerobot.com/blogs/news/ensoniq-fizmo-sampling): single notes of a
real Fizmo with known keys and velocities. It may be used freely but not shared, so none of it
is here. The package renames the patches; these five were matched to factory presets by sound:

| In the package | Factory preset | Velocities | With the wavetables | Built-in wave ROM |
|---|---|---:|---:|---:|
| Iceland | 60 CozmicPad | 127 | **94%** | **93%** |
| Rotorscope | 57 Organs | 100, 127 | **100%** | **100%** |
| Falling Gong | 34 AtomicSplashDown | 127 | **96%** | **98%** |
| Solid Motion | 46 NorthHunting Pad | 20, 88, 127 | **96 to 98%** | **96 to 97%** |
| Future Pipes | 56 Jim's Interupt | 20, 88, 127 | **98 to 100%** | **98 to 100%** |
| **All** | | | **98.1%** | **97.8%** |

100% means that a recorded note differs from the emulator as much as two takes of the same note
on the emulator differ from each other, and 0% that it is as far away as another preset is. The
Fizmo's modulation has random parts, so no two takes are the same. The difference is taken
between pictures of 49 bands over the first 4.4 seconds, from four takes each of five keys
from C1 to C5 (middle C is C3). The presets are used as stored, with FIZMO where it stood when
the notes were recorded.

Before measuring, each recording is placed by its own onset. The notes start 0.33 to 0.38
seconds into the files, so a fixed offset made fast attacks look wrong.

The stereo width of the same five, as side against middle in dB (median of the five keys at
velocity 127):

| Preset | Real Fizmo | With the wavetables | Built-in wave ROM |
|---|---:|---:|---:|
| 60 CozmicPad | -3.9 | -4.0 | -4.0 |
| 57 Organs | -9.0 | -9.0 | -9.0 |
| 34 AtomicSplashDown | -2.1 | -2.2 | -2.1 |
| 46 NorthHunting Pad | -6.2 | -5.5 | -5.5 |
| 56 Jim's Interupt | -1.4 | -1.2 | -1.2 |

What is left with the wavetables:

- The top zone of VOWELS, used from B4 up, is a sample of its own that the set does not have. The
  first frames of the others, moved to C5, stand in for it and match for two seconds.
  CozmicPad is least alike there.
- Where two oscillators share a partial, it beats over seconds. When it is strong depends on
  tiny differences between the starts of the two, so on the exact speed of the CPU.
  Trying 96 speeds improved the notes it was tuned on, and did nothing for eight others. The
  recordings cannot settle this. The emulator scored against itself at six other speeds gets
  98.2 to 99.3%, so that is the most to expect from any emulator while the speed is unknown.

There is also the second half of the "various patches" clip on Vintage Synth Explorer (mono,
64 kbit/s), an arpeggio at tempo 140 with G1, A#1 and C2 held. Its preset and settings are
unknown. The arpeggio, its 0.107 s steps and the 6.9 s sweep agree with presets 41 and 43 but
the tone of neither does, and this filter is further from it than the simpler ones were.

`crates/gizmo-core/examples/perform.rs` plays a list of timed notes, buttons, knobs and edits,
for more comparisons like this.

## Memory map

| Address | Device |
|---|---|
| `0x00000000` | Flash, 1 MB. OS from `0x4000`; `0xC0000` up holds the user's presets, sounds and settings |
| `0x00400000` | OTTO48 |
| `0x00800000` | ESP2 host window, 32 bytes |
| `0x00F00000` | MC68340 modules (MBAR): SIM `+0x000`, timer 1 `+0x600`, UARTs `+0x700`, DMA `+0x780` |
| `0x0BE00000` | RAM, 256 KB. The stack starts at `0x0BE30000` |

Accesses elsewhere are recorded as strays; a normal run has none.

## Time

The CPU, UARTs, timer and DMA share a cycle counter; interrupts are raised at the exact
cycle they are due. Audio is rendered lazily: sample periods collect until the CPU
touches an audio chip, a voice is about to interrupt, or the block ends, so the order of
events is the same as in lockstep. The OS's idle loop is recognised and skipped.

UART channel A is MIDI at 31250 baud, channel B the front panel. Host MIDI goes in at the
wire's speed. A program change keeps the OS busy for about 0.36 s.

## OTTO48 (`otto48.rs`)

Register 0x7C selects the voice for these 32-bit registers:

| Offset | Register | | Offset | Register |
|---|---|---|---|---|
| 0x00 | Control | | 0x24, 0x28 | K1, K1 ramp |
| 0x04 | Frequency | | 0x2C | Loop start |
| 0x08, 0x0C | Left volume, ramp | | 0x30, 0x34 | Loop end, fraction |
| 0x10, 0x14 | Right volume, ramp | | 0x38, 0x3C | Position, fraction |
| 0x18 | Ramp count | | 0x40 to 0x54 | Filter state; 0x48 is resonance in RES mode |
| 0x1C, 0x20 | K2, K2 ramp | | 0x6C | Voices - 1 |
| 0x70 | Mode | | 0x78 | Interrupt vector |

Control bits: 0-1 stop, 2 ignore loop end, 3-4 loop mode, 5 interrupt enable, 6 direction,
7 interrupt, 8-9 filter type, 10 resonance, 12-15 output bus, 16 records to waveform
memory, 19 start strobe. Address bits 28-29 choose the wave ROM (2) or expansion (1).

The OS names the filter types itself. Parameter 30, Mode, points to a list of names at
`0x74CCE`, and the table at `0x1F694` turns the same number into control bits:

| Mode | Bits 10, 9, 8 | Name in the OS |
|---:|---|---|
| 0 | 0 0 0 | 2PoleLP/2PoleHP |
| 1 | 0 0 1 | 3PoleLP/1PoleHP |
| 2 | 0 1 0 | 2PoleLP/2PoleLP |
| 3 | 0 1 1 | 3PoleLP/1PoleLP |
| 4 | 1 1 0 | Resonant2LP/2LP |
| 5 | 1 1 1 | Resonant2BP/2BP |
| 6 | 1 0 1 | FilterBypass |

Parts of names 1 to 3 are stored as text tokens and are filled in here from the control bits.
In modes 4 and 5 the poles work as two resonant pairs in series, the first on K1 and the second
on K2, both giving their low-pass or both their band-pass output. They need four states, which
leaves register 0x48, the state of a high-pass fourth pole, free to hold the resonance. The OS
takes K2 from its low-pass table there. Both pairs use the register's damping and its input
gain; the real notes above can't show whether the gain counts once or twice.

A Transwave is a chain of single-cycle frames. The OS moves the loop registers when a voice
interrupts at the end of a frame; the chip carries on at the loop start meanwhile.

## ESP2 (`esp2.rs`, `esp2/trace.rs`)

192 microinstructions fit into a sample period. Memory at `0xC00000` is the window
through which the OTTO48's mix arrives; `0x600000` is the 64K-word delay DRAM. Serial port
0 is the audio input (vocoder presets), port 1 the main output.

Loading an effect takes the OS about 0.4 s. When it is done, it copies the settings it loaded
back over the requested ones, so a preset chosen in the meantime keeps the previous effect for
good. `Machine::takes_effects` reads the OS's own flags for this. `Machine::boot` waits for
them, and the plugin chooses a preset once more if it came too early. A program change from
the host goes to the OS as it is.

Straight runs of microcode are compiled to batches of simple operations. The interpreter
stays as the reference: random programs must leave both in the same state.

## Output converter (`dac.rs`)

SETUP → DAC EMULATION, off by default, puts the instrument's converter behind the ESP2. Without
it the plugin gives out the ESP2's own samples.

What is known about the part:

- **Seen:** the [photograph of the main board](https://www.deepsonic.ch/deep/htm/ensoniq_fizmo.php)
  has one converter chip, between the op-amp of the audio input and that of the outputs, so it does
  both directions. The first line of its marking reads AKM. The part number cannot be read.
- **Published:** Ensoniq's brochure gives 20 bits, 100 dB of dynamic range, 97 dB of signal to noise
  and 2 Hz to 20 kHz.
- **Inferred:** AKM had two 20-bit stereo codecs with 100 dB then, the
  [AK4520A](https://home.agh.edu.pl/~jamro/xsv/org/audio.pdf) and the
  [AK4522](https://datasheetq.com/pdf-view/AKD4522-AKM.pdf). It is not settled which one it is, but
  their datasheets give the same figures for the DAC.
- **Measured:** both have an unusually coarse interpolation filter, with 0.06 dB of ripple and 43 dB
  in the stopband. The half-band filter that has exactly these figures needs 47 taps. The Fizmo's
  test sine, recorded at 29 keys from 55 Hz to 7 kHz, goes up and down by 0.06 dB just as this filter
  says, to 0.004 dB. Filters of other lengths miss it by 0.025 dB or more. Higher frequencies were
  not checked.

| | Modelled | Source |
|---|---|---|
| Word | 20 bits, the ESP2's last 4 left out | Datasheet; leaving them out is assumed |
| Up to 20 kHz | Ripple of 0.06 dB | Datasheet, measured |
| 22.05 kHz | -6 dB | Datasheet |
| Images from 24.1 kHz | At least 43 dB down | Datasheet |
| Noise | 100 dB(A) below a full sine | Datasheet |
| Distortion | Third harmonic at -90.8 dB at full level, which with the noise makes the 90 dB of S/(N+D) | Datasheet; that it is the third is assumed |
| Low end | -3 dB at 2 Hz, one pole | Brochure; the recordings, recorder included, give 3 Hz |

Left out for lack of figures: the chip's analogue low-pass, which only matters above 20 kHz, its
noise up there, and the op-amps, whose parts cannot be read. All this is subtle, as the figures say.
It is not a vintage colour.

A converter's output has no samples, so the filter is evaluated at the moments the host asks for
and takes the place of the Hermite curve, which would add its own loss of treble. A host at 96 kHz
gets the images up to 44.1 kHz; for slower ones they are filtered out, not folded back. The filter
looks 40 samples ahead. The worker stays that much less ahead while it is on, so the latency and the
timing of notes stay the same. Switching fades for 20 ms between the two, which run in step.

## Boot sector (`boot.rs`)

The update file begins at `0x4000`. Our stand-in for the 16 KB below it gives the CPU a
stack pointer and jumps to the OS. The OS also takes the address of a flash burning
routine from the word at `0x3EC` and keeps it at RAM `0x0BE00808`; ours is original 68000
code that rebuilds, erases and programs a 64 KB sector. The slot at `0x3F8`, which receives
an OS update, returns at once.

## Wave ROM (`wave_rom.rs`)

The ROM never appeared in an update, but its directory did: 171 key zones in flash at
`0x18F78`, with address, loop, frame length and pitch. No dump of the ROM is public. Five
things can fill the zones:

| Source | What it is |
|---|---|
| Built-in | Newly generated audio, without Ensoniq's recordings; its settings were fitted to wavetables and recordings of the instrument. `shapes.rs` holds a patch per wave for one additive generator: brightness, loudness and resonance along the frames, irregular partials that jump or blend, rhythm, or one tone swept within each frame. `drums.rs` has the drums |
| Wavetables | A set of tables for the Vital synthesizer that the user downloads (`tables.rs`) |
| Dump | The ROM of the user's own instrument |
| WAV files | In place of any single wave |
| Zip | Any of these, exported and perhaps edited (`rom_set.rs`) |

The zip has the exact ROM as `wave-rom.bin` and one WAV per wave, made from its fullest zone: every
cycle stretched to 2048 samples through its partials. On loading, each WAV is compared with what
the ROM in the zip would give. Equal ones change nothing, so an untouched zip is lossless. Others
are laid out in all zones of their wave, with fewer partials in the zones for high keys and each
zone at its old level. The zones of VOWELS were recorded separately; when its file changes, the
higher ones are derived from the lowest, with the formants kept in place.

**With the built-in ROM the factory presets play correctly and come close to a Fizmo's, but
are not the same.**

### How the built-in waves are described

Nothing in the ROM is a copy of a sample. Every wave has a description, found by a search that
compares what it generates with the wavetables below and with recordings of all 58 waves:

- the slope, the corner and the loudness of the spectrum along the frames,
- resonances that move and get louder or softer, 7 to 57 of them; in bells and gongs they are
  narrow enough to be single modes,
- for two waves, one steady tone that goes through those resonances,
- the last harmonic, where most real waves stop dead,
- how irregular the partials are, and whether they jump, blend or each change at their own time,
- rhythm, for the waves with a beat.

PULSEWAVEMOD is a pair of pulses back to back whose width narrows, with faint repetitions of
their edges: four numbers.

Zones for higher keys mostly leave out the brightest frames of the wave, so they hold only its
duller end. Every zone has the level it has in the instrument.

Most descriptions are up to 1,000 numbers; TRANZGRUV 09 and 10 take 2,600 each, for 55,000 and
105,000 words of ROM.

Real waves are sums of sines with signs rather than free phases, and so are these. The signs
are the real ones: alone they are not heard, but they decide what several oscillators add up
to. In many waves they alternate, as in a falling saw. In MIRROR-X and SPARKLERS the frames
start at different quarters of their length.

The seven waves with a loop of variable length are the exception. Each is a burst after a
silence, and the burst is a few partials with phases of their own: 9 to 18 of them, and 52 in
RAT BREATH X.

REZ LOOPS-2 and REZ POP ATAKS are one region of the ROM: a filter that whistles, moved by a
triangle. The pitch falls four and a half octaves and climbs again. The triangle is the same in
all 16 frames, with ripples of a few percent at the same places; a frame has its lowest pitch,
where it is, and a slow drift. It is silent
where it would pass half the sample rate. The tone goes through up to 800 periods in a frame, so the pitch
has to be right to a ten-thousandth for its phase to stay with the real one.

The drums are gliding tones and noise. The kick is one tone, with 11 points for its pitch and 11
for its level.

### How close the built-in ROM is

An average difference of spectra in dB says little: it rated a wave of percussive chirps as
good when the generated one was a steady hum. So the measure is character, against the
wavetables below. Each wave is played as the chip loops it while the modulation runs through
its frames, and described by tone colour, course of brightness and loudness, partials (which
stand out, harmonic or not), roughness, motion, and the picture over time. Distances are
relative to two different real waves: 0 is the same, 1 is unrelated. "Recognised" means that
the generated wave is nearer to its original than to any other.

| | Waves, distance | Recognised | Factory presets, distance | Recognised |
|---|---|---|---|---|
| First version | 0.93 | 6 of 54 | 0.62 | 43 of 64 |
| Matched in dB | 0.59 | 27 of 54 | 0.36 | 63 of 64 |
| Matched in character | 0.33 | 54 of 54 | 0.28 | 63 of 64 |
| With modes, pulses and a last harmonic | 0.13 | 54 of 54 | 0.13 | 64 of 64 |
| With the signs of the partials | 0.11 | 54 of 54 | 0.07 | 64 of 64 |

The columns for waves are at a pitch, speed and direction that the search did not use. The
presets went through the whole emulator, against the wavetables. These rows are from
before the comparison below.

The measure has blind spots: REZ LOOPS-2 was recognised while its falling sweeps were broken up
and did not step down from frame to frame, which only listening showed.

Later the waveform itself was compared, with recordings of each wave at one key while the
modulation wheel runs through it. The emulator plays the same, and each quarter of a second is
correlated between 30 Hz and 19.3 kHz:

| | Mean | Waves at 98 % or more |
|---|---|---|
| Before | 79 % | 26 of 58 |
| Now | 98 % | 53 of 58 |

What is below:

| Wave | Correlation | Why |
|---|---|---|
| TRANZGRUV 09 | 98.0 % | just short of it |
| TRANZGRUV 10 | 96.0 % | sampled rhythms: every frame has partials of its own, so nothing |
| TRANZGRUV 04 | 87.8 % | much shorter than the wave describes them |
| TRANZGRUV 05 | 87.5 % | |
| FIZDRUMS | 54 % | the kick and both toms are above 99 %; the snare is half noise, and clap and hats are all noise, which has the right loudness in each octave but is not the same noise |

`scripts/rom_from_recordings.py` goes the other way and solves for the words of the ROM from the
same recordings, on the machine of whoever runs it. Its result isn't part of Gizmo; all
58 waves are above 98 %, and by character it scores 98.8 %.

Recorded notes of five factory presets took no part in that search. By character the emulator
with this ROM scores 97.8 % against them, 97.3 % before, where 100 % is as close as two takes of
one note are to each other.

### What the wavetables are

The set has 54 of the 58 waves; the sawtooth, the square, the test sine and FIZDRUMS are
missing and stay generated. Each table is a run of cycles of 2048 samples, 131 in most. How
they were made is not documented. What shows that they come from the instrument:

- Tables of waves with few frames have as many plateaus as the directory has frames.
- A cycle holds a whole number of ROM frames, and nothing lies above the frame's Nyquist limit.
- Seven waves have play mode 5: the firmware keeps the loop's end and moves its start, from
  one to four loop lengths, at a constant pitch. Cutting the first cycle that way gives
  the other cycles with a correlation of 0.98 to 0.999.

The first cycle is the last frame: the cut above says so, and in the seven waves whose high
keys use a part of the frames, that part is the duller one only in this order.

The set is a recording of the instrument at 44.1 kHz with middle C held, cut into cycles. What
that lost is put back in `tables.rs`, each step checked against the recorded notes above:

- **Frame starts.** The cycles are cut a little too long or short, so the beginning of the frame
  drifts through the table. Frames begin where the wave crosses zero; a search for the smoothest
  path of such points finds the drift.
- **High partials.** The recording ends near 20 kHz, which for low keys is far below the end of
  the ROM's range. Resonances that move are followed above that edge.
- **Zones for other keys.** The directory shows which zones share frames. Those with shorter
  frames are low-passed just below a quarter of the frame (QUITE ODD lacks partial 7 where the
  frame has 28 words), and copies of the same length are duller than
  the original. Every zone uses the full range of a word, except in five waves.
- **Levels.** The set has every wave at the same peak. Recorded notes show LONG GONG 2 6.5 dB
  quieter than that, RAT BREATH X 3.6, QUITE ODD 3, U B RANDOM 2.3 and LIGHT YEARS 2.1. For
  those in NorthHunting Pad the levels were fitted to the harmonics at three keys; the other two
  came closer as well. Waves that no recorded preset uses may be off in the same way.
- **VOWELS** keeps its formants at other pitches: its zones were sampled at different keys, so
  every partial moves with them.
- **Frames that never played** at middle C, as in QUITE ODD, continue the sweep of the first ones
  that did.
- **CYBORG**'s first cycles are too faint in the set.

## Plugin (`gizmo-plugin`)

- A worker thread owns the machine and stays one host block plus 128 samples ahead. That is
  the reported latency. It asks the system for the priority of an audio thread.
- Hosts that work ahead ask for several blocks at once. `process()` then waits for the
  worker, for at most three quarters of a block's time. What is still missing is silent and
  counted as DROPOUTS on the SETUP page. The example `pace` plays the plugin in real time
  and counts them.
- `process()` reads a stereo ring, resamples with a Hermite curve or through the [output
  converter](#output-converter-dacrs) (`output.rs`), and queues MIDI events
  with the sample they are due at. A test counts its memory requests: zero.
- Edits go through NRPN, knobs and buttons ([SYSEX_MAP.md](SYSEX_MAP.md)); the editor shows
  what it then reads back from the instrument's RAM.
- A project keeps the preset number, every edited value and the dump of the preset, if it
  came from an imported bank.
- Imported banks are files of preset dumps in the data folder (`banks/bank-<n>.syx`);
  `banks/library.json` holds the names and the order (`banks.rs`). A preset from a bank goes
  into the edit buffer as SysEx, the way a Fizmo takes it, and nothing is stored in the flash.
  The notes end and the output is muted meanwhile, so that the instrument can take it in at
  full speed. Banks of the instrument are exported by choosing and dumping each preset on
  copies of it.
- SAVE TO BANK waits until all edits are in the instrument and has a copy of it dump the
  preset. The dump gets the chosen name and a new checksum, is added to the bank and is then
  loaded, unless the sound has been changed meanwhile.

## Speed

`gizmo-bench --bench` holds all 48 voices with effects. On a 2.3 GHz Xeon,
24 runs gave 8.5 to 13.9 times real time, median 12.4, and boot took about 65 ms. The
project's target is 10. An earlier 2.1 GHz Xeon only just missed it, with a median of 9.9.

The output converter takes 0.4% of a 2.1 GHz core at 44.1 and 48 kHz and 0.8% at 96 kHz, on the
host's audio thread and not on the worker's. `gizmo-bench --bench --dac` runs both in one thread;
there it lowers the speed by about 4%.

## 3D background

`cad/gizmo.sculta` is the model, written for [Sculta](https://github.com/wrong-nebula/sculta).
`cargo xtask cad` evaluates it strictly and writes the GLB the plugin embeds and a blueprint;
it needs `sculta` on the path (`cargo install --locked --path crates/sculta-cli` in a checkout).
All 15 parts are watertight (`WT=ok NM=0 B=0`). The overall size, 1029 x 343 x 127 mm, and the
counts of keys, knobs and buttons are published; the positions of controls and connectors were
measured in photographs, to a few millimetres. The panel's slope and the thickness of the case
are estimates.

`bg3d.rs` draws it with OpenGL 3.2 core, after Bluebox's renderer: the solids fill the depth
buffer in the skin's ground colour, then come sharp edges and the outlines of round parts,
which the vertex shader picks. Where lines overlap the strongest counts, so that small
controls stay darker than the text. A drafting floor, brackets around the part a page is about
and, on FILTER, a section that follows the cutoff complete it. It is one `Backdrop` layer of
`zerosize-ui` and takes all its colours from the skin. The scene has a multisampled buffer
of its own at one pixel per point and is copied behind the page. The OpenGL objects are
dropped when a window opens, because hosts destroy the context with the window, and freed
when the background is switched off. `tests/backdrop.rs` checks this on an EGL surface.
