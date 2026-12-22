//! Tone of the generated waves.
//!
//! A few broad features per wave, set to resemble the instrument's: how bright
//! and how loud it is on its way through the frames, how steeply it falls off,
//! where it resonates, and the weight of even harmonics and of partials between
//! harmonics. They describe a sound as a synthesizer patch would. No partial
//! and no sample of the original is recorded here.

/// Points along a wave at which brightness and loudness are given.
const POINTS: usize = 9;

pub struct Shape {
    /// RMS level in the ROM, relative to full scale.
    pub loudness: f32,
    /// Exponent by which partials fall with frequency.
    tilt: f32,
    /// Level of the even harmonics, in dB.
    even: f32,
    /// Level of partials between the harmonics, in dB.
    between: f32,
    /// Steepness of the low-pass.
    slope: f32,
    /// Height in dB and width in octaves of the resonance.
    hump: [f32; 2],
    /// Low-pass corner, in octaves above the fundamental.
    cut: [f32; POINTS],
    /// Loudness, in dB.
    level: [f32; POINTS],
    /// Place of the resonance, in octaves above the fundamental.
    centre: [f32; 5],
}

fn along(points: &[f32], u: f32) -> f32 {
    let x = u.clamp(0.0, 1.0) * (points.len() - 1) as f32;
    let i = (x as usize).min(points.len() - 2);
    let t = x - i as f32;
    points[i] * (1.0 - t) + points[i + 1] * t
}

fn gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

impl Shape {
    /// Shape of a panel wave, for all but the plain ones and the drums.
    pub fn of(wave: usize) -> Option<&'static Self> {
        let index = match wave {
            4..=41 => wave - 4,
            43..=58 => wave - 5,
            _ => return None,
        };
        SHAPES.get(index)
    }

    /// Amplitudes `u` of the way through the wave (0..1), of the partials that
    /// lie at `n / cycles` times the fundamental.
    pub fn partials(&self, u: f32, cycles: f32, count: usize) -> impl Iterator<Item = f32> {
        let level = gain(along(&self.level, u));
        let (cut, centre) = (along(&self.cut, u), along(&self.centre, u));
        let (even, between) = (gain(self.even), gain(self.between));
        let [height, width] = [gain(self.hump[0]), self.hump[1]];
        let (tilt, slope) = (self.tilt, self.slope);
        (1..=count).map(move |n| {
            let h = n as f32 / cycles;
            let octave = h.log2();
            let kind = if (h - h.round()).abs() >= 0.02 {
                between
            } else if h.round() as u32 & 1 == 0 {
                even
            } else {
                1.0
            };
            let fall = (2.0 * slope * (octave - cut)).clamp(-60.0, 60.0).exp2();
            let body = (-tilt * octave).exp2() / (1.0 + fall).sqrt();
            level * kind * (body + height * (-((octave - centre) / width).powi(2)).exp())
        })
    }
}

#[rustfmt::skip]
const SHAPES: [Shape; 54] = [
    // 4: LONG GONG 2
    Shape { loudness: 0.34, tilt: 0.27, even: 1.0, between: -9.0, slope: 3.6, hump: [20.0, 0.61], cut: [0.99, 1.98, 1.9, 2.26, 2.32, 2.46, 2.44, 2.52, 2.53], level: [-26.0, -25.0, -25.0, -23.0, -26.0, -25.0, -28.0, -27.0, -27.0], centre: [0.01, -0.12, -0.12, 0.0, -0.02] },
    // 5: CHIME-X
    Shape { loudness: 0.44, tilt: -0.2, even: 0.0, between: -4.0, slope: 1.1, hump: [20.0, 0.29], cut: [-1.92, -0.99, 0.01, 0.1, 0.28, 1.31, 2.63, 2.75, 3.11], level: [-21.0, -19.0, -24.0, -26.0, -31.0, -32.0, -40.0, -39.0, -37.0], centre: [-0.32, 1.16, 1.7, 1.61, 1.68] },
    // 6: MIRROR-X
    Shape { loudness: 0.23, tilt: 0.92, even: 2.0, between: -29.0, slope: 11.6, hump: [-20.0, 1.27], cut: [0.68, -1.06, 0.21, 5.65, 0.87, 0.2, 0.22, 1.04, 1.61], level: [-3.0, -3.0, -3.0, -19.0, -14.0, 0.0, -9.0, -16.0, -15.0], centre: [2.35, 2.35, 2.94, 2.06, 2.91] },
    // 7: SPARKLERS
    Shape { loudness: 0.38, tilt: -0.94, even: -60.0, between: -5.0, slope: 2.1, hump: [-2.0, 0.54], cut: [0.41, 0.11, 1.26, 3.09, -1.54, -1.51, 2.73, -1.55, -2.0], level: [-22.0, -19.0, -31.0, -47.0, -3.0, -2.0, -40.0, 3.0, 3.0], centre: [3.97, 3.61, -0.01, 0.6, -1.21] },
    // 8: TUBULAR-X
    Shape { loudness: 0.3, tilt: -1.0, even: 12.0, between: 7.0, slope: 12.0, hump: [10.0, 0.4], cut: [3.34, 3.35, 3.33, 3.19, 3.16, 3.16, 3.03, 3.02, 3.15], level: [-43.0, -44.0, -42.0, -39.0, -38.0, -38.0, -38.0, -40.0, -38.0], centre: [4.59, 4.63, 4.66, 4.75, 4.84] },
    // 9: BELL XWAVE 3
    Shape { loudness: 0.43, tilt: 1.67, even: -4.0, between: 19.0, slope: 12.0, hump: [-19.0, 0.69], cut: [1.95, 0.76, 0.68, 2.99, 2.42, 2.15, 2.14, 2.17, 2.2], level: [-9.0, -6.0, -9.0, -6.0, -4.0, -1.0, -1.0, -5.0, -7.0], centre: [3.81, 3.7, 3.77, 3.73, 3.71] },
    // 10: BELL XWAVE 4
    Shape { loudness: 0.43, tilt: -0.45, even: 12.0, between: -60.0, slope: 8.5, hump: [20.0, 0.25], cut: [3.26, 3.5, 3.63, 3.4, 3.3, 3.27, 3.32, 3.06, 1.82], level: [-34.0, -35.0, -38.0, -34.0, -38.0, -37.0, -37.0, -39.0, -34.0], centre: [0.95, 0.96, 0.97, 0.99, 0.98] },
    // 11: MULTI BELL
    Shape { loudness: 0.37, tilt: 0.31, even: -11.0, between: 15.0, slope: 12.0, hump: [20.0, 0.56], cut: [4.47, 4.56, 4.04, 4.87, 4.89, 4.93, 4.91, 4.89, 4.95], level: [-17.0, -19.0, -24.0, -21.0, -18.0, -18.0, -19.0, -17.0, -16.0], centre: [-0.38, -0.22, 0.58, 0.82, 0.79] },
    // 12: REZ LOOPS-2
    Shape { loudness: 0.57, tilt: -0.67, even: -60.0, between: 9.0, slope: 5.0, hump: [20.0, 0.89], cut: [4.02, 4.03, 3.87, 3.45, 2.71, 2.95, 2.62, 1.61, 0.99], level: [-56.0, -54.0, -52.0, -48.0, -45.0, -45.0, -45.0, -47.0, -45.0], centre: [2.36, 1.55, 0.21, 0.33, -0.67] },
    // 13: FAT SQUAREZ
    Shape { loudness: 0.43, tilt: 0.87, even: 0.0, between: 4.0, slope: 6.6, hump: [5.0, 0.22], cut: [1.29, 1.77, 2.21, 2.63, 3.03, 3.48, 3.95, 4.09, 4.58], level: [-13.0, -15.0, -16.0, -18.0, -20.0, -23.0, -25.0, -28.0, -31.0], centre: [0.7, 1.67, 2.63, 3.56, 4.52] },
    // 14: SAW REZ SWEEP
    Shape { loudness: 0.34, tilt: 0.61, even: 0.0, between: -9.0, slope: 5.4, hump: [-5.0, 0.18], cut: [6.02, 4.93, 4.0, 3.36, 3.13, 2.91, 2.84, 2.74, 2.7], level: [-12.0, -9.0, -8.0, -6.0, -5.0, -5.0, -5.0, -5.0, -5.0], centre: [-0.67, 3.63, 2.82, 2.54, 2.46] },
    // 15: TRANS BOY
    Shape { loudness: 0.27, tilt: 0.56, even: 1.0, between: -1.0, slope: 8.7, hump: [7.0, 0.22], cut: [1.49, 1.77, 2.02, 2.6, 3.12, 3.4, 3.99, 4.16, 4.6], level: [-12.0, -13.0, -13.0, -16.0, -18.0, -21.0, -24.0, -27.0, -31.0], centre: [0.98, 1.33, 2.66, 3.57, 4.53] },
    // 16: QUITE ODD
    Shape { loudness: 0.46, tilt: 0.93, even: -42.0, between: -2.0, slope: 5.4, hump: [-18.0, 0.24], cut: [5.27, 5.47, 5.23, 4.87, 4.42, 4.21, 3.94, 3.84, 3.52], level: [-5.0, -5.0, -2.0, -5.0, -4.0, -3.0, -2.0, -3.0, -1.0], centre: [5.97, 4.92, 4.13, 3.61, 3.42] },
    // 17: STEPS REZ
    Shape { loudness: 0.23, tilt: 0.58, even: 0.0, between: -7.0, slope: 4.5, hump: [-9.0, 0.22], cut: [4.86, 5.03, 4.86, 4.38, 4.16, 3.92, 3.77, 3.69, 3.51], level: [-11.0, -10.0, -9.0, -8.0, -7.0, -6.0, -6.0, -5.0, -5.0], centre: [5.66, 4.69, 3.95, 3.54, 3.33] },
    // 18: REZ SWEEP
    Shape { loudness: 0.58, tilt: 1.21, even: -2.0, between: -53.0, slope: 12.0, hump: [-28.0, 1.16], cut: [5.74, 5.92, 5.61, 3.94, 3.58, 3.33, 3.27, 3.23, 3.22], level: [-2.0, -2.0, -2.0, -2.0, -1.0, -1.0, -1.0, -1.0, -1.0], centre: [2.35, 3.63, 3.18, 2.94, 2.91] },
    // 19: TINE XWAVE
    Shape { loudness: 0.34, tilt: -0.15, even: -4.0, between: -19.0, slope: 2.8, hump: [19.0, 1.04], cut: [3.94, 3.94, 3.94, 3.94, 3.94, 3.94, 3.94, 3.94, 3.94], level: [-22.0, -22.0, -22.0, -22.0, -22.0, -22.0, -22.0, -22.0, -22.0], centre: [0.96, 0.96, 0.96, 0.96, 0.96] },
    // 20: REZ POP ATAKS
    Shape { loudness: 0.57, tilt: -0.67, even: -60.0, between: 10.0, slope: 5.1, hump: [20.0, 0.91], cut: [4.03, 4.05, 3.88, 3.48, 2.73, 2.95, 2.51, 1.84, -2.0], level: [-57.0, -55.0, -53.0, -49.0, -46.0, -46.0, -44.0, -49.0, -47.0], centre: [2.38, 1.55, 0.28, -0.11, 0.07] },
    // 21: VOWELS
    Shape { loudness: 0.24, tilt: 0.94, even: 2.0, between: -21.0, slope: 2.2, hump: [-28.0, 0.91], cut: [2.57, 3.63, 4.04, 1.99, 1.3, 1.25, 0.6, -1.06, -0.48], level: [-3.0, -7.0, -10.0, -4.0, -6.0, -8.0, -3.0, -1.0, 0.0], centre: [3.15, 3.24, 3.44, 3.12, 3.29] },
    // 22: SYLLABLES
    Shape { loudness: 0.27, tilt: -0.24, even: 12.0, between: 14.0, slope: 3.4, hump: [-20.0, 2.2], cut: [3.01, -0.18, 0.8, 0.63, 0.24, 0.66, 2.17, 0.57, 0.64], level: [-29.0, -22.0, -19.0, -22.0, -18.0, -23.0, -28.0, -18.0, -18.0], centre: [4.77, 4.79, 2.88, 4.86, 1.22] },
    // 23: VODER-X
    Shape { loudness: 0.42, tilt: 0.2, even: -1.0, between: 2.0, slope: 1.9, hump: [9.0, 0.48], cut: [0.58, 0.48, 1.64, 2.13, 2.75, 2.48, 1.15, 0.39, 0.82], level: [-9.0, -14.0, -16.0, -18.0, -20.0, -21.0, -17.0, -16.0, -17.0], centre: [0.32, 0.04, 1.56, 1.35, 1.32] },
    // 24: TRANSWAVE AA
    Shape { loudness: 0.2, tilt: -0.35, even: -60.0, between: -12.0, slope: 6.6, hump: [-26.0, 0.85], cut: [1.24, 1.24, 1.24, 1.24, 1.24, 1.24, 1.24, 1.24, 1.24], level: [-4.0, -4.0, -4.0, -4.0, -4.0, -4.0, -4.0, -4.0, -4.0], centre: [3.45, 3.45, 3.45, 3.45, 3.45] },
    // 25: TRANSWAVE AH
    Shape { loudness: 0.23, tilt: -0.2, even: -60.0, between: -8.0, slope: 11.2, hump: [-27.0, 0.25], cut: [2.18, 2.18, 2.18, 2.18, 2.18, 2.18, 2.18, 2.18, 2.18], level: [-9.0, -9.0, -9.0, -9.0, -9.0, -9.0, -9.0, -9.0, -9.0], centre: [3.26, 3.26, 3.26, 3.26, 3.26] },
    // 26: TRANSWAVE EE
    Shape { loudness: 0.24, tilt: 2.2, even: 12.0, between: 7.0, slope: 11.2, hump: [-18.0, 0.34], cut: [7.42, 7.42, 7.42, 7.42, 7.42, 7.42, 7.42, 7.42, 7.42], level: [-47.0, -47.0, -47.0, -47.0, -47.0, -47.0, -47.0, -47.0, -47.0], centre: [3.39, 3.39, 3.39, 3.39, 3.39] },
    // 27: TRANSWAVE OO
    Shape { loudness: 0.23, tilt: -0.7, even: -60.0, between: 0.0, slope: 4.0, hump: [-18.0, 0.21], cut: [0.85, 0.85, 0.85, 0.85, 0.85, 0.85, 0.85, 0.85, 0.85], level: [-12.0, -12.0, -12.0, -12.0, -12.0, -12.0, -12.0, -12.0, -12.0], centre: [2.05, 2.05, 2.05, 2.05, 2.05] },
    // 28: HARMONIX
    Shape { loudness: 0.43, tilt: 3.5, even: -2.0, between: 6.0, slope: 9.6, hump: [-21.0, 1.19], cut: [-0.13, 0.53, 4.25, -0.05, 0.42, 5.99, 1.46, -0.15, 0.57], level: [-1.0, -3.0, -3.0, -1.0, -3.0, -4.0, -9.0, -1.0, 0.0], centre: [2.95, 2.64, 1.86, 2.05, 1.77] },
    // 29: BASS REZ 2
    Shape { loudness: 0.21, tilt: 0.41, even: 0.0, between: -60.0, slope: 2.6, hump: [-6.0, 0.35], cut: [3.67, 3.34, 3.13, 2.87, 2.7, 2.51, 2.43, 2.32, 2.26], level: [-8.0, -7.0, -7.0, -7.0, -7.0, -7.0, -7.0, -7.0, -8.0], centre: [4.4, 3.56, 2.95, 2.59, 2.39] },
    // 30: CYBORG
    Shape { loudness: 0.29, tilt: -1.0, even: 1.0, between: -14.0, slope: 3.0, hump: [11.0, 0.28], cut: [-0.52, 0.53, 1.42, 1.35, 1.67, 1.67, 2.17, 1.98, 2.11], level: [2.0, -13.0, -24.0, -24.0, -30.0, -33.0, -36.0, -38.0, -36.0], centre: [-1.78, 1.67, 2.76, 3.26, 3.49] },
    // 31: TRANS E.PIANO
    Shape { loudness: 0.56, tilt: 1.28, even: -1.0, between: 20.0, slope: 12.0, hump: [-35.0, 0.88], cut: [2.62, 2.58, 2.52, 2.45, 2.55, 2.71, 2.66, 2.69, 2.87], level: [-3.0, -3.0, -3.0, -3.0, -1.0, -3.0, -2.0, -5.0, -2.0], centre: [3.61, 3.59, 3.68, 3.89, 3.93] },
    // 32: FRANKENWAVE
    Shape { loudness: 0.44, tilt: 1.05, even: -1.0, between: 6.0, slope: 7.7, hump: [-9.0, 0.58], cut: [4.02, 4.45, 5.45, 6.04, 6.06, 5.61, 5.87, 5.84, 5.69], level: [-3.0, -4.0, -5.0, -4.0, -5.0, -5.0, -5.0, -4.0, -7.0], centre: [0.65, 1.49, -1.14, 0.13, 0.2] },
    // 33: TRANZGRUV 04
    Shape { loudness: 0.06, tilt: -1.0, even: -59.0, between: 2.0, slope: 3.5, hump: [0.0, 2.13], cut: [-2.0, 3.06, -2.0, 2.64, -2.0, 2.61, 2.17, 1.42, 4.09], level: [-32.0, -43.0, -18.0, -36.0, -28.0, -27.0, -25.0, -34.0, -45.0], centre: [1.71, 0.84, 0.85, -2.0, 3.09] },
    // 34: LIGHT YEARS
    Shape { loudness: 0.31, tilt: 0.64, even: -5.0, between: -59.0, slope: 11.3, hump: [-19.0, 1.05], cut: [2.96, 1.61, 1.47, 1.82, 0.14, 2.75, 4.95, 0.32, 0.46], level: [-11.0, -6.0, -1.0, -6.0, -4.0, -15.0, -25.0, -7.0, -6.0], centre: [2.98, 2.74, 2.74, 3.15, 2.35] },
    // 35: TRANZGRUV 05
    Shape { loudness: 0.04, tilt: -0.63, even: 2.0, between: -60.0, slope: 2.4, hump: [-5.0, 0.74], cut: [3.7, -2.0, 2.35, -1.63, 0.19, -0.37, -1.1, 4.86, 3.4], level: [-43.0, -25.0, -22.0, -14.0, -23.0, -12.0, -4.0, -45.0, -36.0], centre: [3.3, 3.06, 3.17, 3.35, -2.0] },
    // 36: RAT BREATH X
    Shape { loudness: 0.23, tilt: 0.72, even: 1.0, between: -18.0, slope: 2.2, hump: [8.0, 0.14], cut: [3.44, 3.44, 3.44, 3.44, 3.44, 3.44, 3.44, 3.44, 3.44], level: [-12.0, -12.0, -12.0, -12.0, -12.0, -12.0, -12.0, -12.0, -12.0], centre: [-0.02, -0.02, -0.02, -0.02, -0.02] },
    // 37: PULSEWAVEMOD
    Shape { loudness: 0.44, tilt: 0.95, even: 1.0, between: -3.0, slope: 6.7, hump: [-3.0, 0.55], cut: [5.35, 5.37, 5.37, 5.4, 5.39, 5.41, 5.42, 5.46, 5.5], level: [-8.0, -8.0, -9.0, -9.0, -9.0, -10.0, -10.0, -11.0, -12.0], centre: [-0.21, 0.17, 0.4, 0.97, 1.66] },
    // 38: SAMPLE & HOLD
    Shape { loudness: 0.45, tilt: 1.05, even: -2.0, between: -9.0, slope: 5.7, hump: [-10.0, 0.33], cut: [5.77, 5.76, 6.09, 5.14, 5.72, 4.72, 6.25, 4.53, 3.87], level: [-4.0, -3.0, -7.0, -3.0, -5.0, -2.0, -3.0, -3.0, -2.0], centre: [0.43, 2.58, 1.1, 0.56, 1.18] },
    // 39: GREEN TRANCE
    Shape { loudness: 0.28, tilt: 0.59, even: 1.0, between: -24.0, slope: 11.0, hump: [-20.0, 1.27], cut: [1.09, 2.75, 2.97, 2.18, 1.84, 0.51, 0.74, 1.07, 1.09], level: [-10.0, -6.0, -8.0, -4.0, -4.0, -6.0, -5.0, -7.0, -8.0], centre: [2.14, 3.28, 2.94, 2.26, 3.36] },
    // 40: YELLOW TRANCE
    Shape { loudness: 0.35, tilt: -1.0, even: 6.0, between: -37.0, slope: 2.7, hump: [3.0, 0.21], cut: [0.45, 0.62, 0.69, 0.86, 0.89, 0.84, 1.0, 1.62, 2.34], level: [-9.0, -11.0, -10.0, -17.0, -18.0, -13.0, -14.0, -21.0, -37.0], centre: [2.19, 2.39, 2.44, 2.44, 2.69] },
    // 41: COLOR WHEEL
    Shape { loudness: 0.35, tilt: 0.56, even: -1.0, between: -1.0, slope: 4.2, hump: [20.0, 0.46], cut: [5.97, 5.58, 5.52, 5.74, 5.58, 5.4, 5.46, 5.46, 5.39], level: [-37.0, -31.0, -29.0, -35.0, -33.0, -31.0, -34.0, -34.0, -33.0], centre: [1.26, 1.09, 0.98, 0.7, 0.73] },
    // 43: TRAN-REZ BASS
    Shape { loudness: 0.47, tilt: -1.0, even: -3.0, between: -1.0, slope: 8.7, hump: [9.0, 1.19], cut: [0.06, 0.24, 0.4, 0.55, 0.89, 1.15, 1.41, 1.65, 1.87], level: [-10.0, -12.0, -13.0, -14.0, -16.0, -18.0, -20.0, -21.0, -22.0], centre: [-1.28, -0.93, -0.56, -0.3, -1.18] },
    // 44: ANA BS XWAVE
    Shape { loudness: 0.18, tilt: 1.3, even: 12.0, between: 6.0, slope: 12.0, hump: [-5.0, 0.7], cut: [7.28, 7.28, 7.28, 7.28, 7.28, 7.28, 7.28, 7.28, 7.28], level: [-31.0, -31.0, -31.0, -31.0, -31.0, -31.0, -31.0, -31.0, -31.0], centre: [2.06, 2.06, 2.06, 2.06, 2.06] },
    // 45: TRANZGRUV 09
    Shape { loudness: 0.14, tilt: 0.12, even: 7.0, between: 3.0, slope: 6.0, hump: [10.0, 0.17], cut: [4.37, 4.21, 4.04, 4.42, 4.21, 4.24, 4.26, 4.24, 4.14], level: [-24.0, -23.0, -39.0, -31.0, -33.0, -21.0, -21.0, -34.0, -30.0], centre: [3.27, 1.94, 2.11, 2.14, 2.06] },
    // 46: TRANZGRUV 10
    Shape { loudness: 0.12, tilt: 1.15, even: -1.0, between: -60.0, slope: 1.0, hump: [-23.0, 1.23], cut: [0.88, 1.11, 1.04, 8.08, 8.08, -0.6, -1.75, 8.08, 4.84], level: [0.0, -15.0, -7.0, -13.0, -18.0, -9.0, -7.0, -9.0, -21.0], centre: [3.87, 4.23, 4.05, 3.88, 4.37] },
    // 47: STEPS
    Shape { loudness: 0.45, tilt: 2.19, even: -6.0, between: -47.0, slope: 9.1, hump: [-23.0, 1.42], cut: [0.2, 0.07, 5.03, 3.47, 1.28, 4.26, 1.15, 1.21, 1.12], level: [0.0, -3.0, -6.0, -8.0, -8.0, -8.0, -5.0, -4.0, -1.0], centre: [2.05, 3.64, 3.64, 3.51, 2.36] },
    // 48: CLAVINEX
    Shape { loudness: 0.27, tilt: 0.39, even: -4.0, between: -60.0, slope: 10.6, hump: [-7.0, 1.05], cut: [2.53, 2.67, 4.41, 5.35, 2.65, 2.6, 2.8, 1.36, 2.31], level: [-11.0, -16.0, -14.0, -20.0, -10.0, -14.0, -11.0, -9.0, -5.0], centre: [4.07, 4.07, 3.86, 3.8, 3.27] },
    // 49: TRANZGRUV 02
    Shape { loudness: 0.16, tilt: 0.88, even: 0.0, between: -56.0, slope: 1.3, hump: [-36.0, 1.29], cut: [3.65, 4.06, 0.04, 0.57, 0.7, -1.28, -0.77, -2.0, -1.2], level: [-2.0, -13.0, -5.0, -4.0, -6.0, 3.0, 2.0, 9.0, 2.0], centre: [3.84, 3.29, 3.91, 3.73, 3.66] },
    // 50: U B RANDOM
    Shape { loudness: 0.33, tilt: 0.95, even: 12.0, between: 5.0, slope: 11.9, hump: [-25.0, 1.19], cut: [2.05, 0.81, 1.19, -1.23, -1.43, -0.78, 4.54, 4.02, 4.06], level: [-18.0, -13.0, -15.0, -14.0, -12.0, -11.0, -26.0, -26.0, -23.0], centre: [3.01, 2.15, 2.26, 2.88, -0.31] },
    // 51: STEP UP
    Shape { loudness: 0.47, tilt: 0.38, even: 0.0, between: -3.0, slope: 6.4, hump: [-10.0, 0.19], cut: [0.27, -0.54, -0.36, -0.35, -0.04, -0.16, -0.04, -0.13, 0.32], level: [-4.0, 13.0, 9.0, 9.0, -4.0, 3.0, -2.0, 0.0, -5.0], centre: [0.73, 1.55, 2.31, 2.72, 2.95] },
    // 52: REZ SQUARE
    Shape { loudness: 0.36, tilt: 0.53, even: -17.0, between: -32.0, slope: 4.4, hump: [-4.0, 0.24], cut: [4.37, 4.16, 3.56, 2.93, 2.54, 2.2, 1.9, 1.8, 1.71], level: [-11.0, -9.0, -7.0, -5.0, -4.0, -2.0, -4.0, -2.0, -1.0], centre: [5.36, 3.3, 2.23, 1.51, 1.26] },
    // 53: GET EVEN
    Shape { loudness: 0.44, tilt: 1.44, even: 12.0, between: 0.0, slope: 12.0, hump: [-32.0, 1.62], cut: [0.84, 0.83, 0.8, 0.8, 1.0, 1.02, 0.97, 0.87, 0.77], level: [-4.0, -3.0, -1.0, -3.0, -3.0, -4.0, -4.0, -2.0, -2.0], centre: [3.15, 3.31, 2.94, 2.56, 2.04] },
    // 54: POLYMOD SWEEP
    Shape { loudness: 0.34, tilt: 0.63, even: 0.0, between: -60.0, slope: 1.5, hump: [-16.0, 0.46], cut: [3.91, 3.12, 2.68, 1.88, 2.01, 1.23, 1.57, 1.22, 1.09], level: [-10.0, -8.0, -6.0, -5.0, -4.0, -2.0, -3.0, -2.0, -3.0], centre: [5.55, 4.59, 3.91, 3.48, 3.21] },
    // 55: ANALOG PAD X
    Shape { loudness: 0.56, tilt: 1.3, even: -2.0, between: -59.0, slope: 12.0, hump: [-17.0, 1.31], cut: [0.99, 0.11, 0.8, 1.2, 1.41, 1.5, 1.1, 3.4, 1.59], level: [-4.0, -1.0, -1.0, -5.0, -1.0, -5.0, -2.0, -8.0, -8.0], centre: [1.19, 1.33, 1.28, 1.45, 1.77] },
    // 56: ORGAN XWAVE
    Shape { loudness: 0.49, tilt: -1.0, even: -8.0, between: -17.0, slope: 12.0, hump: [-8.0, 0.16], cut: [0.38, 0.43, 0.31, 0.73, 0.85, 1.37, 1.37, 1.43, 1.44], level: [-2.0, -2.0, 0.0, -3.0, -5.0, -12.0, -10.0, -9.0, -9.0], centre: [1.65, 1.32, 1.45, 1.69, 0.87] },
    // 57: TRI SWEEP
    Shape { loudness: 0.51, tilt: 0.72, even: -43.0, between: -50.0, slope: 5.3, hump: [-20.0, 1.19], cut: [0.94, 1.09, 1.31, 1.34, 3.09, 3.75, 3.81, 3.84, 3.8], level: [-1.0, 0.0, -1.0, -2.0, -7.0, -7.0, -7.0, -7.0, -7.0], centre: [1.61, 2.38, 2.78, 1.97, 2.48] },
    // 58: BRAINIAC
    Shape { loudness: 0.28, tilt: -0.07, even: 12.0, between: -2.0, slope: 1.8, hump: [19.0, 0.12], cut: [2.44, 2.78, 2.47, 3.67, 3.73, 2.79, 3.88, 4.37, 3.27], level: [-24.0, -27.0, -25.0, -28.0, -30.0, -22.0, -24.0, -25.0, -26.0], centre: [2.07, 1.64, 1.69, 1.48, 2.9] },
];
