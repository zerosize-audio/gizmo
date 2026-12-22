//! Window size: the 1280 x 960 canvas at a scale the user can drag.

use nih_plug_egui::EguiState;
use nih_plug_egui::egui::{Context, Ui};
use zerosize_ui::window;

use crate::params::{DESIGN, WINDOW};

pub const DEFAULT_SCALE: f32 = WINDOW.0 as f32 / DESIGN.0 as f32;

pub fn apply_zoom(ctx: &Context, state: &EguiState) {
    window::apply_zoom(ctx, state.size(), DESIGN);
}

pub fn set(state: &EguiState, scale: f32) {
    state.set_requested_size(window::scaled_size(DESIGN, scale));
}

pub fn grip(ui: &mut Ui, state: &EguiState) {
    let grip = window::resize_grip(ui, state.size(), DESIGN, DEFAULT_SCALE);
    if let Some(size) = grip.request {
        state.set_requested_size(size);
    }
}
