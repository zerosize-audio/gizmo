//! From the instrument's samples to the host's: through the resampler or, if the
//! user wants, through the emulated converter, which does the same job.

use gizmo_core::dac::{AHEAD, Dac, TAPS};

use crate::resampler::{NATIVE_RATE, Resampler};

/// Seconds for changing from one to the other.
const FADE: f64 = 0.02;
const RAW: usize = 128;

/// The instrument's last samples. The converter's filter has to see `AHEAD`
/// samples more than the resampler, which therefore gets them later.
struct Line {
    dac: Dac,
    raw: [[f32; 2]; RAW],
    /// Where the next sample goes.
    next: usize,
    /// Samples the resampler has not had yet.
    held: usize,
    converting: bool,
}

impl Line {
    fn fetch(&mut self, source: &mut impl FnMut() -> [f32; 2]) {
        let x = source();
        self.raw[self.next] = x;
        self.next = (self.next + 1) % RAW;
        self.held += 1;
        if self.converting {
            self.dac.push(x);
        }
    }

    /// The next sample for the resampler.
    fn take(&mut self, source: &mut impl FnMut() -> [f32; 2]) -> [f32; 2] {
        if self.converting {
            while self.held <= AHEAD {
                self.fetch(source);
            }
        } else if self.held == 0 {
            self.fetch(source);
        }
        let x = self.raw[(self.next + RAW - self.held) % RAW];
        self.held -= 1;
        x
    }

    /// Starts the converter in the middle of the sound.
    fn convert(&mut self, source: &mut impl FnMut() -> [f32; 2]) {
        self.converting = true;
        self.dac.reset();
        for back in (1..=TAPS + 4).rev() {
            self.dac.push(self.raw[(self.next + RAW - back) % RAW]);
        }
        while self.held < AHEAD {
            self.fetch(source);
        }
    }
}

pub struct Output {
    resampler: Resampler,
    line: Line,
    /// Share of the converter, 0 to 1.
    mix: f32,
    step: f32,
}

impl Output {
    #[must_use]
    pub fn new(rate: f64) -> Self {
        Self {
            resampler: Resampler::new(NATIVE_RATE, rate),
            line: Line {
                dac: Dac::new(rate),
                raw: [[0.0; 2]; RAW],
                next: 0,
                held: 0,
                converting: false,
            },
            mix: 0.0,
            step: (1.0 / (FADE * rate)) as f32,
        }
    }

    /// Forgets the sound so far and starts with the converter on or off.
    pub fn reset(&mut self, dac: bool) {
        self.resampler.reset();
        self.line.raw = [[0.0; 2]; RAW];
        self.line.dac.reset();
        self.line.converting = dac;
        self.line.held = if dac { AHEAD } else { 0 };
        self.mix = if dac { 1.0 } else { 0.0 };
    }

    /// Samples that were taken from the source and not yet played.
    #[must_use]
    pub const fn held(&self) -> usize {
        self.line.held
    }

    /// The next sample for the host.
    #[inline]
    pub fn pull(&mut self, dac: bool, mut source: impl FnMut() -> [f32; 2]) -> [f32; 2] {
        if dac && !self.line.converting {
            self.line.convert(&mut source);
        }
        let plain = self.resampler.pull(|| self.line.take(&mut source));
        if !self.line.converting {
            return plain;
        }
        // Both are read at the same moment, `behind` samples ago for the resampler.
        let behind = self.resampler.behind();
        let whole = behind.ceil();
        let back = self.line.held + whole as usize - AHEAD;
        let converted = self.line.dac.output(back, (whole - behind) as f32);
        self.mix = if dac {
            (self.mix + self.step).min(1.0)
        } else {
            (self.mix - self.step).max(0.0)
        };
        self.line.converting = dac || self.mix > 0.0;
        [0, 1].map(|c| plain[c] + (converted[c] - plain[c]) * self.mix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATES: [f64; 5] = [44_100.0, 48_000.0, 88_200.0, 96_000.0, 192_000.0];

    fn tone(n: usize) -> [f32; 2] {
        let x = (n as f64 * 997.0 / NATIVE_RATE * std::f64::consts::TAU).sin();
        [0.5 * x as f32, -0.25 * x as f32]
    }

    /// Noise with all 24 bits in use.
    fn noise(n: usize) -> [f32; 2] {
        let x = (n as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        [x >> 40, x >> 8 & 0xFF_FFFF].map(|v| v as f32 / 8_388_608.0 - 1.0)
    }

    /// Plays `len` samples; `dac` says when the converter is on.
    fn play(
        rate: f64,
        len: usize,
        dac: impl Fn(usize) -> bool,
        x: fn(usize) -> [f32; 2],
    ) -> Vec<[f32; 2]> {
        let mut out = Output::new(rate);
        out.reset(dac(0));
        let mut n = 0;
        let mut source = || {
            n += 1;
            x(n - 1)
        };
        (0..len).map(|i| out.pull(dac(i), &mut source)).collect()
    }

    #[test]
    fn off_is_the_resampler_alone_to_the_last_bit() {
        for rate in RATES {
            let mut resampler = Resampler::new(NATIVE_RATE, rate);
            let mut n = 0;
            let plain: Vec<_> = (0..40_000)
                .map(|_| {
                    resampler.pull(|| {
                        n += 1;
                        noise(n - 1)
                    })
                })
                .collect();
            let bits =
                |x: &[[f32; 2]]| -> Vec<_> { x.iter().flatten().map(|x| x.to_bits()).collect() };
            assert!(bits(&play(rate, 40_000, |_| false, noise)) == bits(&plain));
            if rate == NATIVE_RATE {
                let source: Vec<_> = (0..40_000).map(noise).collect();
                assert!(bits(&plain) == bits(&source));
            }
            // Once on and off again it is the same again.
            let on = |i: usize| (10_000..20_000).contains(&i);
            let switched = play(rate, 40_000, on, noise);
            assert!(bits(&switched[..10_000]) == bits(&plain[..10_000]));
            assert!(bits(&switched[10_000..20_000]) != bits(&plain[10_000..20_000]));
            assert!(
                bits(&switched[25_000..]) == bits(&plain[25_000..]),
                "{rate}"
            );
        }
    }

    #[test]
    fn the_switch_neither_clicks_nor_moves_the_sound() {
        for rate in RATES {
            let len = rate as usize;
            // On and off a few times, also while it still fades.
            let at = |i: usize, s: f64| i >= (s * rate) as usize;
            let on =
                |i: usize| at(i, 0.2) && !at(i, 0.4) || at(i, 0.405) && !at(i, 0.6) || at(i, 0.61);
            let switched = play(rate, len, on, tone);
            let plain = play(rate, len, |_| false, tone);
            // The converter's ripple, 0.06 dB, is all that differs.
            let far = switched[100..]
                .iter()
                .zip(&plain[100..])
                .map(|(a, b)| (a[0] - b[0]).abs())
                .fold(0.0, f32::max);
            assert!(far < 0.006, "{rate}: {far}");
            // How sharply the sound turns; a click would turn more than either does by itself.
            // The converter's images do a little, where the rate can carry them.
            let bend = |x: &[[f32; 2]]| {
                x[1000..]
                    .windows(3)
                    .map(|w| (w[2][0] - 2.0 * w[1][0] + w[0][0]).abs())
                    .fold(0.0, f32::max)
            };
            let steady = bend(&plain).max(bend(&play(rate, len, |_| true, tone)));
            println!(
                "{rate}: {far:.5} apart, bend {} of {steady}",
                bend(&switched)
            );
            assert!(bend(&switched) < steady * 1.02 + 1e-4, "{rate}");
        }
    }

    #[test]
    fn a_sound_is_late_by_what_is_held() {
        for rate in RATES {
            let mut out = Output::new(rate);
            out.reset(true);
            let mut taken = 0;
            let on: Vec<_> = (0..4000)
                .map(|_| {
                    let x = out.pull(true, || {
                        taken += 1;
                        tone(taken - 1)
                    });
                    assert_eq!(out.held(), AHEAD);
                    x
                })
                .collect();
            // The first sample comes after the ones that are held.
            let late = AHEAD as f64 * rate / NATIVE_RATE;
            let off = play(rate, 4000, |_| false, tone);
            let peak =
                |x: &[[f32; 2]]| x.iter().position(|x| x[0].abs() > 0.05).expect("a tone") as f64;
            let moved = peak(&on) - peak(&off);
            assert!((moved - late).abs() <= 2.0, "{rate}: {moved}, not {late}");
        }
    }
}
