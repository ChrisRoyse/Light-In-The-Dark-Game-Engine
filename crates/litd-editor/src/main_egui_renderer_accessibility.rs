use winit::event_loop::{ActiveEventLoop, EventLoopProxy};

use super::EguiEditorRenderer;

impl EguiEditorRenderer {
    pub fn init_accesskit(
        &mut self,
        event_loop: &ActiveEventLoop,
        event_loop_proxy: EventLoopProxy<egui_winit::accesskit_winit::Event>,
    ) {
        self.egui_state
            .init_accesskit(event_loop, self.window.as_ref(), event_loop_proxy);
    }
}
