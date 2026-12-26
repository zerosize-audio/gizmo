//! The output converter: the DAC half of an AKM stereo codec of 1997, AK4520A or
//! AK4522, and the capacitor behind it.
//!
//! The figures are those of the two datasheets, which agree on the DAC. Its
//! interpolation filter was also found in recordings of a real Fizmo; see
//! `docs/ARCHITECTURE.md`. A converter's output is continuous in time, so [`Dac`]
//! gives it at any moment between samples. That makes it the resampler to the
//! host's rate as well.

use std::f64::consts::{PI, TAU};

use crate::machine::SAMPLE_RATE;

/// Samples after a moment that the output there depends on.
pub const AHEAD: usize = TAPS / 2;
/// Samples that [`Dac::output`] looks at.
pub const TAPS: usize = 80;
/// Steps between two samples in the table; what lies between them is interpolated.
const PHASES: usize = 512;
const LINE: usize = 128;

/// Largest value of the 20-bit words that the chip takes.
const FULL_SCALE: f32 = 524_288.0;
/// Dynamic range, A-weighted, in dB below a sine at full scale.
pub const DYNAMIC_RANGE: f64 = 100.0;
/// What A-weighting takes off white noise up to half the sample rate, in dB.
const A_WEIGHTING: f64 = 2.5;
/// Distortion of a sine at full scale, in dB. With the noise it makes the 90 dB
/// of S/(N+D).
pub const DISTORTION: f64 = -90.8;
/// Lowest frequency that Ensoniq gives for the instrument, in Hz.
pub const LOW_END: f64 = 2.0;

/// Every second tap of the 47-tap half-band filter that doubles the sample rate,
/// from the centre out; the others are 0, and 0.5 in the centre. It is the
/// equiripple filter for the datasheet's figures: 0.06 dB of ripple up to 20 kHz,
/// 6 dB down at 22.05 kHz and at least 43 dB from 24.1 kHz.
const HALF_BAND: [f64; 12] = [
    0.317_566_17,
    -0.103_886_13,
    0.060_021_24,
    -0.040_478_07,
    0.029_128_14,
    -0.021_571_28,
    0.016_135_85,
    -0.012_049_25,
    0.008_894_01,
    -0.006_430_68,
    0.004_508_09,
    -0.005_191_26,
];

/// Zeroth-order modified Bessel function, for the Kaiser window.
fn bessel(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..40 {
        term *= (x / 2.0 / f64::from(k)).powi(2);
        sum += term;
    }
    sum
}

/// The filter's answer to one sample, `PHASES` values a sample, `TAPS` samples long.
///
/// Behind the doubled rate comes a plain low-pass at half the host's rate, or at
/// 44.1 kHz, where the filter's own range ends. It keeps what the host cannot carry
/// from folding back.
fn answer(rate: f64) -> Vec<f64> {
    let native = f64::from(SAMPLE_RATE);
    let edge = rate.min(2.0 * native) / native;
    // What the half-band filter leaves of the length.
    let half = AHEAD as f64 - 11.5;
    let window = |t: f64| bessel(8.3 * (1.0 - (t / half).powi(2)).max(0.0).sqrt()) / bessel(8.3);
    let low_pass = |i: isize| {
        let t = i as f64 / PHASES as f64;
        if t.abs() >= half {
            0.0
        } else if i == 0 {
            edge
        } else {
            (PI * edge * t).sin() / (PI * t) * window(t)
        }
    };
    let length = TAPS * PHASES;
    let plain: Vec<f64> = (0..=length)
        .map(|i| low_pass(i as isize - length as isize / 2))
        .collect();
    let at = |i: isize| usize::try_from(i).ok().and_then(|i| plain.get(i));
    (0..=length as isize)
        .map(|i| {
            let sides = HALF_BAND.iter().enumerate().map(|(k, tap)| {
                // These lie at odd halves of a sample.
                let away = (2 * k as isize + 1) * PHASES as isize / 2;
                tap * (at(i - away).unwrap_or(&0.0) + at(i + away).unwrap_or(&0.0))
            });
            0.5 * plain[i as usize] + sides.sum::<f64>()
        })
        .collect()
}

pub struct Dac {
    /// Weights of the samples, oldest first, for every phase and one more.
    table: Box<[[f32; TAPS]]>,
    /// The last samples as converted, twice, so that any stretch is in one piece.
    line: [[f32; 2 * LINE]; 2],
    at: usize,
    noise: f32,
    seed: u64,
    cubic: f32,
    /// Charge of the output capacitors, and how fast they follow.
    charge: [f32; 2],
    leak: f32,
}

impl Dac {
    /// A converter whose output is read `rate` times a second.
    #[must_use]
    pub fn new(rate: f64) -> Self {
        let answer = answer(rate);
        let table = (0..=PHASES)
            .map(|p| std::array::from_fn(|k| answer[(TAPS - 1 - k) * PHASES + p] as f32))
            .collect();
        let sine = 0.5_f64.sqrt();
        let floor = sine * 10_f64.powf((A_WEIGHTING - DYNAMIC_RANGE) / 20.0);
        Self {
            table,
            line: [[0.0; 2 * LINE]; 2],
            at: 0,
            // Four even random numbers of width 1 add up to a third in power.
            noise: (floor * 3_f64.sqrt()) as f32,
            seed: 0x9E37_79B9_7F4A_7C15,
            // A sine cubed has a quarter of its height in the third harmonic.
            cubic: (4.0 * 10_f64.powf(DISTORTION / 20.0)) as f32,
            charge: [0.0; 2],
            leak: (1.0 - (-TAU * LOW_END / rate).exp()) as f32,
        }
    }

    /// Forgets everything that was converted.
    pub fn reset(&mut self) {
        self.line = [[0.0; 2 * LINE]; 2];
        self.charge = [0.0; 2];
    }

    fn hiss(&mut self) -> f32 {
        // Xorshift; its four words of 16 bits are close to a normal distribution.
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        let sum: u32 = (0..4)
            .map(|n| (self.seed >> (16 * n)) as u32 & 0xFFFF)
            .sum();
        (sum as f32 / 65_536.0 - 2.0) * self.noise
    }

    /// Takes the next sample.
    #[inline]
    pub fn push(&mut self, x: [f32; 2]) {
        self.at = (self.at + 1) % LINE;
        for (c, x) in x.into_iter().enumerate() {
            // The chip leaves out the last 4 bits of the ESP2's 24.
            let word = (x * FULL_SCALE).floor() / FULL_SCALE;
            let y = word + self.hiss();
            self.line[c][self.at] = y;
            self.line[c][self.at + LINE] = y;
        }
    }

    /// The output `t` (0 to 1) after the sample that was pushed `AHEAD + back`
    /// samples before the last one. `back` is at most `LINE - TAPS`.
    #[inline]
    pub fn output(&mut self, back: usize, t: f32) -> [f32; 2] {
        let place = t * PHASES as f32;
        let phase = (place as usize).min(PHASES - 1);
        let part = place - phase as f32;
        let (a, b) = (&self.table[phase], &self.table[phase + 1]);
        let mut weights = [0.0; TAPS];
        for (w, (a, b)) in weights.iter_mut().zip(a.iter().zip(b)) {
            *w = a + (b - a) * part;
        }
        let from = self.at + LINE + 1 - TAPS - back;
        std::array::from_fn(|c| {
            let x: &[f32; TAPS] = self.line[c][from..from + TAPS]
                .try_into()
                .expect("length matches");
            // In eight lanes, which the compiler turns into vectors.
            let mut sums = [0.0_f32; 8];
            for (x, w) in x.as_chunks::<8>().0.iter().zip(weights.as_chunks::<8>().0) {
                for (sum, (x, w)) in sums.iter_mut().zip(x.iter().zip(w)) {
                    *sum += x * w;
                }
            }
            let y: f32 = sums.iter().sum();
            let y = y + self.cubic * y * y * y;
            let out = y - self.charge[c];
            self.charge[c] += self.leak * out;
            out
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NATIVE: f64 = SAMPLE_RATE as f64;
    const RATES: [f64; 3] = [44_100.0, 48_000.0, 96_000.0];

    /// Converts a tone and reads a second of the output at `rate`, once it has settled.
    fn convert(freq: f64, level: f64, rate: f64, exact: bool) -> Vec<f64> {
        let mut dac = Dac::new(rate);
        if exact {
            (dac.noise, dac.cubic) = (0.0, 0.0);
        }
        let settle = rate as usize / 2;
        let (mut n, mut at) = (0.0, 1.0);
        let mut out = vec![];
        for i in 0..settle + rate as usize {
            while at >= 1.0 {
                dac.push([(level * (n * freq / NATIVE * TAU).sin()) as f32; 2]);
                (n, at) = (n + 1.0, at - 1.0);
            }
            let y = dac.output(0, at as f32);
            at += NATIVE / rate;
            if i >= settle {
                out.push(f64::from(y[0]));
            }
        }
        out
    }

    /// Level of a partial with a whole number of periods in `x`, in dB.
    fn partial(x: &[f64], freq: f64) -> f64 {
        let turn = TAU * freq / x.len() as f64;
        let (re, im) = x.iter().enumerate().fold((0.0, 0.0), |(re, im), (i, x)| {
            let (sin, cos) = (turn * i as f64).sin_cos();
            (re + x * cos, im + x * sin)
        });
        20.0 * (2.0 * re.hypot(im) / x.len() as f64).log10()
    }

    /// Power of what is left of `x` without these partials, in dB below a full sine.
    fn rest(x: &[f64], partials: &[f64]) -> f64 {
        let all = x.iter().map(|x| x * x).sum::<f64>() / x.len() as f64;
        let tones: f64 = partials
            .iter()
            .map(|f| 10_f64.powf(partial(x, *f) / 10.0) / 2.0)
            .sum();
        10.0 * (2.0 * (all - tones)).log10()
    }

    #[test]
    fn the_response_is_that_of_the_datasheet_at_every_rate() {
        for rate in RATES {
            let level = |f: f64| partial(&convert(f, 0.5, rate, true), f) + 6.0206;
            let steps = (1..=39).map(|k| level(f64::from(k) * 500.0));
            let (low, high) = steps.fold((9.0_f64, -9.0_f64), |(l, h), x| (l.min(x), h.max(x)));
            println!("{rate}: {low:.3} to {high:.3} dB up to 19.5 kHz");
            assert!(low > -0.07 && high < 0.07, "{rate}: {low} to {high}");
            // The ripple is there, and not only its limits.
            assert!(low < -0.05 && high > 0.05, "{rate}: {low} to {high}");
            assert!((level(1_761.0) - 0.057).abs() < 0.01);
            assert!((level(3_523.0) + 0.054).abs() < 0.01);
        }
        let edge = partial(&convert(22_050.0 - 50.0, 0.5, 96_000.0, true), 22_000.0) + 6.0206;
        assert!((-6.5..-5.0).contains(&edge), "{edge} dB at 22 kHz");
        let bass = partial(&convert(2.0, 0.5, 48_000.0, true), 2.0) + 6.0206;
        assert!((bass + 3.0).abs() < 0.2, "{bass} dB at 2 Hz");
    }

    #[test]
    fn images_are_as_far_down_as_the_filter_puts_them() {
        // A tone at 18 kHz has its image at 26.1 kHz.
        let level = |rate: f64, f: f64| partial(&convert(18_000.0, 0.5, rate, true), f) + 6.0206;
        let image = level(96_000.0, 26_100.0);
        println!("image at 96 kHz: {image:.1} dB");
        assert!((-60.0..-43.0).contains(&image), "{image}");
        // Other hosts cannot carry it. It must not come back as another tone.
        for (rate, folded) in [(44_100.0, 17_999.0), (48_000.0, 21_900.0)] {
            let folded = level(rate, folded);
            println!("folded at {rate}: {folded:.1} dB");
            assert!(folded < -85.0, "{rate}: {folded}");
        }
        // Above 44.1 kHz, where the filter's range ends, there is nothing.
        assert!(partial(&convert(3_000.0, 0.5, 96_000.0, true), 47_100.0) < -90.0);
    }

    #[test]
    fn noise_and_distortion_are_those_of_the_datasheet() {
        // IEC 61672, over the 20 kHz that the datasheet measures.
        let a = |f: f64| {
            let f2 = f * f;
            let low = ((f2 + 107.7_f64.powi(2)) * (f2 + 737.9_f64.powi(2))).sqrt();
            let ends = (f2 + 20.6_f64.powi(2)) * (f2 + 12_194.0_f64.powi(2));
            1.2589 * 12_194.0_f64.powi(2) * f2 * f2 / (ends * low)
        };
        for rate in RATES {
            let x = convert(1_000.0, 0.001, rate, false);
            // Bands of 1 Hz, every 50 Hz.
            let bands = (1..400).map(|k| f64::from(k) * 50.0 + 7.0);
            let power: f64 = bands
                .map(|f| (10_f64.powf(partial(&x, f) / 10.0)) * a(f).powi(2) * 50.0)
                .sum();
            let range = -10.0 * power.log10();

            let x = convert(1_000.0, 0.9999, rate, false);
            let third = partial(&x, 3_000.0);
            let second = partial(&x, 2_000.0);
            // Images above the 20 kHz that the datasheet measures do not count.
            let images = [1_000.0, 43_100.0, 45_100.0];
            let all = rest(&x, &images[..if rate > 90_000.0 { 3 } else { 1 }]);
            println!(
                "{rate}: range {range:.1} dB(A), third {third:.1}, second {second:.1}, S/(N+D) {:.1}",
                -all
            );
            assert!((range - DYNAMIC_RANGE).abs() < 1.0, "{rate}: {range}");
            assert!((third - DISTORTION).abs() < 0.5, "{rate}: {third}");
            assert!(second < -110.0, "{rate}: {second}");
            assert!((all + 90.0).abs() < 0.5, "{rate}: {all}");
        }
    }

    #[test]
    fn words_have_20_bits_and_the_channels_their_own_noise() {
        let mut dac = Dac::new(NATIVE);
        dac.push([0.1; 2]);
        let [l, r] = [0, 1].map(|c| dac.line[c][dac.at]);
        assert_ne!(l, r);
        dac.noise = 0.0;
        for x in [0.1_f32, -0.1, 1.0 / 8_388_608.0, -1.0 / 8_388_608.0] {
            dac.push([x; 2]);
            let word = dac.line[0][dac.at] * FULL_SCALE;
            assert_eq!(word, word.trunc());
            assert!((0.0..1.0).contains(&(x * FULL_SCALE - word)));
        }
    }
}
