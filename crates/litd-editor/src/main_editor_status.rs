use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EditorStatusSummary {
    pub(crate) health: &'static str,
    pub(crate) message: String,
    pub(crate) error_count: u32,
}

impl EditorStatusSummary {
    pub(crate) fn label(&self, compact: bool) -> String {
        if self.error_count == 0 {
            return self.message.clone();
        }
        if compact {
            return format!(
                "{} Error{}",
                self.error_count,
                if self.error_count == 1 { "" } else { "s" }
            );
        }
        compact_status_text(&self.message, 96)
    }
}

impl EditorShellRuntime {
    pub(crate) fn status_summary(&self) -> EditorStatusSummary {
        let mut errors = Vec::new();
        if !self.model_previewer_error.trim().is_empty() {
            errors.push(format!(
                "Previewer: {}",
                compact_status_text(&self.model_previewer_error, 180)
            ));
        }
        let thumbnail_errors = self.thumbnail_cache.error_count();
        if thumbnail_errors > 0 {
            errors.push(format!(
                "Thumbnails: {thumbnail_errors} asset thumbnail{} failed",
                if thumbnail_errors == 1 { "" } else { "s" }
            ));
        }
        if self.map_build_status.starts_with("error:") {
            errors.push(format!(
                "Map Build: {}",
                compact_status_text(&self.map_build_status, 180)
            ));
        }
        if let Some(error) = self.world_creation_last_error_message() {
            errors.push(format!("World: {}", compact_status_text(error, 180)));
        }
        let validation = self.world_validation_summary();
        if validation.blocking {
            errors.push(format!(
                "Validation: {}",
                compact_status_text(&validation.error_summary(), 180)
            ));
        }
        if let Some(error) = self.ai_coauthor_last_error_message() {
            errors.push(format!("AI Co-Author: {}", compact_status_text(error, 180)));
        }
        let vfx = self.vfx_editor.evidence();
        if !vfx.last_error.trim().is_empty() {
            errors.push(format!(
                "VFX: {}",
                compact_status_text(&vfx.last_error, 180)
            ));
        }
        if let Some(error) = self.last_command_error_message() {
            errors.push(format!("Command: {}", compact_status_text(error, 180)));
        }

        if errors.is_empty() {
            return EditorStatusSummary {
                health: "ok",
                message: "No Errors".to_string(),
                error_count: 0,
            };
        }
        let error_count =
            u32::try_from(errors.len()).expect("editor status error source count must fit u32");
        EditorStatusSummary {
            health: "error",
            message: format!(
                "{} Error{}: {}",
                error_count,
                if error_count == 1 { "" } else { "s" },
                errors.join(" | ")
            ),
            error_count,
        }
    }
}

fn compact_status_text(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let mut value = text
        .chars()
        .take(limit.saturating_sub(3))
        .collect::<String>();
    value.push_str("...");
    value
}
