//! Thin `nih_plug_egui::EguiState` adapter around `zerosize_ui::window`.
//!
//! All scaling math, zoom-factor syncing, aspect-ratio clamping, and the bottom-right 3-stroke
//! resize grip live in `zerosize_ui::window` (`https://github.com/zerosize-audio/ui`).

use nih_plug_egui::egui::{self, Ui};
use nih_plug_egui::EguiState;
use zerosize_ui::{metrics, window};

pub const DESIGN_SIZE: (u32, u32) = (metrics::CANVAS_W as u32, metrics::CANVAS_H as u32);
pub const DEFAULT_SCALE: f32 = 0.625; // 800 × 600 default host window

#[must_use]
pub fn size_for(scale: f32) -> (u32, u32) {
    window::scaled_size(DESIGN_SIZE, scale)
}

/// Sync `ctx.zoom_factor()` to the current `EguiState` window size (call once per frame).
pub fn apply_zoom(ctx: &egui::Context, state: &EguiState) {
    window::apply_zoom(ctx, state.size(), DESIGN_SIZE);
}

/// Draw the bottom-right aspect-locked resize grip via `zerosize_ui::window::resize_grip`,
/// forward size requests to `EguiState`, and return `Some(scale)` when the user settles on a
/// new scale (end of drag or double-click reset) so you can persist it in settings.
pub fn grip(ui: &mut Ui, state: &EguiState) -> Option<f32> {
    let ev = window::resize_grip(ui, state.size(), DESIGN_SIZE, DEFAULT_SCALE);
    if let Some(size) = ev.request {
        let _ = state.set_requested_size(size);
    }
    ev.settled
}
