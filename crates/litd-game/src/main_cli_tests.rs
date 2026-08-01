//! CLI unit tests for litd-game (kept out of main.rs for the <500-line ratchet).

use super::*;

#[test]
fn cli_requires_explicit_package_path() {
    let error = run_from_args(Vec::<String>::new()).unwrap_err().to_string();
    assert!(error.contains("missing --package"));
}

#[test]
fn cli_rejects_unknown_arguments() {
    let error = run_from_args(["--standalone", "game.exe"])
        .unwrap_err()
        .to_string();
    assert!(error.contains("unknown argument --standalone"));
}

#[test]
fn cli_rejects_zero_max_frames() {
    let error = run_from_args(["--package", "game.litdgame", "--max-frames", "0"])
        .unwrap_err()
        .to_string();
    assert!(error.contains("--max-frames must be greater than zero"));
}

#[test]
fn cli_accepts_explicit_validate_only_mode() {
    let cli = parse_args([
        "--package",
        "game.litdgame",
        "--readback",
        "package.json",
        "--validate-only",
    ])
    .unwrap();
    assert!(cli.validate_only);
    assert_eq!(cli.package_path, PathBuf::from("game.litdgame"));
    assert_eq!(cli.readback_path, Some(PathBuf::from("package.json")));
    assert_eq!(cli.quality, None);
}

#[test]
fn cli_accepts_explicit_low_quality_mode() {
    let cli = parse_args(["--package", "game.litdgame", "--quality", "low"]).unwrap();

    assert_eq!(cli.quality, Some(GraphicsQualityTier::Low.settings()));
}

#[test]
fn cli_gpu_validation_defaults_off_and_opts_in() {
    // #1460: per-frame GPU validation is a diagnostics opt-in; the release
    // frame path must not block on it by default.
    let default_cli = parse_args(["--package", "game.litdgame"]).unwrap();
    assert!(!default_cli.gpu_validation);
    let opted_in = parse_args(["--package", "game.litdgame", "--gpu-validation"]).unwrap();
    assert!(opted_in.gpu_validation);
}

#[test]
fn cli_rejects_duplicate_gpu_validation() {
    let error = run_from_args([
        "--package",
        "game.litdgame",
        "--gpu-validation",
        "--gpu-validation",
    ])
    .unwrap_err()
    .to_string();
    assert!(error.contains("--gpu-validation was provided twice"));
}

#[test]
fn cli_hidden_window_defaults_off_and_opts_in() {
    let default_cli = parse_args(["--package", "game.litdgame"]).unwrap();
    assert!(!default_cli.hidden_window);
    let opted_in = parse_args(["--package", "game.litdgame", "--hidden-window"]).unwrap();
    assert!(opted_in.hidden_window);
}

#[test]
fn cli_rejects_duplicate_hidden_window() {
    let error = run_from_args([
        "--package",
        "game.litdgame",
        "--hidden-window",
        "--hidden-window",
    ])
    .unwrap_err()
    .to_string();
    assert!(error.contains("--hidden-window was provided twice"));
}

#[test]
fn cli_rejects_unknown_quality_mode() {
    let error = run_from_args(["--package", "game.litdgame", "--quality", "potato"])
        .unwrap_err()
        .to_string();
    assert!(error.contains("unknown quality tier potato"));
}

#[test]
fn cli_accepts_inject_ability_mask_for_fsv() {
    let cli = parse_args(["--package", "game.litdgame", "--inject-ability-mask", "1"]).unwrap();
    assert_eq!(cli.inject_ability_mask, Some(1));
    let default_cli = parse_args(["--package", "game.litdgame"]).unwrap();
    assert_eq!(default_cli.inject_ability_mask, None);
}

#[test]
fn cli_rejects_invalid_inject_ability_mask() {
    let error = run_from_args(["--package", "game.litdgame", "--inject-ability-mask", "0"])
        .unwrap_err()
        .to_string();
    assert!(error.contains("1..=15"));
}

#[test]
fn cli_accepts_replay_viewer_controls() {
    let cli = parse_args([
        "--package",
        "game.litdgame",
        "--replay-viewer",
        "match.ron",
        "--replay-speed",
        "4",
        "--replay-perspective",
        "1",
        "--replay-start-tick",
        "1000",
        "--replay-paused",
    ])
    .unwrap();
    assert_eq!(cli.replay_viewer_path, Some(PathBuf::from("match.ron")));
    assert_eq!(cli.replay_speed, ReplaySpeed::Quad);
    assert_eq!(cli.replay_perspective, 1);
    assert!(cli.replay_paused);
    assert_eq!(cli.replay_start_tick, Some(1000));
}

#[test]
fn cli_rejects_invalid_replay_controls() {
    let speed = parse_args(["--package", "game.litdgame", "--replay-speed", "turbo"])
        .unwrap_err()
        .to_string();
    assert!(speed.contains("expected 0.5, 1, 2, 4, or 8"));

    let perspective = parse_args(["--package", "game.litdgame", "--replay-perspective", "-1"])
        .unwrap_err()
        .to_string();
    assert!(perspective.contains("player id must be a u32"));
}
