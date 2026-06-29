use litd_engine::app::LifecycleReport;
use tracing::{debug, error};
use winit::event_loop::ActiveEventLoop;

use crate::{
    EditorApp, WINDOW_TITLE,
    main_fsv::{OwnedEditorFsvSnapshot, write_fsv_lifecycle_stats, write_fsv_stats},
    main_lifecycle::EditorExitReason,
};

impl EditorApp {
    pub(super) fn handle_fsv_exit(
        &mut self,
        event_loop: &ActiveEventLoop,
        snapshot: &OwnedEditorFsvSnapshot,
    ) -> bool {
        let Some(target_frames) = self.fsv.target_frames else {
            return false;
        };
        if snapshot.render_stats.frame_index < target_frames {
            return false;
        }

        self.lifecycle
            .record_exit_request(EditorExitReason::FsvTargetReached);
        let lifecycle = self.shutdown_runtime(EditorExitReason::FsvTargetReached);
        self.write_fsv_stats(snapshot, &lifecycle, "wrote app/runtime FSV stats");
        event_loop.exit();
        true
    }

    pub(super) fn write_periodic_fsv_stats(&mut self, snapshot: &OwnedEditorFsvSnapshot) {
        let Some(interval) = self.fsv.stats_interval_frames else {
            return;
        };
        if self.fsv.stats_path.is_none() {
            return;
        }
        let frame = snapshot.render_stats.frame_index;
        if frame < self.fsv.last_periodic_stats_frame.saturating_add(interval) {
            return;
        }
        self.fsv.last_periodic_stats_frame = frame;
        let lifecycle = self.runtime.lifecycle_report();
        self.write_fsv_stats(snapshot, &lifecycle, "wrote periodic app/runtime FSV stats");
    }

    pub(super) fn write_latest_fsv_stats(&self, lifecycle: &LifecycleReport) {
        if let Some(snapshot) = &self.last_snapshot {
            self.write_fsv_stats(snapshot, lifecycle, "wrote lifecycle app/runtime FSV stats");
        } else {
            self.write_fsv_lifecycle_stats(lifecycle, "wrote lifecycle-only FSV stats");
        }
    }

    fn write_fsv_lifecycle_stats(
        &self,
        lifecycle: &LifecycleReport,
        success_message: &'static str,
    ) {
        if let Some(path) = &self.fsv.stats_path {
            let editor_lifecycle = self.lifecycle.evidence();
            match write_fsv_lifecycle_stats(
                path,
                WINDOW_TITLE,
                &self.build_identity,
                lifecycle,
                &editor_lifecycle,
            ) {
                Ok(()) => debug!(
                    path = %path.display(),
                    exit_reason = editor_lifecycle.last_exit_reason,
                    success_message
                ),
                Err(err) => {
                    error!(path = %path.display(), error = %err, "failed to write lifecycle-only FSV stats")
                }
            }
        }
    }

    fn write_fsv_stats(
        &self,
        snapshot: &OwnedEditorFsvSnapshot,
        lifecycle: &LifecycleReport,
        success_message: &'static str,
    ) {
        if let Some(path) = &self.fsv.stats_path {
            let borrowed = snapshot.borrowed();
            let editor_lifecycle = self.lifecycle.evidence();
            match write_fsv_stats(
                path,
                WINDOW_TITLE,
                &self.build_identity,
                &borrowed,
                lifecycle,
                &editor_lifecycle,
            ) {
                Ok(()) => debug!(
                    path = %path.display(),
                    frame = snapshot.render_stats.frame_index,
                    success_message
                ),
                Err(err) => {
                    error!(path = %path.display(), frame = snapshot.render_stats.frame_index, error = %err, "failed to write app/runtime FSV stats")
                }
            }
        }
    }
}
