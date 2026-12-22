//! Runs the whole plugin as a host does and counts memory requests on the
//! audio thread. Skipped without the operating system (`SYNTH_FW_PATH`).

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::VecDeque;
use std::path::PathBuf;

use gizmo_plugin::Gizmo;
use gizmo_plugin::files::Store;
use nih_plug::prelude::*;

/// Counts what this thread asks for while `WATCH` is on.
struct Counting;

thread_local! {
    static WATCH: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<usize> = const { Cell::new(0) };
}

fn count() {
    if WATCH.get() {
        COUNT.set(COUNT.get() + 1);
    }
}

// SAFETY: every call goes to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the caller keeps the contract of `alloc`.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        count();
        // SAFETY: `p` came from `alloc` above with this layout.
        unsafe { System.dealloc(p, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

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

const BLOCK: usize = 256;

fn block(gizmo: &mut Gizmo, host: &mut Host, audio: &mut [[f32; BLOCK]; 2]) {
    let mut buffer = Buffer::default();
    let [l, r] = audio;
    // SAFETY: the slices outlive the buffer and have BLOCK samples each.
    unsafe {
        buffer.set_slices(BLOCK, |s| {
            s.clear();
            s.extend([&mut l[..], &mut r[..]]);
        });
    }
    let mut aux = AuxiliaryBuffers {
        inputs: &mut [],
        outputs: &mut [],
    };
    WATCH.set(true);
    gizmo.process(&mut buffer, &mut aux, host);
    WATCH.set(false);
}

#[test]
fn a_bounce_starts_on_time_and_never_allocates() {
    let private = concat!(env!("CARGO_MANIFEST_DIR"), "/../../private-os/os/fizmo.img");
    let os = std::env::var_os("SYNTH_FW_PATH").map_or(private.into(), PathBuf::from);
    if !os.exists() {
        eprintln!("skipped: no firmware at {}", os.display());
        return;
    }
    let folder = std::env::temp_dir().join(format!("gizmo-host-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let store = Store::at(folder.clone());
    store.import_os(&os).unwrap();
    let mut gizmo = Gizmo::with_store(store);
    let mut host = Host::default();
    let config = BufferConfig {
        sample_rate: 48_000.0,
        min_buffer_size: None,
        max_buffer_size: BLOCK as u32,
        process_mode: ProcessMode::Offline,
    };
    // nih-plug's wrappers start the smoothers before they initialize a plugin.
    let gain = &gizmo.parameters().gain;
    gain.smoothed.reset(gain.value());
    assert!(gizmo.initialize(&Gizmo::AUDIO_IO_LAYOUTS[1], &config, &mut host));
    gizmo.reset();

    let mut audio = [[0.0; BLOCK]; 2];
    // A second of silence, then a note 100 samples into a block.
    let blocks = 48_000 / BLOCK;
    let mut quiet = 0.0_f32;
    for _ in 0..blocks {
        block(&mut gizmo, &mut host, &mut audio);
        quiet = audio.iter().flatten().fold(quiet, |p, x| p.max(x.abs()));
    }
    host.events.push_back(NoteEvent::NoteOn {
        timing: 100,
        voice_id: None,
        channel: 0,
        note: 60,
        velocity: 0.8,
    });
    let mut left = vec![];
    for _ in 0..blocks {
        block(&mut gizmo, &mut host, &mut audio);
        left.extend_from_slice(&audio[0]);
    }
    let loudest = left.iter().fold(0.0_f32, |p, x| p.max(x.abs()));
    let onset = left.iter().position(|x| x.abs() > quiet + 0.0005);
    let due = host.latency.get() as usize + 100;
    println!("latency {}, onset {onset:?}, peak {loudest}", due - 100);
    assert!(loudest > 0.01);
    let onset = onset.unwrap();
    // The instrument takes a few milliseconds to answer a note itself.
    assert!((due..due + 2_400).contains(&onset), "{onset}, due {due}");
    assert_eq!(COUNT.get(), 0, "memory requests in process()");
    drop(gizmo);
    let _ = std::fs::remove_dir_all(folder);
}
