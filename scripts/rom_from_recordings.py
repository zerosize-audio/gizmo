#!/usr/bin/env python3
"""Rebuilds the Fizmo's waves from recordings of the instrument.

    python3 rom_from_recordings.py RECORDINGS.zip GIZMO-EXPORT.zip OUTPUT.zip

RECORDINGS.zip is the set "all waves" of deepsonic.ch, or a folder with its MP3 files.
GIZMO-EXPORT.zip comes from EXPORT ZIP on Gizmo's ROM page, with the built-in ROM loaded.
OUTPUT.zip is for CHOOSE ZIP on the same page.

In the recordings the Fizmo holds middle C while the modulation wheel steps through each wave.
Its wave chip reads words from the ROM at a fixed speed and draws straight lines between them,
so for every step the words can be solved for: they are the ones that give the recorded sound.
What the recordings cannot show, such as partials above their 19 kHz, stays as it is in the
export.

The output holds sounds of the instrument. Keep it to yourself.

Needs Python 3.9, numpy and ffmpeg.
"""

import os

# One thread for each process; the processes share the cores.
for name in ("OPENBLAS_NUM_THREADS", "OMP_NUM_THREADS", "MKL_NUM_THREADS", "VECLIB_MAXIMUM_THREADS"):
    os.environ.setdefault(name, "1")

import argparse
import io
import multiprocessing
import re
import shutil
import struct
import subprocess
import sys
import time
import wave
import zipfile
from pathlib import Path

import numpy as np

RATE = 48_000  # of the recordings
CHIP = 44_100  # of the Fizmo
LOW, HIGH = 30, 19_500  # what the recordings hold, in Hz
STEPS = 128  # of the modulation wheel, from 127 down to 0
STEP = 0.25  # seconds
CLOCK = 9.86e-6  # by which the recorder's clock differs from the Fizmo's
CYCLE = 2048  # samples in a cycle of the export's files

# How the Fizmo plays middle C of each wave. Speeds are words per sample, times 2048; delays are
# samples from the first sound in the recording to the first word.

# wave: (words in a frame, cycles in a frame, speed, frames, frames of the file before them,
#        delay, clock in millionths)
FRAMES = {
    4: (450, 14, 390, 64, 0, -1.221, 10.032),
    5: (352, 3, 1428, 67, 0, 0.566, 10.174),
    6: (352, 6, 713, 64, 0, -1.405, 9.955),
    7: (288, 2, 1751, 9, 0, -0.750, 9.860),
    8: (512, 3, 2073, 8, 0, -0.634, 9.768),
    9: (100, 1, 1216, 120, 0, -0.722, 9.808),
    10: (261, 2, 1586, 62, 0, -1.475, 9.808),
    11: (128, 1, 1556, 128, 0, -1.226, 9.795),
    12: (3520, 21, 2049, 16, 0, 0.000, 9.860),
    13: (400, 2, 2431, 128, 0, 2.493, 10.124),
    14: (320, 1, 3889, 99, 0, -0.800, 9.824),
    15: (400, 2, 2432, 128, 0, 0.296, 9.875),
    16: (450, 1, 5468, 103, 25, -0.419, 9.891),
    17: (320, 1, 3889, 11, 0, -1.395, 9.900),
    18: (168, 1, 2042, 64, 0, 0.250, 9.860),
    21: (200, 2, 1215, 128, 0, 0.051, 9.802),
    22: (128, 2, 778, 119, 0, -2.196, 9.840),
    23: (168, 1, 2042, 111, 0, -0.750, 9.860),
    28: (184, 1, 2237, 10, 0, -1.452, 10.027),
    29: (548, 2, 3336, 37, 0, -4.000, 9.860),
    30: (256, 2, 1556, 128, 0, -1.051, 10.128),
    31: (200, 1, 2430, 31, 0, -0.325, 9.877),
    32: (225, 1, 2735, 19, 0, -0.850, 10.072),
    33: (75, 4, 228, 129, 0, -1.818, 9.840),
    34: (256, 2, 1555, 127, 0, -0.987, 10.041),
    35: (128, 4, 387, 129, 0, -2.070, 9.828),
    37: (512, 2, 3112, 128, 0, -3.250, 9.860),
    38: (225, 1, 2735, 9, 0, -1.681, 9.849),
    39: (200, 2, 1215, 128, 0, -1.906, 10.047),
    40: (352, 6, 713, 29, 0, -0.377, 9.797),
    41: (1248, 10, 1517, 40, 0, 0.841, 10.133),
    43: (200, 2, 1215, 128, 0, -3.250, 9.860),
    45: (440, 2, 2673, 127, 0, -1.409, 9.787),
    46: (882, 3, 3573, 119, 0, 0.500, 9.860),
    47: (200, 1, 2431, 14, 0, -0.651, 9.851),
    48: (256, 1, 3112, 18, 0, -0.310, 10.145),
    49: (900, 4, 2735, 122, 0, 0.500, 9.860),
    50: (256, 2, 1555, 125, 0, -0.783, 9.774),
    51: (86, 1, 1045, 64, 0, -0.279, 9.853),
    52: (450, 1, 5468, 128, 0, -1.379, 9.863),
    53: (224, 1, 2723, 128, 0, -0.702, 10.063),
    54: (450, 1, 5468, 98, 30, -0.368, 9.959),
    55: (84, 1, 1021, 127, 0, -0.972, 9.813),
    56: (32, 1, 389, 128, 0, -1.439, 9.800),
    57: (100, 1, 1215, 128, 0, 0.442, 10.276),
    58: (256, 5, 595, 18, 0, -0.942, 10.221),
}

# Loops whose length follows the wheel: (words and speed at the shortest, where the loop ends in
# the first step, cycles in a frame of the file, words that the loop is longer than whole ones,
# delay, then what the firmware's rounding adds to the length and the speed of each step, plus 4)
LOOPS = {
    19: (200.18, 1215.40, 82, 2, 0.0, -0.75,
         "34333333444444444444443444344334434443444444444444444444444444444444444443444444444445444444454444454444444444444444444444444444",
         "43554535655544544455444555443544545554454544445544554445444445444455544445444544445444444444454443444444444434444344444444444444"),
    24: (378.14, 2297.75, 143, 2, 0.0, -0.75,
         "44343444434444344443443433443344444444444344444444444434444444444443444443544445444444444444444444444445444444445444444445444544",
         "51474435644436644354543564422644436554356443265443644335453344434344453655433554334444344444354443554434444345543354444554434444"),
    25: (346.72, 2114.70, 126, 2, 0.875, -0.75,
         "54544544544445454444454444554444544444444454444444444444344444444443334444444444344444344344434433444434344443444434444334444444",
         "22644336653335443265543564433453335534364453364443544446533344434354443544333554434444454443454434444444444334443444434444434444"),
    26: (372.06, 2261.80, 142, 2, 0.0, -0.75,
         "44344544444443445444454444544344444444444454444444444444444444444444445444444444444445444444444444444444445445444544454444454444",
         "21672537544334543255432554443544436543255544455542444445534335453264443554333454435444355544355444444435444445444444444455443444"),
    27: (371.06, 2255.55, 159, 2, 0.0, -0.75,
         "44344444444444354444344444544344444434444444444444444444444444444544344444444444444444544454544544454454444444544544444444454444",
         "25666426644336653355443665543464435453255534364453564444544446533364434554443544335554454444454443554435444444444344443544434444"),
    36: (281.10, 854.40, 195, 4, 0.0, -0.75,
         "43444443344444344444344444444444444444444444454444444444444454444454444444444444444445444454544544444444445544545444544444454444",
         "44544445554444544455444554543544545545445444354444554445544445444444444444444444434444444434344444444434444444433444344444344434"),
    44: (337.06, 2049.00, 138, 2, 0.0, -0.75,
         "44434544444444444444444433444444444444444454544544444444445454455444444444454444444445444444444544554444445444454445555444444544",
         "33554326644335534264434545433533346544455343345432555424453334444345443554434444435443454443344444554444554445444354444445444444"),
}

# Drums, each recorded twice: (words, speeds, delays, level of the first against the second)
DRUMS = [
    (5485, (1383, 691), (6.64, 9.62), 1.001),
    (10985, (1370, 685), (0.33, -2.60), 1.001),
    (8260, (2171, 1085), (-22.73, -38.76), 1.002),
    (4444, (1383, 691), (-14.73, -29.60), 1.001),
    (3194, (1305, 652), (-5.90, -21.73), 0.987),
    (1544, (1917, 958), (-0.67, -0.72), 0.998),
    (7802, (2171, 1085), (-20.79, -40.49), 1.000),
    (9025, (2442, 1221), (-9.15, -16.82), 0.999),
]
DRUM_KIT, VOWELS = 3, 21
VOWELS_START = 677_602  # first word of its zone for middle C in the ROM
# Not here: 1, 2 and 42, single cycles that the built-in ROM has to 99 %, and 20, which is 12.


def between(x, t):
    """The recording `x` at places `t` between its samples."""
    reach = 32
    i = np.floor(t).astype(int)
    f = t - i
    out = np.zeros(len(t))
    for k in range(1 - reach, reach + 1):
        u = k - f
        out += x[np.clip(i + k, 0, len(x) - 1)] * np.sinc(u) * np.cos(np.pi * u / (2 * reach)) ** 2
    return out


def first_sound(x):
    return np.flatnonzero(abs(x) > abs(x).max() * 0.02)[0] / RATE


class Take:
    """A recording on the Fizmo's clock: sample 0 is the first word of the wave."""

    def __init__(self, x, delay, clock=CLOCK, start=0.0):
        self.x, self.clock = x, clock
        self.start = start + first_sound(x[int(start * RATE) :][: 60 * RATE]) + delay / CHIP

    def at(self, n):
        return between(self.x, (self.start + n / CHIP * (1 + self.clock)) * RATE)


def solve(gram, right, ridge):
    return np.linalg.solve(gram + ridge * np.trace(gram) / len(gram) * np.eye(len(gram)), right)


def split(spectrum):
    return np.concatenate([spectrum.real, spectrum.imag], -1)


# Transwaves: a frame for a few steps of the wheel


def frame_of(step, frames):
    """The frame that the firmware plays at a step."""
    wheel = STEPS - 1 - step
    if frames in (8, 16, 64, 128):
        return wheel * frames * 127 // 16384
    return max(wheel - 1, 0) * frames // 128


def shown(words, speed):
    """Partials that the recording shows, directly or folded down."""
    h = np.arange(1, words // 2 + 1)
    pitch = speed / 2048 * CHIP / words
    seen = np.zeros(len(h))
    for image in range(-4, 5):
        m = h + image * words
        f = abs(m) * pitch
        f = abs(f - CHIP * np.round(f / CHIP))
        seen += np.where((f > LOW) & (f < HIGH), np.sinc(m / words) ** 4, 0)
    return h[seen > 0.003]


def played(n, words, speed, partials):
    """What the chip makes of each partial of a frame at the samples `n`."""
    at = n * speed
    i, f = (at >> 11) % words, (at & 2047) / 2048
    turn = np.exp(2j * np.pi * np.arange(words) / words)
    return np.array([turn[h * i % words] * (1 - f + f * turn[h % words]) for h in partials])


def solve_frames(x, wave_number):
    """The partials of each frame, as (frame, amplitudes from partial 1 on)."""
    words, _, speed, frames, _, delay, clock = FRAMES[wave_number]
    take = Take(x, delay, clock * 1e-6)
    partials = shown(words, speed)
    steps = {}
    for k in range(STEPS):
        steps.setdefault(frame_of(k, frames), []).append(k)
    # Skip the start of a step, where the frame before still plays to its end.
    lead = max(2900, int(words * 2048 / speed) + 900)
    out = []
    for frame, held in steps.items():
        size, most = (7000 if len(held) < 2 else 7400, 3) if words < 1300 else (14_080, 2)
        window = np.hanning(size)
        f = np.fft.rfftfreq(size, 1 / CHIP)
        band = (f > LOW) & (f < HIGH)
        first = int(STEP * CHIP * held[0]) + lead
        last = int(STEP * CHIP * (held[-1] + 1)) - 450
        count = max(1, min(most, (last - first) // size))
        gram = right = 0
        for start in np.linspace(0, max(0, last - first - size), count):
            n = np.arange(size) + first + int(start)
            heard = split(np.fft.rfft(take.at(n) * window)[band])
            b = played(n, words, speed, partials) * window
            made = np.concatenate([split(np.fft.rfft(b.real)[:, band]), split(-np.fft.rfft(b.imag)[:, band])])
            gram = gram + made @ made.T
            right = right + made @ heard
        a = solve(gram, right, 1e-5)
        amplitudes = np.zeros(words // 2 + 1, complex)
        amplitudes[partials] = a[: len(partials)] + 1j * a[len(partials) :]
        out.append((frame, amplitudes))
    return out


def write_frames(old, solved, wave_number):
    """The file `old` with the solved frames in it."""
    words, cycles, speed, _, before, _, _ = FRAMES[wave_number]
    size = CYCLE * cycles
    file = np.fft.rfft(old.reshape(-1, size)) / (size / 2)
    new = {}
    for frame, a in solved:
        row = np.zeros(size // 2 + 1, complex)
        row[: len(a)] = a
        if words % 2 == 0:
            row[words // 2] = row[words // 2].real
        new[frame + before] = row
    # Every recording is as loud as it can be, so the level comes from the old file.
    power = lambda rows: sum((abs(r[1:]) ** 2).sum() for r in rows)
    gain = np.sqrt(power(file[i] for i in new) / power(new.values()))
    # Partials above what can be heard come from the old file, moved and turned up to fit.
    top = min(int(19_300 / (speed / 2048 * CHIP / words)), words // 2)
    for i, row in new.items():
        ours, theirs = row[1 : top + 1], file[i][1 : top + 1]
        cross = ours * theirs.conj()
        fine = 8 * words
        match = np.fft.irfft(np.r_[0, cross / (abs(cross) + 1e-15) * np.sqrt(abs(cross))], fine)
        shift = match.argmax() / fine
        half = slice(top // 2, top)
        level = np.sqrt((abs(ours[half]) ** 2).sum() / ((abs(theirs[half]) ** 2).sum() + 1e-15))
        h = np.arange(size // 2 + 1)
        empty = (h > top) & (row == 0)
        row[empty] = (file[i] * np.exp(2j * np.pi * h * shift) * min(level, 2 / gain))[empty]
    for i, row in new.items():
        file[i] = row * gain
    return np.fft.irfft(file * (size / 2), size).ravel()


# Loops: each step plays a longer or shorter end of the same words


def solve_loop(x, wave_number):
    """The words up to the end of the loop, and two after it."""
    shortest, slowest, cut, _, extra, delay, lengths, speeds = LOOPS[wave_number]
    up = 2.0 ** ((STEPS - 1 - np.arange(STEPS)) * 127 / 8192)
    lengths = np.floor(shortest * up + 0.5).astype(int) + np.array([int(c) - 4 for c in lengths])
    speeds = np.round(slowest * up).astype(int) + np.array([int(c) - 4 for c in speeds])
    take, size = Take(x, delay), 8192
    window, n = np.hanning(size), np.arange(size)
    f = np.fft.rfftfreq(size, 1 / CHIP)
    band = (f > LOW) & (f < HIGH)
    spectrum = lambda y: split(np.fft.rfft(y * window)[..., band])
    heard = [spectrum(take.at(n + int(STEP * CHIP * k) + 1400)) for k in range(STEPS)]

    def places(k, place):
        at = (n * speeds[k] / 2048 + place) % (lengths[k] + extra)
        i = at.astype(int)
        return i, at - i

    def made_by_each_word(k, place):
        i, f = places(k, place)
        m = np.zeros((lengths[k] + 2, size))
        m[i, n] += 1 - f
        m[i + 1, n] += f
        return spectrum(m)

    def error(k, words, place):
        i, f = places(k, place)
        end = words[-lengths[k] - 2 :]
        return ((heard[k] - spectrum(end[i] * (1 - f) + end[i + 1] * f)) ** 2).sum()

    def find_place(k, words):
        """The word at which the window of a step starts."""
        length = lengths[k]
        q = np.fft.fftfreq(length)
        low = (abs(q) < 0.3) & (q != 0)
        cross = np.fft.fft(alone[k]) * np.fft.fft(words[-length - 2 : -2]).conj() * low
        z = np.roll(np.fft.ifft(cross).real[::-1], 1)
        peaks = np.flatnonzero((z >= np.roll(z, 1)) & (z >= np.roll(z, -1)))
        peaks = peaks[np.argsort(-z[peaks])][:8]
        best, place = min((error(k, words, p + d), p + d) for p in peaks for d in np.arange(-0.8, 0.81, 0.2))
        for by in (0.1, 0.04, 0.015):
            while True:
                e, p = min((error(k, words, place + d), place + d) for d in (-by, by))
                if e >= best:
                    break
                best, place = e, p
        return place, best / (heard[k] @ heard[k])

    # Each step alone gives its loop, but not where the loop starts.
    alone = []
    for k in range(STEPS):
        made = made_by_each_word(k, 0.0)
        made = made if extra else made[:-1]
        alone.append(solve(made @ made.T, made @ heard[k], 3e-5)[: lengths[k]])
    words = np.roll(alone[0], -cut)
    words = np.r_[words, words[:2]]
    # All together give the words, once the places are known.
    for rounds in range(3):
        found = [find_place(k, words) for k in range(STEPS)]
        left = np.array([e for _, e in found])
        weight = 1 / np.maximum(left, np.percentile(left, 40)) if rounds else np.ones(STEPS)
        weight /= weight.max()
        gram, right = np.zeros((len(words),) * 2), np.zeros(len(words))
        for k, (place, _) in enumerate(found):
            made = made_by_each_word(k, place)
            end = slice(len(words) - len(made), None)
            gram[end, end] += weight[k] * made @ made.T
            right[end] += weight[k] * made @ heard[k]
        words = solve(gram, right, 1e-5)
    return words


def write_vowels(rom, solved):
    """VOWELS was sampled anew for each zone, with the formants in place. So the recording only
    tells about middle C, and that zone goes into the ROM itself. A file would change them all."""
    length = FRAMES[VOWELS][0]
    solved = {VOWELS_START + frame * length: np.fft.irfft(a * length / 2, length) for frame, a in solved}
    old = np.concatenate([rom[at : at + length] / 32768.0 for at in solved])
    new = np.concatenate(list(solved.values()))
    gain = min(old.std() / new.std(), 0.98 / abs(new).max())
    for at, words in solved.items():
        rom[at : at + length] = np.round(words * gain * 32768)


def resample(words, size):
    f = np.fft.rfft(words) * size / len(words)
    out = np.zeros(size // 2 + 1, complex)
    out[: len(f)] = f
    if len(words) % 2 == 0:
        out[len(words) // 2] /= 2
    return np.fft.irfft(out, size)


def write_loop(old, words, wave_number):
    """The file has the last loops of the shortest length."""
    shortest, _, _, cycles, *_ = LOOPS[wave_number]
    size, length = CYCLE * cycles, int(shortest)
    file = np.fft.rfft(old.reshape(-1, size))[:, : length // 2 + 1]
    end = np.fft.irfft(file * length / size, length).ravel()
    words = words[:-2][-len(end) :]
    end[-len(words) :] = words * abs(end[-len(words) :]).max() / abs(words).max()
    return np.concatenate([resample(loop, size) for loop in end.reshape(-1, length)])


# Drums


def solve_drum(x, number):
    length, speeds, delays, gain = DRUMS[number]
    diagonal, beside, right = np.full(length, 1e-5), np.zeros(length), np.zeros(length)
    # The kit in tune comes first, then the same an octave lower.
    for second, speed, delay, level in zip((number, number + 8), speeds, delays, (gain, 1.0)):
        n = np.arange(min(int(CHIP * 0.38), length * 2048 // speed - 3))
        heard = Take(x[second * RATE : (second + 1) * RATE], delay).at(n) / level
        i, f = n * speed >> 11, (n * speed & 2047) / 2048
        np.add.at(diagonal, i, (1 - f) ** 2)
        np.add.at(diagonal, i + 1, f**2)
        np.add.at(beside, i, f * (1 - f))
        np.add.at(right, i, (1 - f) * heard)
        np.add.at(right, i + 1, f * heard)
    # Each word only meets the ones beside it.
    for i in range(1, length):
        part = beside[i - 1] / diagonal[i - 1]
        diagonal[i] -= part * beside[i - 1]
        right[i] -= part * right[i - 1]
    words = np.zeros(length)
    for i in reversed(range(length)):
        words[i] = (right[i] - (beside[i] * words[i + 1] if i + 1 < length else 0)) / diagonal[i]
    return words


# Files


def decode(mp3):
    command = ["ffmpeg", "-loglevel", "error", "-i", "pipe:0", "-ac", "1", "-ar", str(RATE), "-f", "f32le", "pipe:1"]
    done = subprocess.run(command, input=mp3, capture_output=True, check=False)
    if done.returncode or not done.stdout:
        sys.exit(f"ffmpeg cannot read a recording: {done.stderr.decode(errors='replace').strip()}")
    return np.frombuffer(done.stdout, "<f4").astype(float)


def read_recordings(path):
    """The MP3 files by the number of their wave."""
    if path.is_dir():
        files = {p.name: p.read_bytes for p in path.rglob("*.mp3")}
    else:
        archive = zipfile.ZipFile(path)
        files = {n.rsplit("/", 1)[-1]: (lambda n=n: archive.read(n)) for n in archive.namelist() if n.endswith(".mp3")}
    found = {int(m[1]): read for name, read in files.items() if (m := re.search(r"- (\d\d) ", name))}
    missing = sorted({DRUM_KIT, *FRAMES, *LOOPS} - set(found))
    if missing:
        sys.exit(f"{path} has no recording of these waves: {missing}")
    return found


def read_wav(data):
    with wave.open(io.BytesIO(data)) as w:
        if (w.getsampwidth(), w.getnchannels()) != (2, 1):
            sys.exit("the export has files of another kind; use one that Gizmo wrote")
        return np.frombuffer(w.readframes(w.getnframes()), "<i2") / 32768


def float_wav(x):
    data = x.astype("<f4").tobytes()
    form = struct.pack("<HHIIHHH", 3, 1, CHIP, CHIP * 4, 4, 32, 0)
    return struct.pack("<4sI4s4sI", b"RIFF", 50 + len(data), b"WAVE", b"fmt ", 18) + form + struct.pack(
        "<4sII4sI", b"fact", 4, len(x), b"data", len(data)
    ) + data


def make(job):
    """Solves one wave or drum and gives its new file."""
    number, drum, mp3, old = job
    x, start = decode(mp3), time.monotonic()
    if drum is not None:
        new = solve_drum(x, drum)
    elif number in LOOPS:
        new = write_loop(old, solve_loop(x, number), number)
    elif number == VOWELS:
        new = solve_frames(x, number)
    else:
        new = write_frames(old, solve_frames(x, number), number)
    return number, drum, new, time.monotonic() - start


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("recordings", type=Path, help="zip or folder with the MP3 files")
    parser.add_argument("export", type=Path, help="zip from EXPORT ZIP, made with the built-in ROM")
    parser.add_argument("output", type=Path, help="zip to write, for CHOOSE ZIP")
    parser.add_argument("-j", "--jobs", type=int, default=min(os.cpu_count() or 1, 8), help="waves at a time")
    options = parser.parse_args()
    if not shutil.which("ffmpeg"):
        sys.exit("ffmpeg is needed to read the MP3 files")
    if options.output.exists():
        sys.exit(f"{options.output} exists already")
    recordings = read_recordings(options.recordings)
    export = zipfile.ZipFile(options.export)
    names = {}
    for name in export.namelist():
        # 04_LONG_GONG_2.wav, 12+20_REZ_LOOPS_2.wav, 03-1_FIZDRUMS.wav
        if m := re.fullmatch(r"(?:.*/)?waves/(\d\d)(?:-(\d))?[^/]*\.wav", name):
            names[int(m[1]), int(m[2]) - 1 if m[2] else None] = name
    wanted = [(n, None) for n in (12, *LOOPS, *(n for n in FRAMES if n != 12))]
    wanted += [(DRUM_KIT, d) for d in range(len(DRUMS))]
    if missing := [key for key in wanted if key not in names]:
        sys.exit(f"{options.export} is no export of Gizmo, or lacks files: {missing}")

    # The slow ones come first.
    jobs = ((n, d, recordings[n](), read_wav(export.read(names[n, d]))) for n, d in wanted)
    files, drums, vowels = {}, {}, []
    with multiprocessing.get_context("spawn").Pool(options.jobs) as pool:
        for done, (number, drum, new, seconds) in enumerate(pool.imap_unordered(make, jobs), 1):
            if number == VOWELS:
                vowels = new
            elif drum is None:
                files[names[number, None]] = new
            else:
                drums[names[number, drum]] = new
            label = names[number, drum].rsplit("/", 1)[-1]
            print(f"{done:2} of {len(wanted)}  {label}  {seconds:.0f} s", flush=True)
    # The kit has one level; the files have half of the ROM's.
    loudest = max(abs(d).max() for d in drums.values())
    files |= {name: d * 0.49 / loudest for name, d in drums.items()}

    # Gizmo takes a wave that has no file from this one.
    rom_name = next(name for name in export.namelist() if name.endswith("wave-rom.bin"))
    rom = np.frombuffer(export.read(rom_name), ">i2").copy()
    write_vowels(rom, vowels)

    # Under another name until it is whole.
    part = options.output.with_name(options.output.name + ".part")
    with zipfile.ZipFile(part, "w", zipfile.ZIP_DEFLATED) as out:
        for name in export.namelist():
            if name == rom_name:
                out.writestr(name, rom.tobytes())
            elif name in files:
                out.writestr(name, float_wav(files[name]))
            elif name != names[VOWELS, None]:
                out.writestr(name, export.read(name))
    part.replace(options.output)
    print(f"wrote {options.output}")


if __name__ == "__main__":
    main()
