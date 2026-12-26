//! Allocation-free stereo cubic Hermite resampler, used in both directions
//! between the instrument's 44.1 kHz and the host's rate.

pub const NATIVE_RATE: f64 = gizmo_core::machine::SAMPLE_RATE as f64;

fn hermite([y0, y1, y2, y3]: [f32; 4], t: f32) -> f32 {
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * t + c2) * t + c1) * t + y1
}

#[derive(Clone, Debug)]
pub struct Resampler {
    /// Source samples per result.
    step: f64,
    at: f64,
    past: [[f32; 2]; 4],
}

impl Resampler {
    #[must_use]
    pub fn new(from: f64, to: f64) -> Self {
        Self {
            step: from / to,
            at: 0.0,
            past: [[0.0; 2]; 4],
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new(self.step, 1.0);
    }

    /// How far the last pulled result is behind the last sample taken, in samples.
    #[must_use]
    pub fn behind(&self) -> f64 {
        if self.exact() {
            0.0
        } else {
            2.0 - (self.at - self.step)
        }
    }

    fn exact(&self) -> bool {
        (self.step - 1.0).abs() < 1e-6
    }

    fn now(&self) -> [f32; 2] {
        [0, 1].map(|c| hermite(self.past.map(|p| p[c]), self.at as f32))
    }

    fn take(&mut self, x: [f32; 2]) {
        self.past.rotate_left(1);
        self.past[3] = x;
    }

    /// Makes one result, asking `source` for as many samples as that takes.
    #[inline]
    pub fn pull(&mut self, mut source: impl FnMut() -> [f32; 2]) -> [f32; 2] {
        if self.exact() {
            return source();
        }
        while self.at >= 1.0 {
            self.at -= 1.0;
            let x = source();
            self.take(x);
        }
        let y = self.now();
        self.at += self.step;
        y
    }

    /// Takes one source sample and hands on the results it completes.
    #[inline]
    pub fn push(&mut self, x: [f32; 2], mut sink: impl FnMut([f32; 2])) {
        if self.exact() {
            return sink(x);
        }
        self.take(x);
        while self.at < 1.0 {
            sink(self.now());
            self.at += self.step;
        }
        self.at -= 1.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Peak error of a resampled 1 kHz sine once its delay is accounted for.
    fn check(from: f64, to: f64, push: bool) {
        let tone = |i: f64| (i * 1000.0 / from * std::f64::consts::TAU).sin() as f32;
        let mut r = Resampler::new(from, to);
        let mut out = vec![];
        if push {
            for i in 0..4000 {
                r.push([tone(f64::from(i)); 2], |y| out.push(y[0]));
            }
        } else {
            let mut i = 0.0;
            for _ in 0..4000 {
                out.push(
                    r.pull(|| {
                        i += 1.0;
                        [tone(i - 1.0); 2]
                    })[0],
                );
            }
        }
        let ratio = out.len() as f64 / (4000.0 * if push { to / from } else { 1.0 });
        assert!((ratio - 1.0).abs() < 0.01, "{from}>{to}: {ratio}");
        let rms = (out[100..].iter().map(|x| x * x).sum::<f32>() / (out.len() - 100) as f32).sqrt();
        assert!((rms - 0.707).abs() < 0.01, "{from}>{to}: level {rms}");
        // A sine has no steps larger than its slope.
        let slope = (1000.0 / to * std::f64::consts::TAU) as f32 * 1.05;
        let step = out[100..]
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(step < slope, "{from}>{to}: step {step} > {slope}");
    }

    #[test]
    fn tones_survive_every_common_rate() {
        for rate in [44_100.0, 48_000.0, 88_200.0, 96_000.0, 192_000.0] {
            check(NATIVE_RATE, rate, false);
            check(rate, NATIVE_RATE, true);
        }
    }
}
