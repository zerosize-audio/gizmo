//! placeholder
use crate::{engine::Shared, params::GizmoParams};
use nih_plug::prelude::Editor;
use std::sync::Arc;
pub fn create(_: Arc<GizmoParams>, _: Arc<Shared>) -> Option<Box<dyn Editor>> {
    None
}
