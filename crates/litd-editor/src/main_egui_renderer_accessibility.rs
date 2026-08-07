use std::sync::Arc;

use winit::{
    event_loop::{ActiveEventLoop, EventLoopProxy},
    window::Window,
};

pub(super) fn create_egui_state(
    egui_ctx: egui::Context,
    window: &Arc<Window>,
    max_texture_dimension_2d: usize,
    event_loop: &ActiveEventLoop,
    event_loop_proxy: EventLoopProxy<egui_winit::accesskit_winit::Event>,
) -> egui_winit::State {
    let mut egui_state = egui_winit::State::new(
        egui_ctx,
        egui::ViewportId::ROOT,
        window.as_ref(),
        Some(window.scale_factor() as f32),
        window.theme(),
        Some(max_texture_dimension_2d),
    );
    egui_state.init_accesskit(event_loop, window.as_ref(), event_loop_proxy);
    egui_state
}

use super::EguiEditorRenderer;

impl EguiEditorRenderer {
    pub(crate) fn handle_accesskit_event(&mut self, event: egui_winit::accesskit_winit::Event) {
        if event.window_id != self.window.id() {
            tracing::warn!(
                expected_window_id = ?self.window.id(),
                received_window_id = ?event.window_id,
                "editor ignored AccessKit event for a different window"
            );
            return;
        }

        match event.window_event {
            egui_winit::accesskit_winit::WindowEvent::InitialTreeRequested => {
                self.window.request_redraw();
            }
            egui_winit::accesskit_winit::WindowEvent::ActionRequested(request) => {
                self.egui_state.on_accesskit_action_request(request);
                self.window.request_redraw();
            }
            egui_winit::accesskit_winit::WindowEvent::AccessibilityDeactivated => {}
        }
    }
}
