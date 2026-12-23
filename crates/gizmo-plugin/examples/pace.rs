//! Plays the plugin as a host does, in real time, and counts missing samples.
//!
//! ```text
//! SYNTH_FW_PATH=<OS file> cargo run --release -p gizmo-plugin --example pace -- <seconds> <busy threads>
//! ```

use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use gizmo_plugin::Gizmo;
use gizmo_plugin::files::Store;
use nih_plug::prelude::*;

#[derive(Default)]
struct Host {
    events: VecDeque<NoteEvent<()>>,
    latency: Cell<u32>,
}

impl InitContext<Gizmo> for Host {
    fn plugin_api(&self) -> PluginApi {
        PluginApi::Clap
    }
    fn execute(&self, (): ()) {}
    fn set_latency_samples(&self, samples: u32) {
        self.latency.set(samples);
    }
    fn set_current_voice_capacity(&self, _: u32) {}
}

impl ProcessContext<Gizmo> for Host {
    fn plugin_api(&self) -> PluginApi {
        PluginApi::Clap
    }
    fn execute_background(&self, (): ()) {}
    fn execute_gui(&self, (): ()) {}
    fn transport(&self) -> &Transport {
        unimplemented!("Gizmo does not use the transport")
    }
    fn next_event(&mut self) -> Option<NoteEvent<()>> {
        self.events.pop_front()
    }
    fn send_event(&mut self, _: NoteEvent<()>) {}
    fn set_latency_samples(&self, _: u32) {}
    fn set_current_voice_capacity(&self, _: u32) {}
}

fn block(gizmo: &mut Gizmo, host: &mut Host, audio: &mut [Vec<f32>; 2]) {
    let mut buffer = Buffer::default();
    let [l, r] = audio;
    let n = l.len();
    // SAFETY: the slices outlive the buffer and have `n` samples each.
    unsafe {
        buffer.set_slices(n, |s| {
            s.clear();
            s.extend([&mut l[..], &mut r[..]]);
        });
    }
    let mut aux = AuxiliaryBuffers {
        inputs: &mut [],
        outputs: &mut [],
    };
    gizmo.process(&mut buffer, &mut aux, host);
}

fn main() {
    let mut args = std::env::args().skip(1).map(|a| a.parse::<u64>().unwrap());
    let (seconds, busy) = (args.next().unwrap_or(5), args.next().unwrap_or(0));
    let os = std::env::var_os("SYNTH_FW_PATH").expect("SYNTH_FW_PATH names the OS file");
    let folder = std::env::temp_dir().join(format!("gizmo-pace-{}", std::process::id()));
    let store = Store::at(folder.clone());
    store.import_os(std::path::Path::new(&os)).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    for _ in 0..busy {
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || while !stop.load(Relaxed) {});
    }
    println!("block  together  missing samples  longest process() in % of its time");
    for (size, together) in [
        (64, 1),
        (128, 1),
        (256, 1),
        (512, 1),
        (1024, 1),
        (256, 2),
        (256, 4),
    ] {
        let mut gizmo = Gizmo::with_store(store.clone());
        let mut host = Host::default();
        let config = BufferConfig {
            sample_rate: 48_000.0,
            min_buffer_size: None,
            max_buffer_size: size as u32,
            process_mode: ProcessMode::Realtime,
        };
        let gain = &gizmo.parameters().gain;
        gain.smoothed.reset(gain.value());
        assert!(gizmo.initialize(&Gizmo::AUDIO_IO_LAYOUTS[1], &config, &mut host));
        gizmo.reset();
        std::thread::sleep(Duration::from_millis(500));
        let mut audio = [vec![0.0; size], vec![0.0; size]];
        let shared = gizmo.shared();
        let one = Duration::from_secs_f64(size as f64 / 48_000.0);
        let turns = seconds as usize * 48_000 / size / together;
        let (mut longest, mut before) = (Duration::ZERO, 0);
        let start = Instant::now();
        for turn in 0..turns {
            let due = start + one * (turn * together) as u32;
            while Instant::now() < due {
                std::thread::sleep((due - Instant::now()).min(Duration::from_micros(200)));
            }
            if turn == turns / 10 {
                before = shared.underruns.load(Relaxed);
                longest = Duration::ZERO;
            }
            // A new chord of six notes every quarter of a second.
            if turn % (48_000 / 4 / size / together).max(1) == 0 {
                let step = (turn / (48_000 / 4 / size / together).max(1)) as u8 % 12;
                for note in [36, 43, 48, 52, 55, 60] {
                    host.events.push_back(NoteEvent::NoteOn {
                        timing: 0,
                        voice_id: None,
                        channel: 0,
                        note: note + step,
                        velocity: 0.8,
                    });
                }
            }
            for _ in 0..together {
                let at = Instant::now();
                block(&mut gizmo, &mut host, &mut audio);
                longest = longest.max(at.elapsed());
            }
        }
        println!(
            "{size:5}  {together:8}  {:15}  {:.0}",
            shared.underruns.load(Relaxed) - before,
            100.0 * longest.as_secs_f64() / one.as_secs_f64()
        );
    }
    stop.store(true, Relaxed);
    let _ = std::fs::remove_dir_all(folder);
}
