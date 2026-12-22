//! Host parameters and the state a project keeps.

use std::sync::Arc;

use nih_plug::params::persist::PersistentField;
use nih_plug::prelude::*;
use nih_plug_egui::EguiState;

use crate::engine::{DIALS, Project, Shared};

/// Canvas the editor is laid out on.
pub const DESIGN: (u32, u32) = (1280, 960);
/// Size the window opens with.
pub const WINDOW: (u32, u32) = (800, 600);

/// Rest position of each dial.
pub const REST: [u8; DIALS] = [64, 64, 64, 64, 64, 0, 0, 127];

/// Lets the host read and write the instrument's state directly.
pub struct ProjectField(pub Arc<Shared>);

impl<'a> PersistentField<'a, Project> for ProjectField {
    fn set(&self, project: Project) {
        self.0.restore(project);
    }

    fn map<F, R>(&self, f: F) -> R
    where
        F: Fn(&Project) -> R,
    {
        f(&self.0.project())
    }
}

#[derive(Params)]
pub struct GizmoParams {
    #[persist = "window"]
    pub window: Arc<EguiState>,
    #[persist = "project"]
    pub project: ProjectField,

    #[id = "gain"]
    pub gain: FloatParam,

    #[id = "f"]
    pub f: IntParam,
    #[id = "i"]
    pub i: IntParam,
    #[id = "z"]
    pub z: IntParam,
    #[id = "m"]
    pub m: IntParam,
    #[id = "o"]
    pub o: IntParam,
    #[id = "wheel"]
    pub wheel: IntParam,
    #[id = "pressure"]
    pub pressure: IntParam,
    #[id = "volume"]
    pub volume: IntParam,
}

impl GizmoParams {
    #[must_use]
    pub fn new(shared: Arc<Shared>) -> Self {
        let dial = |n: usize, name: &str| {
            let range = IntRange::Linear { min: 0, max: 127 };
            IntParam::new(name, REST[n].into(), range)
        };
        Self {
            window: EguiState::from_size(WINDOW.0, WINDOW.1),
            project: ProjectField(shared),
            gain: FloatParam::new(
                "Output",
                util::db_to_gain(0.0),
                FloatRange::Skewed {
                    min: util::db_to_gain(-36.0),
                    max: util::db_to_gain(24.0),
                    factor: FloatRange::gain_skew_factor(-36.0, 24.0),
                },
            )
            .with_smoother(SmoothingStyle::Logarithmic(20.0))
            .with_unit(" dB")
            .with_value_to_string(formatters::v2s_f32_gain_to_db(1))
            .with_string_to_value(formatters::s2v_f32_gain_to_db()),
            f: dial(0, "F"),
            i: dial(1, "I"),
            z: dial(2, "Z"),
            m: dial(3, "M"),
            o: dial(4, "O"),
            wheel: dial(5, "Mod Wheel"),
            pressure: dial(6, "Pressure"),
            volume: dial(7, "Volume"),
        }
    }

    #[must_use]
    pub const fn dials(&self) -> [&IntParam; DIALS] {
        [
            &self.f,
            &self.i,
            &self.z,
            &self.m,
            &self.o,
            &self.wheel,
            &self.pressure,
            &self.volume,
        ]
    }
}
