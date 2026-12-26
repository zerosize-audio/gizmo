//! Gizmo runs the Ensoniq Fizmo's own operating system, supplied by the user,
//! on emulated hardware and offers it as a CLAP and VST3 instrument.

pub mod banks;
pub mod bg3d;
pub mod editor;
pub mod engine;
pub mod files;
pub mod output;
pub mod params;
pub mod patch;
mod priority;
pub mod resampler;
pub mod scale;

use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::atomic::Ordering::{Relaxed, Release};
use std::time::{Duration, Instant};

use nih_plug::midi::MidiResult;
use nih_plug::prelude::*;

use crate::engine::{AUDIO_RING, DIALS, Engine, LEAD, MidiEvent, Shared, Status};
use crate::files::Store;
use crate::output::Output;
use crate::params::{GizmoParams, REST};
use crate::resampler::{NATIVE_RATE, Resampler};

pub struct Gizmo {
    params: Arc<GizmoParams>,
    shared: Arc<Shared>,
    engine: Option<Engine>,
    out: Output,
    line_in: Resampler,
    /// Native samples per host sample.
    ratio: f64,
    rate: f64,
    /// Native samples from a host event until it is heard, which is the latency.
    lead: usize,
    /// Dial positions last passed on.
    dials: [u8; DIALS],
}

impl Default for Gizmo {
    fn default() -> Self {
        Self::with_store(Store::default())
    }
}

impl Gizmo {
    #[must_use]
    pub fn with_store(store: Store) -> Self {
        let shared = Shared::new(store);
        Self {
            params: Arc::new(GizmoParams::new(Arc::clone(&shared))),
            shared,
            engine: None,
            out: Output::new(NATIVE_RATE),
            lead: LEAD,
            line_in: Resampler::new(NATIVE_RATE, NATIVE_RATE),
            ratio: 1.0,
            rate: NATIVE_RATE,
            dials: REST,
        }
    }

    #[must_use]
    pub fn parameters(&self) -> &GizmoParams {
        &self.params
    }

    #[must_use]
    pub fn shared(&self) -> Arc<Shared> {
        Arc::clone(&self.shared)
    }

    fn pass_on_dials(&mut self) {
        for (n, p) in self.params.dials().into_iter().enumerate() {
            let v = p.value() as u8;
            if self.dials[n] != v {
                self.dials[n] = v;
                self.shared.dial(n, v, REST[n]);
            }
        }
    }

    /// An offline bounce must not begin before the instrument has started.
    fn wait_until_ready(&self) {
        let start = Instant::now();
        while matches!(self.shared.status(), Status::Idle | Status::Booting)
            && start.elapsed() < Duration::from_secs(20)
        {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

/// MIDI bytes of a host event, for channel 0 as the host counts.
fn to_midi<S: SysExMessage>(event: NoteEvent<S>) -> Option<([u8; 3], u8)> {
    let seven = |x: f32| (x * 127.0).round().clamp(0.0, 127.0) as u8;
    let bytes = match event {
        // CLAP marks "every key" with a number outside the MIDI range.
        NoteEvent::NoteOff { note, channel, .. } | NoteEvent::Choke { note, channel, .. }
            if note > 127 =>
        {
            [0xB0 | channel & 15, 123, 0]
        }
        NoteEvent::NoteOn { note, .. } | NoteEvent::PolyPressure { note, .. } if note > 127 => {
            return None;
        }
        NoteEvent::NoteOn {
            note,
            velocity,
            channel,
            ..
        } => [0x90 | channel & 15, note, seven(velocity).max(1)],
        NoteEvent::NoteOff {
            note,
            velocity,
            channel,
            ..
        } => [0x80 | channel & 15, note, seven(velocity)],
        NoteEvent::Choke { note, channel, .. } => [0x80 | channel & 15, note, 0],
        NoteEvent::PolyPressure {
            note,
            pressure,
            channel,
            ..
        } => [0xA0 | channel & 15, note, seven(pressure)],
        other => match other.as_midi() {
            Some(MidiResult::Basic([s, a, b])) if (0x80..0xF0).contains(&s) => {
                [s, a & 127, b & 127]
            }
            _ => return None,
        },
    };
    let len = if matches!(bytes[0] & 0xF0, 0xC0 | 0xD0) {
        2
    } else {
        3
    };
    Some((bytes, len))
}

impl Plugin for Gizmo {
    const NAME: &'static str = "Gizmo";
    const VENDOR: &'static str = "Zerosize Audio";
    const URL: &'static str = "https://github.com/zerosize-audio/gizmo";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout {
            main_output_channels: NonZeroU32::new(2),
            aux_input_ports: &[new_nonzero_u32(2)],
            names: PortNames {
                aux_inputs: &["Audio Input"],
                ..PortNames::const_default()
            },
            ..AudioIOLayout::const_default()
        },
        AudioIOLayout {
            main_output_channels: NonZeroU32::new(2),
            ..AudioIOLayout::const_default()
        },
    ];
    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
    const SAMPLE_ACCURATE_AUTOMATION: bool = true;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        editor::create(Arc::clone(&self.params), Arc::clone(&self.shared))
    }

    fn initialize(
        &mut self,
        _: &AudioIOLayout,
        config: &BufferConfig,
        context: &mut impl InitContext<Self>,
    ) -> bool {
        let rate = f64::from(config.sample_rate);
        self.ratio = NATIVE_RATE / rate;
        self.rate = rate;
        self.out = Output::new(rate);
        self.line_in = Resampler::new(rate, NATIVE_RATE);
        self.shared.analyzer.set_rate(config.sample_rate);
        let offline = config.process_mode == ProcessMode::Offline;
        self.shared.offline.store(offline, Release);

        // Keep one host block ready, and a little more for scheduling.
        let block = (f64::from(config.max_buffer_size) * self.ratio).ceil() as usize;
        let lead = (block + 128).clamp(LEAD, AUDIO_RING / 2);
        self.lead = lead;
        self.shared.lead.store(lead as u32, Relaxed);
        context.set_latency_samples((lead as f64 / self.ratio).round() as u32);

        if self.engine.is_none() {
            let settings = self.shared.store.settings();
            self.engine = Some(Engine::start(&self.shared, settings));
        }
        self.out.reset(self.shared.dac.load(Relaxed));
        self.pass_on_dials();
        if offline {
            self.wait_until_ready();
        }
        true
    }

    fn reset(&mut self) {
        self.out.reset(self.shared.dac.load(Relaxed));
        self.line_in.reset();
        if let Some(engine) = &mut self.engine {
            engine.flush();
        }
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        self.pass_on_dials();
        let Some(engine) = &mut self.engine else {
            return ProcessStatus::Normal;
        };
        let shared = &self.shared;

        let dac = shared.dac.load(Relaxed);
        // An event is due when the audio made now will be heard. The converter holds
        // some samples back; the worker stays that much less ahead, so that the
        // latency is the same.
        let base = shared.base_channel.load(Relaxed);
        let now = shared.consumed.load(Relaxed) + (self.lead - self.out.held()) as u64;
        while let Some(event) = context.next_event() {
            let at = now + (f64::from(event.timing()) * self.ratio) as u64;
            if let Some((mut data, len)) = to_midi(event) {
                data[0] = data[0] & 0xF0 | (data[0] + base) & 15;
                let _ = engine.midi.push(MidiEvent { at, data, len });
            }
        }

        if let Some(port) = aux.inputs.first_mut() {
            for mut frame in port.iter_samples() {
                let mut ch = frame.iter_mut();
                let l = ch.next().map_or(0.0, |x| *x);
                let r = ch.next().map_or(l, |x| *x);
                let input = &mut engine.input;
                self.line_in.push([l, r], |x| {
                    let _ = input.push(x);
                });
            }
        }

        engine.begin(Duration::from_secs_f64(buffer.samples() as f64 / self.rate));
        for frame in buffer.iter_samples() {
            let gain = self.params.gain.smoothed.next();
            let x = self.out.pull(dac, || engine.pull()).map(|x| x * gain);
            shared.analyzer.push(x);
            frame.into_iter().zip(x).for_each(|(o, x)| *o = x);
        }
        let lead = self.lead - self.out.held();
        shared.lead.store(lead as u32, Relaxed);
        shared.wake();
        ProcessStatus::KeepAlive
    }
}

impl ClapPlugin for Gizmo {
    const CLAP_ID: &'static str = "audio.zerosize.gizmo";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("Runs the Ensoniq Fizmo's operating system on emulated hardware");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::Instrument,
        ClapFeature::Synthesizer,
        ClapFeature::Stereo,
    ];
}

impl Vst3Plugin for Gizmo {
    const VST3_CLASS_ID: [u8; 16] = *b"ZerosizeGizmoSyn";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[
        Vst3SubCategory::Instrument,
        Vst3SubCategory::Synth,
        Vst3SubCategory::Stereo,
    ];
}

nih_export_clap!(Gizmo);
#[cfg(target_os = "macos")]
clap_wrapper::export_auv2!();

// A macro of `vst3-com` ends in a semicolon that Rust 1.100 warns about; older
// compilers do not know that lint.
#[allow(unknown_lints, semicolon_in_expressions_from_non_local_macros)]
mod vst3 {
    use super::*;

    nih_export_vst3!(Gizmo);
}
