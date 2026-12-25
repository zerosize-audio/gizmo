# MIDI and parameter map

How Gizmo reaches every parameter of the unmodified Fizmo OS 1.10. The tables
from "Oscillator parameters" on are printed from the source by

```bash
cargo run --release -p gizmo-core --example parameter_map
```

Ensoniq's guide lists no NRPN numbers. These come from the firmware's own tables and from
measurement: send the edit, watch which byte of RAM follows.
`crates/gizmo-core/tests/silicon_verify.rs` sends every oscillator parameter
and every setting to the firmware and reads it back.

## Oscillator parameters by NRPN

An edit is four control changes on the base channel: CC 99 (MSB), CC 98 (LSB),
CC 6 and CC 38 (value).

```text
MSB = 2 + 4 * sound + 2 * oscillator + (number >> 7)      sound 0..3, oscillator 0..1
LSB = number & 127
```

The firmware takes the edit only for oscillators in the sound's focus mask
(below). It needs about 10 ms for one edit. NRPN edits do not arm the Compare button; only changes made on
the panel do.

## Preset parameters by NRPN (MSB 1)

| LSB | Meaning |
|---:|---|
| 0 | Sound that the panel edits |
| 1 | Mask of selected sounds |
| 4 + 7s | Sound s plays |
| 5 + 7s | Focus mask: which oscillators of sound s take edits |
| 6 + 7s | Program number of sound s (not used by Gizmo) |
| 34, 35 | **Never sent.** They look like the effect mixes, but the OS stores 34 in the wrong half of a word, and the next effect change then never finishes |

The key fields at 2 + 7s and 3 + 7s are not identified with certainty.

## Wave selection

There is no NRPN for the wave. Gizmo selects the sound and oscillator, then turns
the panel's Wave knob (knob 10) until the firmware's record shows the wanted
wave's checksum.

## Real-time controllers

| Control | Path |
|---|---|
| F, I, Z, M, O | Panel knobs 9, 13, 6, 5, 3; 10 bits, centre 512 |
| Pitch bend, mod wheel, pressure | Panel knobs 23, 24, 25, or MIDI from the host |
| Volume | CC 7; 127 is neutral |
| Program | Program change 0 to 63 on the base channel |

## Records in memory

| What | Address |
|---|---|
| Edited sound s | RAM offset `0x2A380 + 0x1F4 * s`, name at +0x28, second oscillator at +0xB4 |
| Edited preset | RAM offset `0xDA20`, name at +8 |
| Effect, variation, reverb | Preset +0x14A (code), +0x14C, +0x14D (signed, -1 = the preset's own) |
| Effect mix | Preset +0x88, or +0x124 while a variation is chosen |
| Reverb mix | Preset +0xA4 |
| Current preset | RAM offset `0x7281` |
| Factory presets | Flash `0x27958` and `0x3BC08`, 0x200 apart, 32 each |
| Saved presets | Flash `0xF0000 + 0x200 * n`; saved sounds from `0xD0000` |

RAM offsets count from 0x0BE00000. An effect chosen on the panel reaches the preset
220 to 270 ms later, and not at all if another button comes first; Gizmo waits for it.

## SysEx

Ensoniq's header is `F0 0F 11 01 <device>`. Gizmo builds no dump itself; it only
puts another name in one.
Export presses Save and then MIDI Dump on a copy of the running instrument and
records what the OS sends. Import plays the file into the MIDI input. The OS update uses
the same header with block type 0x17: address, length, data and checksum.
**Most of the layout inside a preset dump has not been decoded**; it is passed on as is. Known
is the name, 16 characters from byte 24 on: each four characters are a big-endian word of 32
bits, sent as five groups of seven bits, the lowest first. The two bytes before `F7` are the
sum of all bytes from 14 on, its low seven bits first and the next seven after them. A dump does not say which preset it
is, so a file of several has no numbers but its order. The instrument only takes dumps
addressed to its own SysEx ID; Gizmo puts that in when it sends one.

Byte 5 is the kind of message. `02` carries one object: its type, its number (two groups of
seven bits, the lowest first), its length (one word), the data and the sum.

| Type | Object | Bytes |
|---|---|---:|
| `00` | System settings | 0x32 |
| `01` | A sound | 0x1F4 |
| `07` | A preset without its sounds | 0x19E |
| `17` | A preset with its four sounds | 0x99E |

The panel sends presets as type `17` with the number `7F 7F`: the edited preset. With a number
from 0x40 to 0x7F the instrument writes it to that place in flash and does not play it, so
Gizmo puts `7F 7F` in when it imports one. A request is `01`, type and number; the answer has
`41` in place of `02`.

**A whole bank** is one message of 102420 bytes, sent by MIDI Dump after the value knob is
turned past P 64 to `bAn1` or `bAn2`:

| Byte | |
|---:|---|
| 5 | `0D` |
| 6 | Bank, 0 or 1 |
| 7 | Length of the presets, 0x4000, and then 32 of them, 0x200 apart |
| 20492 | Length of the sounds, 0x10000, and then 128 of them, 0x200 apart |
| 102417 | Sum of all bytes from 7 on |

These are the flash areas of the saved presets and sounds as they are. A place nobody has saved
to is all 0xFF; the instrument plays its factory preset there. A preset has the numbers of its
sounds at +0x20, +0x28, +0x30 and +0x38, counted through both banks. Gizmo makes a dump of type
`17` out of each saved preset, the same bytes the instrument sends for it.

## Oscillator parameters

### Level and output

| No. | Name | Min | Max | Values |
|---:|---|---:|---:|---|
| 1 | Oscillator | 0 | 1 | Off, On |
| 12 | Volume | -72 | 14 |  |
| 13 | Pan | -64 | 63 |  |
| 20 | FX Bus | 0 | 5 | Insert, Chorus, Light Reverb, Medium Reverb, Wet Reverb, Dry |
| 61 | Vol Mod Source | 0 | 24 | Off, Full, LFO, Noise, Smooth Noise, Env 1, Env 2, Env 3, Velocity, Vel+Press, MIDI Key, Keyboard, Pressure, Pitch Wheel, Mod Wheel, Wheel+Press, Foot Pedal, Sustain, Sostenuto, Sys Ctrl 1, Sys Ctrl 2, Sys Ctrl 3, Sys Ctrl 4, Source 23, Source 24 |
| 62 | Vol Mod Amount | -127 | 127 |  |
| 63 | Pan Mod Source | 0 | 24 | Off, Full, LFO, Noise, Smooth Noise, Env 1, Env 2, Env 3, Velocity, Vel+Press, MIDI Key, Keyboard, Pressure, Pitch Wheel, Mod Wheel, Wheel+Press, Foot Pedal, Sustain, Sostenuto, Sys Ctrl 1, Sys Ctrl 2, Sys Ctrl 3, Sys Ctrl 4, Source 23, Source 24 |
| 64 | Pan Mod Amount | -127 | 127 |  |
| 67 | Rolloff Mode | 0 | 2 | Off, Below, Above |
| 66 | Rolloff Key | 0 | 127 |  |
| 65 | Rolloff Slope | 0 | 127 |  |

### Keys and velocity

| No. | Name | Min | Max | Values |
|---:|---|---:|---:|---|
| 7 | Key Low | 0 | 127 |  |
| 6 | Key High | 0 | 127 |  |
| 9 | Velocity Low | 0 | 127 |  |
| 8 | Velocity High | 0 | 127 |  |
| 11 | Delay Low | 0 | 127 |  |
| 10 | Delay High | 0 | 127 |  |
| 2 | Trigger | 0 | 120 |  |
| 4 | Trigger Low | 0 | 127 |  |
| 3 | Trigger High | 0 | 127 |  |
| 16 | Voice Mode | 0 | 1 | Poly, Mono |
| 19 | Key Group | 0 | 16 |  |
| 74 | Pitch Bend | 0 | 1 | Off, On |
| 75 | Sustain Pedal | 0 | 1 | Off, On |

### Pitch

| No. | Name | Min | Max | Values |
|---:|---|---:|---:|---|
| 14 | Semitone | -64 | 63 |  |
| 15 | Fine | -127 | 127 |  |
| 25 | Key Track | -16 | 17 |  |
| 17 | Glide Mode | 0 | 1 | Mode 0, Mode 1 |
| 18 | Glide Time | 0 | 127 |  |
| 23 | Env 1 Amount | -127 | 127 |  |
| 24 | LFO Amount | 0 | 127 |  |
| 26 | Mod Source | 0 | 24 | Off, Full, LFO, Noise, Smooth Noise, Env 1, Env 2, Env 3, Velocity, Vel+Press, MIDI Key, Keyboard, Pressure, Pitch Wheel, Mod Wheel, Wheel+Press, Foot Pedal, Sustain, Sostenuto, Sys Ctrl 1, Sys Ctrl 2, Sys Ctrl 3, Sys Ctrl 4, Source 23, Source 24 |
| 27 | Mod Amount | -127 | 127 |  |
| 28 | Mod Range | 0 | 64 |  |

### Wave position

| No. | Name | Min | Max | Values |
|---:|---|---:|---:|---|
| 56 | Start | 0 | 127 |  |
| 57 | Mod Source | 0 | 24 | Off, Full, LFO, Noise, Smooth Noise, Env 1, Env 2, Env 3, Velocity, Vel+Press, MIDI Key, Keyboard, Pressure, Pitch Wheel, Mod Wheel, Wheel+Press, Foot Pedal, Sustain, Sostenuto, Sys Ctrl 1, Sys Ctrl 2, Sys Ctrl 3, Sys Ctrl 4, Source 23, Source 24 |
| 58 | Mod Amount | -127 | 127 |  |
| 54 | Shift | -64 | 63 |  |
| 55 | Shift Mode | 0 | 4 |  |
| 53 | Play Mode | 0 | 1 |  |

### Filter 1

| No. | Name | Min | Max | Values |
|---:|---|---:|---:|---|
| 30 | Mode | 0 | 6 |  |
| 32 | Cutoff | 0 | 127 |  |
| 33 | Resonance | 0 | 50 |  |
| 34 | Env 2 Amount | 0 | 127 |  |
| 35 | Mod Source | 0 | 24 | Off, Full, LFO, Noise, Smooth Noise, Env 1, Env 2, Env 3, Velocity, Vel+Press, MIDI Key, Keyboard, Pressure, Pitch Wheel, Mod Wheel, Wheel+Press, Foot Pedal, Sustain, Sostenuto, Sys Ctrl 1, Sys Ctrl 2, Sys Ctrl 3, Sys Ctrl 4, Source 23, Source 24 |
| 36 | Mod Amount | -127 | 127 |  |
| 37 | Key Track | -16 | 16 |  |
| 38 | Track Break | 0 | 127 |  |
| 31 | Link | 0 | 1 | Off, On |

### Filter 2

| No. | Name | Min | Max | Values |
|---:|---|---:|---:|---|
| 41 | Cutoff | 0 | 127 |  |
| 42 | Resonance | 0 | 50 |  |
| 43 | Env 2 Amount | 0 | 127 |  |
| 44 | Mod Source | 0 | 24 | Off, Full, LFO, Noise, Smooth Noise, Env 1, Env 2, Env 3, Velocity, Vel+Press, MIDI Key, Keyboard, Pressure, Pitch Wheel, Mod Wheel, Wheel+Press, Foot Pedal, Sustain, Sostenuto, Sys Ctrl 1, Sys Ctrl 2, Sys Ctrl 3, Sys Ctrl 4, Source 23, Source 24 |
| 45 | Mod Amount | -127 | 127 |  |
| 46 | Key Track | -16 | 16 |  |
| 47 | Track Break | 0 | 127 |  |

### Envelope 1

| No. | Name | Min | Max | Values |
|---:|---|---:|---:|---|
| 78 | Vel > Release | -127 | 127 |  |
| 79 | Attack | 0 | 99 |  |
| 80 | Attack Level | 0 | 127 |  |
| 81 | Time 2 | 0 | 99 |  |
| 82 | Level 2 | 0 | 127 |  |
| 83 | Time 3 | 0 | 99 |  |
| 84 | Level 3 | 0 | 127 |  |
| 85 | Decay | 0 | 99 |  |
| 86 | Sustain | 0 | 127 |  |
| 87 | Release | 0 | 99 |  |
| 88 | Vel > Levels | 0 | 127 |  |
| 89 | Vel > Attack | 0 | 99 |  |
| 90 | Key Scaling | 0 | 99 |  |
| 91 | Mode | 0 | 2 | Normal, Finish, Repeat |
| 92 | Vel Curve | 0 | 9 |  |

### Envelope 2

| No. | Name | Min | Max | Values |
|---:|---|---:|---:|---|
| 94 | Vel > Release | -127 | 127 |  |
| 95 | Attack | 0 | 99 |  |
| 96 | Attack Level | 0 | 127 |  |
| 97 | Time 2 | 0 | 99 |  |
| 98 | Level 2 | 0 | 127 |  |
| 99 | Time 3 | 0 | 99 |  |
| 100 | Level 3 | 0 | 127 |  |
| 101 | Decay | 0 | 99 |  |
| 102 | Sustain | 0 | 127 |  |
| 103 | Release | 0 | 99 |  |
| 104 | Vel > Levels | 0 | 127 |  |
| 105 | Vel > Attack | 0 | 99 |  |
| 106 | Key Scaling | 0 | 99 |  |
| 107 | Mode | 0 | 2 | Normal, Finish, Repeat |
| 108 | Vel Curve | 0 | 9 |  |

### Envelope 3

| No. | Name | Min | Max | Values |
|---:|---|---:|---:|---|
| 110 | Vel > Release | -127 | 127 |  |
| 111 | Attack | 0 | 99 |  |
| 112 | Attack Level | 0 | 127 |  |
| 113 | Time 2 | 0 | 99 |  |
| 114 | Level 2 | 0 | 127 |  |
| 115 | Time 3 | 0 | 99 |  |
| 116 | Level 3 | 0 | 127 |  |
| 117 | Decay | 0 | 99 |  |
| 118 | Sustain | 0 | 127 |  |
| 119 | Release | 0 | 99 |  |
| 120 | Vel > Levels | 0 | 127 |  |
| 121 | Vel > Attack | 0 | 99 |  |
| 122 | Key Scaling | 0 | 99 |  |
| 123 | Mode | 0 | 2 | Normal, Finish, Repeat |
| 124 | Vel Curve | 0 | 9 |  |

### LFO

| No. | Name | Min | Max | Values |
|---:|---|---:|---:|---|
| 126 | Shape | 0 | 8 | Triangle, Sine+Tri, Sine, Pos Triangle, Pos Sine, Sawtooth, Square, Pos Saw, Ramp |
| 128 | Rate | 0 | 99 |  |
| 136 | Sync | 0 | 11 | Free, 1/1, 1/1T, 1/2, 1/2T, 1/4, 1/4T, 1/8, 1/8T, 1/16, 1/16T, 1/32 |
| 127 | Depth | 0 | 127 |  |
| 129 | Delay | 0 | 99 |  |
| 130 | Start Phase | 0 | 127 |  |
| 135 | Key Restart | 0 | 1 | Off, On |
| 131 | Depth Source | 0 | 24 | Off, Full, LFO, Noise, Smooth Noise, Env 1, Env 2, Env 3, Velocity, Vel+Press, MIDI Key, Keyboard, Pressure, Pitch Wheel, Mod Wheel, Wheel+Press, Foot Pedal, Sustain, Sostenuto, Sys Ctrl 1, Sys Ctrl 2, Sys Ctrl 3, Sys Ctrl 4, Source 23, Source 24 |
| 132 | Depth Amount | -127 | 127 |  |
| 133 | Rate Source | 0 | 24 | Off, Full, LFO, Noise, Smooth Noise, Env 1, Env 2, Env 3, Velocity, Vel+Press, MIDI Key, Keyboard, Pressure, Pitch Wheel, Mod Wheel, Wheel+Press, Foot Pedal, Sustain, Sostenuto, Sys Ctrl 1, Sys Ctrl 2, Sys Ctrl 3, Sys Ctrl 4, Source 23, Source 24 |
| 134 | Rate Amount | -127 | 127 |  |

### Noise

| No. | Name | Min | Max | Values |
|---:|---|---:|---:|---|
| 70 | Noise Rate | 0 | 127 |  |
| 77 | Noise Sync | 0 | 11 | Free, 1/1, 1/1T, 1/2, 1/2T, 1/4, 1/4T, 1/8, 1/8T, 1/16, 1/16T, 1/32 |

## Preset settings on the panel

| Name | Min | Max | Values |
|---|---:|---:|---|
| Insert Effect | 0 | 40 | see below |
| Variation | -1 | 12 |  |
| Reverb | -1 | 7 |  |
| Effect Mix | 0 | 127 |  |
| Reverb Mix | 0 | 127 |  |
| Tempo | 25 | 320 |  |
| Arpeggiator | 0 | 1 | Off, On |
| Keyboard | 0 | 1 | Off, On |
| Range | 0 | 4 | 0 oct, 1 oct, 2 oct, 3 oct, 4 oct |
| Pattern | -1 | 117 |  |
| Resolution | 0 | 11 | 1/1, 1/2, 1/4, 1/8, 1/16, 1/32, 1/32T, 1/16T, 1/8T, 1/4T, 1/2T, 1/1T |
| Duration | 0 | 99 |  |
| Feel | -1 | 59 |  |
| Minor 3rds | 0 | 1 | Off, On |
| Major 3rds | 0 | 1 | Off, On |
| 4ths | 0 | 1 | Off, On |
| 5ths | 0 | 1 | Off, On |
| Octaves | 0 | 1 | Off, On |
| Low Note | 0 | 127 |  |
| High Note | 0 | 127 |  |
| Touch | 0 | 1 | Off, On |
| Center Range | 0 | 1 | Off, On |
| Note Limit | 0 | 99 |  |
| Held Notes | 0 | 1 | Off, On |

## MIDI Edit menu

| Name | Min | Max | Values |
|---|---:|---:|---|
| Base Channel | 1 | 16 |  |
| SysEx ID | 0 | 127 |  |
| Touch Curve | 1 | 6 |  |
| Foot Switch 1 | 0 | 11 | Off, Sustain, Sostenuto, SYS1, SYS2, SYS3, SYS4, Arp On, Arp Keys, Tap, Next, Previous |
| Foot Switch 2 | 0 | 11 | Off, Sustain, Sostenuto, SYS1, SYS2, SYS3, SYS4, Arp On, Arp Keys, Tap, Next, Previous |
| Pitch Bend | 0 | 12 |  |
| Held Bend | 0 | 1 | Off, On |
| Tuning | -50 | 49 |  |
| Keyboard Out | 0 | 2 | Local, Both, MIDI |
| SYS1 | 0 | 119 |  |
| SYS2 | 0 | 119 |  |
| SYS3 | 0 | 119 |  |
| SYS4 | 0 | 119 |  |
| Send NRPN | 0 | 1 | Off, On |
| Arp MIDI Out | 0 | 2 | Local, Both, MIDI |
| Arp Bypass | 0 | 4 | Off, On, Preset, Panel, Arp |
| Tempo Source | 0 | 1 | Preset, Panel |
| Dump Delay | 0 | 3 |  |
| Line Input | 0 | 1 | Off, On |

## Insert effects

| No. | Name | Highest variation |
|---:|---|---:|
| 0 | Parametric EQ | 5 |
| 1 | Hall Reverb | 8 |
| 2 | Large Room | 6 |
| 3 | Small Room | 8 |
| 4 | Large Plate | 5 |
| 5 | Small Plate | 5 |
| 6 | Non Linear 1 | 4 |
| 7 | Non Linear 2 | 6 |
| 8 | Gated Reverb | 4 |
| 9 | Stereo Chorus | 7 |
| 10 | 8 Voice Chorus | 6 |
| 11 | Reverb > Chorus | 4 |
| 12 | Reverb > Flanger | 6 |
| 13 | Reverb > Phaser | 3 |
| 14 | Chorus > Reverb | 5 |
| 15 | Flanger > Reverb | 5 |
| 16 | Phaser > Reverb | 6 |
| 17 | EQ > Reverb | 5 |
| 18 | Spinner > Reverb | 5 |
| 19 | DDL > Chorus | 6 |
| 20 | DDL > Flanger | 6 |
| 21 | DDL > Phaser | 6 |
| 22 | DDL > EQ | 4 |
| 23 | Multi-tap DDL | 9 |
| 24 | Dist > Chorus | 7 |
| 25 | Dist > Flanger | 4 |
| 26 | Dist > Phaser | 4 |
| 27 | Dist > Autowah | 12 |
| 28 | ResVCF > DDL | 5 |
| 29 | Dist > VCF > DDL | 6 |
| 30 | Pitch Detune | 7 |
| 31 | Chatter Box | 11 |
| 32 | Formant Morph | 7 |
| 33 | Rotary Speaker | 6 |
| 34 | Tunable Speaker | 4 |
| 35 | Guitar Amp | 4 |
| 36 | Dist > DDL > Trem | 9 |
| 37 | Comp > DDL > Trem | 4 |
| 38 | EQ > Comp > Gate | 4 |
| 39 | EQ Chorus DDL | 6 |
| 40 | Vocoder | 5 |

## Waves

| No. | Name |
|---:|---|
| 1 | SAWTOOTH |
| 2 | SQUARE WAVE |
| 3 | FIZDRUMS |
| 4 | LONG GONG 2 |
| 5 | CHIME-X |
| 6 | MIRROR-X |
| 7 | SPARKLERS |
| 8 | TUBULAR-X |
| 9 | BELL XWAVE 3 |
| 10 | BELL XWAVE 4 |
| 11 | MULTI BELL |
| 12 | REZ LOOPS-2 |
| 13 | FAT SQUAREZ |
| 14 | SAW REZ SWEEP |
| 15 | TRANS BOY |
| 16 | QUITE ODD |
| 17 | STEPS REZ |
| 18 | REZ SWEEP |
| 19 | TINE XWAVE |
| 20 | REZ POP ATAKS |
| 21 | VOWELS |
| 22 | SYLLABLES |
| 23 | VODER-X |
| 24 | TRANSWAVE AA |
| 25 | TRANSWAVE AH |
| 26 | TRANSWAVE EE |
| 27 | TRANSWAVE OO |
| 28 | HARMONIX |
| 29 | BASS REZ 2 |
| 30 | CYBORG |
| 31 | TRANS E.PIANO |
| 32 | FRANKENWAVE |
| 33 | TRANZGRUV 04 |
| 34 | LIGHT YEARS |
| 35 | TRANZGRUV 05 |
| 36 | RAT BREATH X |
| 37 | PULSEWAVEMOD |
| 38 | SAMPLE & HOLD |
| 39 | GREEN TRANCE |
| 40 | YELLOW TRANCE |
| 41 | COLOR WHEEL |
| 42 | 1K TEST SINE |
| 43 | TRAN-REZ BASS |
| 44 | ANA BS XWAVE |
| 45 | TRANZGRUV 09 |
| 46 | TRANZGRUV 10 |
| 47 | STEPS |
| 48 | CLAVINEX |
| 49 | TRANZGRUV 02 |
| 50 | U B RANDOM |
| 51 | STEP UP |
| 52 | REZ SQUARE |
| 53 | GET EVEN |
| 54 | POLYMOD SWEEP |
| 55 | ANALOG PAD X |
| 56 | ORGAN XWAVE |
| 57 | TRI SWEEP |
| 58 | BRAINIAC |
