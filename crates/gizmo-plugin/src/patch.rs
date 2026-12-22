//! What the editor shows and a project saves: the edited preset as values.

use gizmo_core::machine::Machine;
use gizmo_core::params::{self, FILTER_1, KEYS, LEVEL, LFO, NOISE, OSCILLATORS, PITCH, SOUNDS};
use gizmo_core::params::{ENVELOPES, FILTER_2, Param, WAVE, WAVES, preset};
use gizmo_core::settings::{
    EFFECT, FX_MIX, PRESET_SETTINGS, REVERB, SETTINGS, VARIATION, VARIATIONS,
};
use serde::{Deserialize, Serialize};

/// Oscillator parameter numbers run below this.
const IDS: usize = 138;

/// One value that can be edited, in the order edits are applied: an effect
/// before its variation, a wave before the parameters that shape it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Target {
    /// Index into [`SETTINGS`].
    Setting(u8),
    /// Whether a sound plays.
    Enable(u8),
    /// Panel wave number.
    Wave { sound: u8, osc: u8 },
    /// Oscillator parameter by number.
    Osc { sound: u8, osc: u8, id: u8 },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Oscillator {
    pub wave: i16,
    /// Indexed by parameter number.
    pub values: Vec<i16>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sound {
    pub name: String,
    pub on: bool,
    pub osc: [Oscillator; OSCILLATORS],
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Patch {
    pub preset: usize,
    pub name: String,
    pub sounds: [Sound; SOUNDS],
    /// In the order of [`SETTINGS`].
    pub settings: Vec<i16>,
}

/// What the randomizer may touch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    All,
    Wave,
    Filter,
    Env,
    Fx,
}

impl Scope {
    pub const ALL: [Self; 5] = [Self::All, Self::Wave, Self::Filter, Self::Env, Self::Fx];
    pub const LABELS: [&'static str; 5] = ["ALL", "WAVE", "FILTER", "ENV", "FX"];
}

/// Small deterministic generator for the randomizer.
#[derive(Clone, Copy, Debug)]
pub struct Rng(pub u64);

impl Rng {
    /// Uniform in `0.0..1.0`.
    pub fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ z >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ z >> 31) >> 40) as f32 / (1u64 << 24) as f32
    }
}

fn slots() -> impl Iterator<Item = (usize, usize)> {
    (0..SOUNDS).flat_map(|s| (0..OSCILLATORS).map(move |o| (s, o)))
}

impl Patch {
    /// Reads the machine's edit buffer.
    #[must_use]
    pub fn read(m: &Machine) -> Self {
        let mut patch = Self {
            preset: m.preset(),
            name: m.preset_name(),
            settings: SETTINGS.iter().map(|s| m.setting(s)).collect(),
            ..Self::default()
        };
        for (s, sound) in patch.sounds.iter_mut().enumerate() {
            sound.name = m.sound_name(s);
            sound.on = m.preset_field(preset::enable(s as u8)) != 0;
            for (o, osc) in sound.osc.iter_mut().enumerate() {
                osc.wave = m.wave(s, o) as i16;
                osc.values = vec![0; IDS];
                for p in params::all() {
                    osc.values[usize::from(p.id)] = m.value(s, o, p);
                }
            }
        }
        patch
    }

    #[must_use]
    pub fn get(&self, t: Target) -> i16 {
        match t {
            Target::Setting(i) => self.settings.get(usize::from(i)).copied().unwrap_or(0),
            Target::Enable(s) => i16::from(self.sounds[usize::from(s)].on),
            Target::Wave { sound, osc } => {
                self.sounds[usize::from(sound)].osc[usize::from(osc)].wave
            }
            Target::Osc { sound, osc, id } => {
                let osc = &self.sounds[usize::from(sound)].osc[usize::from(osc)];
                osc.values.get(usize::from(id)).copied().unwrap_or(0)
            }
        }
    }

    pub fn set(&mut self, t: Target, value: i16) {
        let place = match t {
            Target::Setting(i) => self.settings.get_mut(usize::from(i)),
            Target::Enable(s) => {
                self.sounds[usize::from(s)].on = value != 0;
                None
            }
            Target::Wave { sound, osc } => {
                Some(&mut self.sounds[usize::from(sound)].osc[usize::from(osc)].wave)
            }
            Target::Osc { sound, osc, id } => {
                let osc = &mut self.sounds[usize::from(sound)].osc[usize::from(osc)];
                osc.values.get_mut(usize::from(id))
            }
        };
        if let Some(place) = place {
            *place = value;
        }
    }

    /// Everything that belongs to a preset.
    pub fn targets() -> impl Iterator<Item = Target> {
        let settings = (0..PRESET_SETTINGS).map(|i| Target::Setting(i as u8));
        let enables = (0..SOUNDS).map(|s| Target::Enable(s as u8));
        let oscs = slots().flat_map(|(s, o)| {
            let (sound, osc) = (s as u8, o as u8);
            let values = params::all().map(move |p| Target::Osc {
                sound,
                osc,
                id: p.id,
            });
            std::iter::once(Target::Wave { sound, osc }).chain(values)
        });
        settings.chain(enables).chain(oscs)
    }

    /// Whether the panel can lead from `from` to this patch. Once left, the
    /// effect settings a preset came with only return with the preset.
    #[must_use]
    pub fn reachable_from(&self, from: &Self) -> bool {
        let own = |p: &Self| p.settings.get(VARIATION).is_some_and(|&v| v < 0);
        let same = self.settings.get(EFFECT) == from.settings.get(EFFECT);
        self.preset == from.preset && (!own(self) || own(from) && same)
    }

    /// The edits that turn `from` into this patch.
    #[must_use]
    pub fn changes_from(&self, from: &Self) -> Vec<(Target, i16)> {
        // Another effect starts with its first variation, and another variation
        // brings its own mix.
        let differs = |i: usize| self.settings.get(i) != from.settings.get(i);
        let effect = differs(EFFECT);
        let variation = effect || differs(VARIATION);
        let reset = |t| match t {
            Target::Setting(i) => match usize::from(i) {
                VARIATION => effect,
                FX_MIX => variation,
                _ => false,
            },
            _ => false,
        };
        Self::targets()
            .filter(|&t| self.get(t) != from.get(t) || reset(t))
            // A wave this ROM does not have cannot be chosen.
            .filter(|&t| !matches!(t, Target::Wave { .. }) || self.get(t) > 0)
            .map(|t| (t, self.get(t)))
            .collect()
    }

    /// A plain starting point: one sound, one sawtooth, everything open.
    #[must_use]
    pub fn init(&self) -> Self {
        let mut p = self.clone();
        for (s, sound) in p.sounds.iter_mut().enumerate() {
            sound.on = s == 0;
            for (o, osc) in sound.osc.iter_mut().enumerate() {
                osc.wave = 1;
                for param in params::all() {
                    osc.values[usize::from(param.id)] = init(param, o);
                }
            }
        }
        for (i, s) in SETTINGS.iter().take(PRESET_SETTINGS).enumerate() {
            p.settings[i] = match s.name {
                "Tempo" => 120,
                "Effect Mix" | "Reverb Mix" => 64,
                "High Note" => 127,
                "Resolution" => 4,
                "Duration" => 50,
                "Pattern" | "Feel" => -1,
                "Touch" => 1,
                _ => s.min.max(0),
            };
        }
        p
    }

    /// Moves the values in `scope` by up to `amount` of their range. Pitch,
    /// key ranges and levels stay put, so that the result can be played.
    #[must_use]
    pub fn randomized(&self, scope: Scope, amount: f32, rng: &mut Rng) -> Self {
        let mut p = self.clone();
        let mut vary = |value: i16, min: i16, max: i16| {
            let span = f32::from(max - min) * amount;
            let moved = f32::from(value) + (rng.unit() * 2.0 - 1.0) * span;
            // Bounce off the ends, or values there would mostly stay.
            let (low, high) = (f32::from(min), f32::from(max));
            let inside = low + (moved - low).abs();
            let inside = high - (high - inside).abs();
            (inside.round() as i16).clamp(min, max)
        };
        let has = |s: Scope| scope == s || scope == Scope::All;
        for (s, o) in slots().filter(|&(s, _)| self.sounds[s].on) {
            let osc = &mut p.sounds[s].osc[o];
            if has(Scope::Wave) {
                osc.wave = vary(osc.wave.max(1), 1, WAVES.len() as i16);
            }
            let groups = [
                (Scope::Wave, WAVE),
                (Scope::Wave, LFO),
                (Scope::Filter, FILTER_1),
                (Scope::Filter, FILTER_2),
                (Scope::Env, ENVELOPES[0]),
                (Scope::Env, ENVELOPES[1]),
                (Scope::Env, ENVELOPES[2]),
            ];
            let chosen = groups.into_iter().filter(|g| has(g.0)).flat_map(|g| g.1);
            for param in chosen {
                let v = &mut osc.values[usize::from(param.id)];
                *v = vary(*v, param.min, param.max);
            }
        }
        if has(Scope::Fx) && amount > 0.0 {
            for i in [EFFECT, VARIATION, REVERB] {
                let (min, max) = if i == VARIATION {
                    (0, VARIATIONS[p.settings[EFFECT].clamp(0, 40) as usize])
                } else {
                    (SETTINGS[i].min, SETTINGS[i].max)
                };
                p.settings[i] = vary(p.settings[i].clamp(min, max), min, max);
            }
        }
        p
    }
}

fn init(p: &Param, osc: usize) -> i16 {
    let group = |g: &[Param]| g.iter().any(|q| q.id == p.id);
    let v = if group(LEVEL) {
        match p.name {
            "Oscillator" => i16::from(osc == 0),
            "FX Bus" => 5,
            _ => 0,
        }
    } else if group(KEYS) {
        match p.name {
            "Key High" | "Velocity High" | "Trigger High" => 127,
            "Pitch Bend" | "Sustain Pedal" => 1,
            _ => 0,
        }
    } else if group(PITCH) {
        // 12 is a semitone per key.
        if p.name == "Key Track" { 12 } else { 0 }
    } else if group(FILTER_1) || group(FILTER_2) {
        if p.name == "Cutoff" { 127 } else { 0 }
    } else if ENVELOPES.iter().any(|e| group(e)) {
        match p.name {
            "Attack Level" | "Level 2" | "Level 3" | "Sustain" => 127,
            "Release" => 20,
            _ => 0,
        }
    } else if group(LFO) || group(NOISE) {
        if p.name == "Rate" { 40 } else { 0 }
    } else {
        0
    };
    v.clamp(p.min, p.max)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blank() -> Patch {
        let mut p = Patch {
            settings: vec![0; SETTINGS.len()],
            ..Patch::default()
        };
        for (s, o) in slots() {
            p.sounds[s].osc[o].values = vec![0; IDS];
        }
        p
    }

    #[test]
    fn every_target_can_be_set_and_makes_one_change() {
        let from = blank();
        for t in Patch::targets() {
            let mut p = from.clone();
            p.set(t, 1);
            let changes = p.changes_from(&from);
            assert_eq!(changes[0], (t, 1));
            let follow = match t {
                Target::Setting(0) => 2,
                Target::Setting(1) => 1,
                _ => 0,
            };
            assert_eq!(changes.len(), 1 + follow, "{t:?}");
        }
    }

    #[test]
    fn targets_come_in_the_order_they_must_be_applied() {
        let all: Vec<_> = Patch::targets().collect();
        let at = |t| all.iter().position(|&x| x == t).unwrap();
        assert!(at(Target::Setting(EFFECT as u8)) < at(Target::Setting(VARIATION as u8)));
        let sorted: std::collections::BTreeSet<_> = all.iter().copied().collect();
        assert_eq!(sorted.len(), all.len(), "no target twice");
    }

    #[test]
    fn random_and_initial_values_stay_in_range() {
        let base = blank().init();
        let mut rng = Rng(7);
        for scope in Scope::ALL {
            let p = base.randomized(scope, 1.0, &mut rng);
            assert!(p != base, "{scope:?}");
            for (s, o) in slots() {
                assert!((1..=58).contains(&p.sounds[s].osc[o].wave));
                for q in params::all() {
                    let v = p.sounds[s].osc[o].values[usize::from(q.id)];
                    assert!((q.min..=q.max).contains(&v), "{} = {v}", q.name);
                }
            }
        }
        assert!(base.randomized(Scope::All, 0.0, &mut rng) == base);
    }

    #[test]
    fn projects_come_back_unchanged() {
        let p = blank().init();
        let text = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<Patch>(&text).unwrap(), p);
    }
}
