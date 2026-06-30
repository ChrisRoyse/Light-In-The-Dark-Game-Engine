use std::{fs, path::PathBuf};

use litd_editor::editor_commands::{
    COMMAND_MODE_TERRAIN, COMMAND_MODE_VFX, COMMAND_OPEN_PALETTE, EditorKeyChord,
};
use litd_editor::shell::build_editor_shell_plan;
use litd_engine::render::ui::UiRenderSettings;

use super::super::*;

fn state_path(runtime: &EditorShellRuntime) -> PathBuf {
    PathBuf::from(runtime.evidence().state_path)
}

fn read_state(runtime: &EditorShellRuntime) -> serde_json::Value {
    let path = state_path(runtime);
    let text = fs::read_to_string(&path).expect("shell-state source of truth must exist");
    serde_json::from_str(&text).expect("shell-state source of truth must parse")
}

fn active_mode(state: &serde_json::Value) -> &serde_json::Value {
    &state["persistence"]["active_mode"]
}

#[test]
fn palette_search_and_hotkey_invoke_same_command_operation() {
    let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    let path = state_path(&runtime);
    let before = read_state(&runtime);
    println!(
        "issue1217 palette_hotkey before path={} active_mode={} save_count={}",
        path.display(),
        active_mode(&before),
        runtime.evidence().state_save_count
    );

    let palette = runtime
        .invoke_editor_command_search("vfx", "palette")
        .unwrap();
    let after_palette = read_state(&runtime);
    println!(
        "issue1217 palette_hotkey after_palette command={} active_mode={} source={}",
        palette.command_id,
        active_mode(&after_palette),
        runtime.last_command_source
    );

    runtime
        .invoke_editor_command_by_id(COMMAND_MODE_TERRAIN, "palette")
        .unwrap();
    let reset = read_state(&runtime);
    let hotkey = runtime
        .invoke_editor_keybinding(&EditorKeyChord::alt("5"))
        .unwrap();
    let after_hotkey = read_state(&runtime);
    println!(
        "issue1217 palette_hotkey after_hotkey command={} reset_mode={} active_mode={} source={}",
        hotkey.command_id,
        active_mode(&reset),
        active_mode(&after_hotkey),
        runtime.last_command_source
    );

    assert!(palette.known);
    assert!(hotkey.known);
    assert_eq!(palette.command_id, COMMAND_MODE_VFX);
    assert_eq!(hotkey.command_id, COMMAND_MODE_VFX);
    assert_eq!(active_mode(&after_palette), "Vfx");
    assert_eq!(active_mode(&reset), "Terrain");
    assert_eq!(active_mode(&after_hotkey), "Vfx");
    assert_eq!(runtime.command_invocation_count, 3);
}

#[test]
fn unknown_command_is_noop_with_identical_state_file() {
    let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    let path = state_path(&runtime);
    let before = fs::read_to_string(&path).unwrap();
    println!(
        "issue1217 unknown before path={} bytes={}",
        path.display(),
        before.len()
    );

    let outcome = runtime
        .invoke_editor_command_by_id("editor.command.missing", "palette")
        .unwrap();
    let after = fs::read_to_string(&path).unwrap();
    println!(
        "issue1217 unknown after known={} bytes={} invocations={}",
        outcome.known,
        after.len(),
        runtime.command_invocation_count
    );

    assert!(!outcome.known);
    assert_eq!(after, before);
    assert_eq!(runtime.command_invocation_count, 0);
}

#[test]
fn rebinding_command_persists_to_shell_state_and_reloads() {
    let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    let path = state_path(&runtime);
    let before = read_state(&runtime);
    println!(
        "issue1217 rebind before path={} bindings={}",
        path.display(),
        before["command_keybindings"]["bindings"]
    );

    runtime
        .rebind_editor_command(COMMAND_MODE_VFX, EditorKeyChord::command("V"))
        .unwrap();
    let after = read_state(&runtime);
    println!(
        "issue1217 rebind after bindings={}",
        after["command_keybindings"]["bindings"]
    );

    assert!(
        after["command_keybindings"]["bindings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|binding| {
                binding["command_id"] == COMMAND_MODE_VFX
                    && binding["key_chord"]["key"] == "V"
                    && binding["key_chord"]["command"] == true
            })
    );

    let settings = UiRenderSettings {
        viewport_width: 1920.0,
        viewport_height: 1080.0,
    };
    let mut reloaded = ShellStateStore::new(path.clone());
    let _ = reloaded
        .load_or_initialize(settings, build_editor_shell_plan(settings).unwrap())
        .unwrap();
    assert!(
        reloaded
            .command_keybindings()
            .bindings
            .iter()
            .any(|binding| {
                binding.command_id == COMMAND_MODE_VFX
                    && binding.key_chord == EditorKeyChord::command("V")
            })
    );
    let _ = fs::remove_file(path);
}

#[test]
fn conflicting_persisted_keybindings_fail_loud_before_load() {
    let runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    let path = state_path(&runtime);
    let mut state = read_state(&runtime);
    let bindings = state["command_keybindings"]["bindings"]
        .as_array_mut()
        .unwrap();
    let vfx = bindings
        .iter_mut()
        .find(|binding| binding["command_id"] == COMMAND_MODE_VFX)
        .expect("default VFX keybinding must exist");
    vfx["key_chord"] =
        serde_json::json!({"key": "F", "command": false, "shift": false, "alt": false});
    fs::write(&path, serde_json::to_string_pretty(&state).unwrap()).unwrap();
    println!(
        "issue1217 conflict before_load path={} bindings={}",
        path.display(),
        state["command_keybindings"]["bindings"]
    );

    let settings = UiRenderSettings {
        viewport_width: 1920.0,
        viewport_height: 1080.0,
    };
    let mut store = ShellStateStore::new(path.clone());
    match store.load_or_initialize(settings, build_editor_shell_plan(settings).unwrap()) {
        Err(EngineError::UiRenderInvalidConfig { field, reason }) => {
            println!("issue1217 conflict after_load field={field} reason={reason}");
            assert_eq!(field, "editor.commands.keybinding.conflict");
            assert!(reason.contains("F is bound to both"));
        }
        other => panic!("expected keybinding conflict failure, got {other:?}"),
    }
    let _ = fs::remove_file(path);
}

#[test]
fn palette_open_command_is_registered_and_does_not_write_shell_state() {
    let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    let path = state_path(&runtime);
    let before = fs::read_to_string(&path).unwrap();

    let outcome = runtime
        .invoke_editor_keybinding(&EditorKeyChord::command("K"))
        .unwrap();
    let after = fs::read_to_string(&path).unwrap();
    println!(
        "issue1217 open_palette command={} open={} bytes_before={} bytes_after={}",
        outcome.command_id,
        runtime.command_palette_open,
        before.len(),
        after.len()
    );

    assert_eq!(outcome.command_id, COMMAND_OPEN_PALETTE);
    assert!(runtime.command_palette_open);
    assert_eq!(after, before);
}
