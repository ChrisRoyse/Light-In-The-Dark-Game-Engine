use super::*;

impl EditorShellRuntime {
    pub(crate) fn world_delivery_controls(&mut self, ui: &mut egui::Ui) {
        let delivery_error = self
            .world_creation
            .active_record
            .as_ref()
            .and_then(|record| world_delivery_readiness::error_for(&record.document));
        let delivery_ready = delivery_error.is_none();

        ui.separator();
        ui.label(RichText::new("World delivery").strong().color(TEXT_DIM));
        ui.label(if delivery_ready {
            "Ready: verify, package, publish, and host the active world."
        } else {
            "Delivery actions are disabled until the active world is playable."
        });

        ui.label(RichText::new("Authoring").strong().color(TEXT_DIM));
        ui.horizontal_wrapped(|ui| {
            if ui.button("Create World").clicked()
                && let Err(err) = self.create_world_from_draft_command()
            {
                tracing::error!(error = %err, "world creation failed");
            }
            if ui.button("Verify persisted").clicked()
                && let Err(err) = self.verify_created_world_command()
            {
                tracing::error!(error = %err, "world persistence verification failed");
            }
            if ui.button("Load persisted").clicked()
                && let Err(err) = self.load_persisted_world_command()
            {
                tracing::error!(error = %err, "world persistence load failed");
            }
            if ui.button("Reset").clicked() {
                self.world_creation.draft.reset_defaults();
            }
        });

        ui.label(RichText::new("Delivery").strong().color(TEXT_DIM));
        ui.horizontal_wrapped(|ui| {
            let package = ui.add_enabled(delivery_ready, egui::Button::new("Package Share"));
            if package.clicked()
                && let Err(err) = self.package_active_world_command()
            {
                tracing::error!(error = %err, "world share packaging failed");
            }
            let publish = ui.add_enabled(delivery_ready, egui::Button::new("Publish + Host"));
            if publish.clicked()
                && let Err(err) = self.publish_and_host_world_command()
            {
                tracing::error!(error = %err, "world publish and host failed");
            }
            if ui.button("Share Join Link").clicked()
                && let Err(err) = self.share_hosted_world_command()
            {
                tracing::error!(error = %err, "world join-link sharing failed");
            }
            if ui.button("Invite Friend").clicked()
                && let Err(err) = self.invite_friend_to_hosted_world_command()
            {
                tracing::error!(error = %err, "world friend invite failed");
            }
        });

        if let Some(error) = delivery_error {
            ui.label(RichText::new(format!("Delivery blocked: {error}")).color(ERROR));
        }
        ui.label(RichText::new(self.world_creation.status.as_str()).color(
            if self.world_creation.status.starts_with("error:") {
                ERROR
            } else {
                TEXT_DIM
            },
        ));
    }
}
