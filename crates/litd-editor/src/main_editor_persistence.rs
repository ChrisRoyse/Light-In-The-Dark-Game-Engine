#[cfg(test)]
use std::sync::atomic::{AtomicU64, Ordering};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

use litd_editor::shell::{
    EditorMode, EditorShellPersistence, EditorShellPlan, WorldViewCameraState, persist_shell_state,
    restore_shell_state, switch_editor_mode,
};
use litd_engine::{EngineError, math::Vec3, render::ui::UiRenderSettings};
use serde::{Deserialize, Serialize};
use tracing::info;

const STATE_SCHEMA_VERSION: u32 = 3;
const PREVIOUS_SCHEMA_VERSION: u32 = 2;
const LEGACY_SCHEMA_VERSION: u32 = 1;
const STATE_RECORD_KIND: &str = "litd.editor.shell_state";
const STATE_ENV: &str = "LITD_EDITOR_SHELL_STATE";
const MODE_ENV: &str = "LITD_EDITOR_MODE";
#[cfg(test)]
static TEST_STATE_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone)]
pub struct ShellStateStore {
    path: PathBuf,
    loaded_from_disk: bool,
    save_count: u32,
}

#[derive(Debug, Serialize, Deserialize)]
struct ShellStateFile {
    schema_version: u32,
    record_kind: String,
    persistence: EditorShellPersistence,
}

impl ShellStateStore {
    pub fn from_env() -> Result<Self, EngineError> {
        let path = match env::var(STATE_ENV) {
            Ok(value) if value.trim().is_empty() => {
                return invalid_persistence("path.env", "LITD_EDITOR_SHELL_STATE is empty");
            }
            Ok(value) => absolute_or_workspace_relative(PathBuf::from(value)),
            Err(env::VarError::NotPresent) => default_state_path_for_build(),
            Err(err) => {
                return invalid_persistence("path.env", format!("{STATE_ENV}: {err}"));
            }
        };
        Ok(Self::new(path))
    }

    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            loaded_from_disk: false,
            save_count: 0,
        }
    }

    pub fn load_or_initialize(
        &mut self,
        settings: UiRenderSettings,
        default_plan: EditorShellPlan,
    ) -> Result<EditorShellPlan, EngineError> {
        settings.validate()?;
        let mut plan = if self.path.exists() {
            self.loaded_from_disk = true;
            self.load_plan(settings, &default_plan)?
        } else {
            self.loaded_from_disk = false;
            default_plan
        };
        if let Some(mode) = mode_override_from_env()? {
            plan = switch_editor_mode(&plan, mode)?;
        }
        self.save_plan(&plan)?;
        Ok(plan)
    }

    pub fn save_plan(&mut self, plan: &EditorShellPlan) -> Result<(), EngineError> {
        let persistence = persist_shell_state(plan)?;
        let record = ShellStateFile {
            schema_version: STATE_SCHEMA_VERSION,
            record_kind: STATE_RECORD_KIND.to_string(),
            persistence,
        };
        let json = serde_json::to_string_pretty(&record).map_err(|error| {
            EngineError::SerializationFailed {
                format: "json",
                reason: format!("serialize {}: {error}", self.path.display()),
            }
        })?;
        write_state_file(&self.path, json.as_bytes())?;
        self.save_count = self.save_count.saturating_add(1);
        Ok(())
    }

    pub fn path_display(&self) -> String {
        self.path.display().to_string()
    }

    pub fn loaded_from_disk(&self) -> bool {
        self.loaded_from_disk
    }

    pub fn save_count(&self) -> u32 {
        self.save_count
    }

    fn load_plan(
        &self,
        settings: UiRenderSettings,
        default_plan: &EditorShellPlan,
    ) -> Result<EditorShellPlan, EngineError> {
        let text = fs::read_to_string(&self.path).map_err(|error| {
            io_persistence("read", format!("read {}: {error}", self.path.display()))
        })?;
        let mut record = serde_json::from_str::<ShellStateFile>(&text).map_err(|error| {
            EngineError::SerializationFailed {
                format: "json",
                reason: format!("parse {}: {error}", self.path.display()),
            }
        })?;
        if record.record_kind != STATE_RECORD_KIND {
            return invalid_persistence(
                "record_kind",
                format!(
                    "{} has record_kind '{}', expected '{STATE_RECORD_KIND}'",
                    self.path.display(),
                    record.record_kind
                ),
            );
        }
        match record.schema_version {
            STATE_SCHEMA_VERSION => {}
            PREVIOUS_SCHEMA_VERSION => migrate_previous_stock_camera(
                &self.path,
                &mut record.persistence,
                previous_schema_two_camera(),
                default_plan.viewport.camera,
                "schema 2 ED11 close-up",
            )?,
            LEGACY_SCHEMA_VERSION => migrate_legacy_schema_one_camera(
                &self.path,
                &mut record.persistence,
                default_plan.viewport.camera,
            )?,
            version => {
                return invalid_persistence(
                    "schema_version",
                    format!(
                        "{} has schema_version {}, expected {STATE_SCHEMA_VERSION}",
                        self.path.display(),
                        version
                    ),
                );
            }
        }
        restore_shell_state(settings, &record.persistence)
    }
}

fn migrate_legacy_schema_one_camera(
    path: &Path,
    persistence: &mut EditorShellPersistence,
    current_default_camera: WorldViewCameraState,
) -> Result<(), EngineError> {
    migrate_previous_stock_camera(
        path,
        persistence,
        legacy_top_down_default_camera(),
        current_default_camera,
        "schema 1 legacy top-down",
    )
}

fn migrate_previous_stock_camera(
    path: &Path,
    persistence: &mut EditorShellPersistence,
    previous_stock_camera: WorldViewCameraState,
    current_default_camera: WorldViewCameraState,
    previous_label: &'static str,
) -> Result<(), EngineError> {
    persistence.camera.validate()?;
    if camera_approximately_eq(persistence.camera, previous_stock_camera) {
        info!(
            path = %path.display(),
            previous_label,
            from_distance = persistence.camera.distance,
            to_distance = current_default_camera.distance,
            "migrating editor shell previous stock world camera to current ED11 vista default"
        );
        persistence.camera = current_default_camera;
    } else {
        info!(
            path = %path.display(),
            distance = persistence.camera.distance,
            "preserving user-edited editor shell camera while migrating schema 1 shell state"
        );
    }
    Ok(())
}

fn previous_schema_two_camera() -> WorldViewCameraState {
    WorldViewCameraState {
        target_world: Vec3::new(0.0, 0.0, -24.0),
        distance: 128.0,
        yaw_degrees: 38.0,
        pitch_degrees: -44.0,
    }
}

fn legacy_top_down_default_camera() -> WorldViewCameraState {
    WorldViewCameraState {
        target_world: Vec3::new(0.0, 0.0, -20.0),
        distance: 168.0,
        yaw_degrees: 45.0,
        pitch_degrees: -60.0,
    }
}

fn camera_approximately_eq(left: WorldViewCameraState, right: WorldViewCameraState) -> bool {
    const EPSILON: f32 = 0.001;
    (left.target_world - right.target_world).abs().max_element() <= EPSILON
        && (left.distance - right.distance).abs() <= EPSILON
        && (left.yaw_degrees - right.yaw_degrees).abs() <= EPSILON
        && (left.pitch_degrees - right.pitch_degrees).abs() <= EPSILON
}

fn write_state_file(path: &Path, bytes: &[u8]) -> Result<(), EngineError> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|error| {
            io_persistence("mkdir", format!("create {}: {error}", parent.display()))
        })?;
    }
    let tmp_path = path.with_extension("json.tmp");
    fs::write(&tmp_path, bytes).map_err(|error| {
        io_persistence(
            "write_tmp",
            format!("write {}: {error}", tmp_path.display()),
        )
    })?;
    if path.exists() {
        fs::remove_file(path).map_err(|error| {
            io_persistence("replace", format!("remove {}: {error}", path.display()))
        })?;
    }
    fs::rename(&tmp_path, path).map_err(|error| {
        io_persistence(
            "rename",
            format!(
                "rename {} -> {}: {error}",
                tmp_path.display(),
                path.display()
            ),
        )
    })
}

#[cfg(not(test))]
fn default_state_path_for_build() -> PathBuf {
    workspace_root()
        .join("tmp")
        .join("litd-editor-shell-state.json")
}

#[cfg(test)]
fn default_state_path_for_build() -> PathBuf {
    let index = TEST_STATE_COUNTER.fetch_add(1, Ordering::Relaxed);
    workspace_root().join("tmp").join(format!(
        "litd-editor-shell-state-runtime-test-{}-{index}.json",
        std::process::id()
    ))
}

fn absolute_or_workspace_relative(path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        path
    } else {
        workspace_root().join(path)
    }
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("litd-editor must live under the workspace crates directory")
        .to_path_buf()
}

fn mode_override_from_env() -> Result<Option<EditorMode>, EngineError> {
    match env::var(MODE_ENV) {
        Ok(value) => parse_mode(&value).map(Some),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(err) => invalid_persistence("mode.env", format!("{MODE_ENV}: {err}")),
    }
}

fn parse_mode(value: &str) -> Result<EditorMode, EngineError> {
    let normalized = value.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    match normalized.as_str() {
        "terrain" => Ok(EditorMode::Terrain),
        "objects" => Ok(EditorMode::Objects),
        "triggers" => Ok(EditorMode::Triggers),
        "cinematics" => Ok(EditorMode::Cinematics),
        "vfx" => Ok(EditorMode::Vfx),
        "ai_co_author" | "aicoauthor" | "ai" => Ok(EditorMode::AiCoAuthor),
        _ => invalid_persistence("mode.env", format!("unknown {MODE_ENV} '{value}'")),
    }
}

fn io_persistence(field: &'static str, reason: String) -> EngineError {
    persistence_error(format!("io.{field}"), reason)
}

fn invalid_persistence<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineError> {
    Err(persistence_error(field, reason))
}

fn persistence_error(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::UiRenderInvalidConfig {
        field: format!("editor.shell.persistence.{}", field.into()),
        reason: reason.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use litd_editor::shell::{DockPanelKind, build_editor_shell_plan, pop_out_panel};
    use litd_engine::math::Vec2;
    use litd_engine::render::ui::UiRect;

    #[test]
    fn shell_state_store_writes_and_restores_real_file() {
        let path = test_state_path("roundtrip");
        let _ = fs::remove_file(&path);
        let settings = UiRenderSettings {
            viewport_width: 1920.0,
            viewport_height: 1080.0,
        };
        let base = build_editor_shell_plan(settings).unwrap();
        let switched = switch_editor_mode(&base, EditorMode::Vfx).unwrap();
        let floating = UiRect::new(Vec2::new(1200.0, 120.0), Vec2::new(1800.0, 840.0)).unwrap();
        let popped = pop_out_panel(&switched, DockPanelKind::RightInspector, floating).unwrap();
        let mut writer = ShellStateStore::new(path.clone());

        writer.save_plan(&popped).unwrap();

        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"schema_version\": 3"));
        assert!(text.contains("\"active_mode\": \"Vfx\""));
        assert!(text.contains("\"docked\": false"));

        let mut reader = ShellStateStore::new(path.clone());
        let restored = reader.load_or_initialize(settings, base).unwrap();
        let inspector = restored.panel(DockPanelKind::RightInspector).unwrap();

        assert!(reader.loaded_from_disk());
        assert_eq!(restored.active_mode, EditorMode::Vfx);
        assert!(!inspector.docked);
        assert_eq!(inspector.floating_rect_px, Some(floating));
        assert_eq!(reader.save_count(), 1);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn schema_one_legacy_default_camera_migrates_to_current_default() {
        let path = test_state_path("schema-one-camera-migration");
        let _ = fs::remove_file(&path);
        let settings = UiRenderSettings {
            viewport_width: 1920.0,
            viewport_height: 1080.0,
        };
        let base = build_editor_shell_plan(settings).unwrap();
        let mut legacy_plan = base.clone();
        legacy_plan.viewport.camera = legacy_top_down_default_camera();
        write_test_state_record(&path, LEGACY_SCHEMA_VERSION, &legacy_plan);

        let mut store = ShellStateStore::new(path.clone());
        let restored = store.load_or_initialize(settings, base.clone()).unwrap();

        assert!(store.loaded_from_disk());
        assert_eq!(restored.viewport.camera, base.viewport.camera);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"schema_version\": 3"));
        assert!(text.contains("\"distance\": 190.0"));
        assert!(!text.contains("\"distance\": 168.0"));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn schema_two_previous_default_camera_migrates_to_current_vista() {
        let path = test_state_path("schema-two-camera-migration");
        let _ = fs::remove_file(&path);
        let settings = UiRenderSettings {
            viewport_width: 1920.0,
            viewport_height: 1080.0,
        };
        let base = build_editor_shell_plan(settings).unwrap();
        let mut previous_plan = base.clone();
        previous_plan.viewport.camera = previous_schema_two_camera();
        write_test_state_record(&path, PREVIOUS_SCHEMA_VERSION, &previous_plan);

        let mut store = ShellStateStore::new(path.clone());
        let restored = store.load_or_initialize(settings, base.clone()).unwrap();

        assert!(store.loaded_from_disk());
        assert_eq!(restored.viewport.camera, base.viewport.camera);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"schema_version\": 3"));
        assert!(text.contains("\"distance\": 190.0"));
        assert!(!text.contains("\"distance\": 128.0"));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn schema_one_custom_camera_is_preserved_while_file_is_upgraded() {
        let path = test_state_path("schema-one-custom-camera");
        let _ = fs::remove_file(&path);
        let settings = UiRenderSettings {
            viewport_width: 1920.0,
            viewport_height: 1080.0,
        };
        let base = build_editor_shell_plan(settings).unwrap();
        let mut custom_plan = base.clone();
        custom_plan.viewport.camera.distance = 140.0;
        custom_plan.viewport.camera.yaw_degrees = 22.0;
        write_test_state_record(&path, LEGACY_SCHEMA_VERSION, &custom_plan);

        let mut store = ShellStateStore::new(path.clone());
        let restored = store.load_or_initialize(settings, base).unwrap();

        assert_eq!(restored.viewport.camera, custom_plan.viewport.camera);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"schema_version\": 3"));
        assert!(text.contains("\"distance\": 140.0"));
        assert!(text.contains("\"yaw_degrees\": 22.0"));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn invalid_shell_state_file_fails_loud() {
        let path = test_state_path("invalid");
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, "{not-json}\n").unwrap();
        let settings = UiRenderSettings {
            viewport_width: 1920.0,
            viewport_height: 1080.0,
        };
        let base = build_editor_shell_plan(settings).unwrap();
        let mut store = ShellStateStore::new(path.clone());

        match store.load_or_initialize(settings, base) {
            Err(EngineError::SerializationFailed { format, reason }) => {
                assert_eq!(format, "json");
                assert!(reason.contains("parse"));
                assert!(reason.contains("key must be a string"));
            }
            other => panic!("expected JSON parse failure, got {other:?}"),
        }
        fs::remove_file(path).unwrap();
    }

    fn test_state_path(name: &str) -> PathBuf {
        workspace_root().join("tmp").join(format!(
            "litd-editor-shell-state-test-{name}-{}.json",
            std::process::id()
        ))
    }

    fn write_test_state_record(path: &Path, schema_version: u32, plan: &EditorShellPlan) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let record = ShellStateFile {
            schema_version,
            record_kind: STATE_RECORD_KIND.to_string(),
            persistence: persist_shell_state(plan).unwrap(),
        };
        let json = serde_json::to_string_pretty(&record).unwrap();
        fs::write(path, json).unwrap();
    }
}
