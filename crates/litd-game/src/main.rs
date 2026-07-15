//! `litd-game` — the game runner. Runs packaged `.litdgame` artifacts only
//! through the LitD runtime.

mod lan_bot;
mod lan_cli;
mod lan_error;
mod lan_lobby;
mod lan_lockstep;
mod lan_protocol;
mod lan_run;
mod lan_transport;
mod runtime_audio;
mod runtime_host;
mod runtime_host_module;
mod runtime_renderer;
mod runtime_state;
mod runtime_state_writer;

#[cfg(test)]
mod runtime_audio_tests;

use std::{
    env, fs,
    path::{Path, PathBuf},
    process,
};

use litd_engine::{
    EngineError,
    game_package::{
        RuntimeGameRunReport, build_runtime_game_run_report, load_runtime_locked_package,
    },
    performance_quality::{GraphicsQualitySettings, GraphicsQualityTier},
};

use runtime_host::{RuntimeHostConfig, RuntimeHostFinalReport, run_runtime_host};

// #1532: install the shared counting allocator as the process global allocator so
// `FrameStats.allocations` reflects REAL per-frame heap allocations (was hardcoded 0).
#[global_allocator]
static GLOBAL: litd_engine::frame_alloc::CountingAllocator =
    litd_engine::frame_alloc::CountingAllocator;

fn main() {
    litd_engine::init_logging();
    // #1787: a `--lan-*` invocation routes into the headless LAN match flow (no window / GPU)
    // before the normal packaged-runtime path. Fail loud typed on any LAN error.
    let raw_args: Vec<String> = env::args().skip(1).collect();
    if lan_cli::is_lan_invocation(&raw_args) {
        if let Err(error) = lan_cli::run_lan(&raw_args) {
            tracing::error!(
                error = %error,
                code = error.code(),
                "LitD LAN match flow failed closed"
            );
            eprintln!("litd-game LAN error [{}]: {error}", error.code());
            process::exit(1);
        }
        return;
    }
    match run_from_env() {
        Ok(RunnerOutcome::Validated(report)) => print_validated_report(&report),
        Ok(RunnerOutcome::Ran(report)) => print_runtime_report(&report),
        Err(error) => {
            tracing::error!(
                error = %error,
                code = "LITD-GAME-RUNNER-FAILED",
                "LitD game runner failed closed"
            );
            eprintln!("litd-game error: {error}");
            process::exit(1);
        }
    }
}

fn run_from_env() -> Result<RunnerOutcome, EngineError> {
    run_from_args(env::args().skip(1))
}

fn run_from_args<I, S>(args: I) -> Result<RunnerOutcome, EngineError>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let cli = parse_args(args)?;
    let readback = load_runtime_locked_package(&cli.package_path, "litd-game-cli")?;
    let report = build_runtime_game_run_report(&readback);
    if let Some(path) = cli.readback_path {
        write_report_with_readback(&path, &report)?;
    }
    if cli.validate_only {
        return Ok(RunnerOutcome::Validated(Box::new(report)));
    }
    let runtime_report = run_runtime_host(
        readback,
        RuntimeHostConfig {
            runtime_state_path: cli.runtime_state_path,
            max_frames: cli.max_frames,
            quality: cli.quality,
            gpu_validation: cli.gpu_validation,
            window_visible: !cli.hidden_window,
        },
    )?;
    Ok(RunnerOutcome::Ran(Box::new(runtime_report)))
}

#[derive(Debug)]
enum RunnerOutcome {
    Validated(Box<RuntimeGameRunReport>),
    Ran(Box<RuntimeHostFinalReport>),
}

// `GraphicsQualitySettings` carries f32 upscale knobs (#1741), so it is `PartialEq`
// but not `Eq`; this args struct follows suit.
#[derive(Debug, Clone, PartialEq)]
struct CliArgs {
    package_path: PathBuf,
    readback_path: Option<PathBuf>,
    runtime_state_path: Option<PathBuf>,
    validate_only: bool,
    max_frames: Option<u64>,
    quality: Option<GraphicsQualitySettings>,
    gpu_validation: bool,
    hidden_window: bool,
}

fn parse_args<I, S>(args: I) -> Result<CliArgs, EngineError>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut args = args.into_iter().map(Into::into).peekable();
    let mut package_path = None;
    let mut readback_path = None;
    let mut runtime_state_path = None;
    let mut validate_only = false;
    let mut max_frames = None;
    let mut quality = None;
    let mut gpu_validation = false;
    let mut hidden_window = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--package" => {
                if package_path.is_some() {
                    return invalid_cli("package", "package path was provided more than once");
                }
                let value = args
                    .next()
                    .ok_or_else(|| cli_error("package", "--package requires a path"))?;
                package_path = Some(PathBuf::from(value));
            }
            "--readback" => {
                if readback_path.is_some() {
                    return invalid_cli("readback", "readback path was provided more than once");
                }
                let value = args
                    .next()
                    .ok_or_else(|| cli_error("readback", "--readback requires a path"))?;
                readback_path = Some(PathBuf::from(value));
            }
            "--runtime-state" => {
                if runtime_state_path.is_some() {
                    return invalid_cli(
                        "runtime_state",
                        "runtime state path was provided more than once",
                    );
                }
                let value = args
                    .next()
                    .ok_or_else(|| cli_error("runtime_state", "--runtime-state requires a path"))?;
                runtime_state_path = Some(PathBuf::from(value));
            }
            "--validate-only" => {
                if validate_only {
                    return invalid_cli("validate_only", "--validate-only was provided twice");
                }
                validate_only = true;
            }
            "--gpu-validation" => {
                if gpu_validation {
                    return invalid_cli("gpu_validation", "--gpu-validation was provided twice");
                }
                gpu_validation = true;
            }
            "--hidden-window" => {
                if hidden_window {
                    return invalid_cli("hidden_window", "--hidden-window was provided twice");
                }
                hidden_window = true;
            }
            "--max-frames" => {
                if max_frames.is_some() {
                    return invalid_cli("max_frames", "--max-frames was provided more than once");
                }
                let value = args
                    .next()
                    .ok_or_else(|| cli_error("max_frames", "--max-frames requires a number"))?;
                let parsed = value.parse::<u64>().map_err(|error| {
                    cli_error(
                        "max_frames",
                        format!("--max-frames must be an integer: {error}"),
                    )
                })?;
                if parsed == 0 {
                    return invalid_cli("max_frames", "--max-frames must be greater than zero");
                }
                max_frames = Some(parsed);
            }
            "--quality" => {
                if quality.is_some() {
                    return invalid_cli("quality", "--quality was provided more than once");
                }
                let value = args
                    .next()
                    .ok_or_else(|| cli_error("quality", "--quality requires a tier"))?;
                quality = Some(parse_quality_tier(&value)?.settings());
            }
            "--help" | "-h" => {
                return invalid_cli("help", usage());
            }
            other => {
                return invalid_cli("argument", format!("unknown argument {other}; {}", usage()));
            }
        }
    }
    let package_path = package_path
        .ok_or_else(|| cli_error("package", format!("missing --package; {}", usage())))?;
    Ok(CliArgs {
        package_path,
        readback_path,
        runtime_state_path,
        validate_only,
        max_frames,
        quality,
        gpu_validation,
        hidden_window,
    })
}

fn parse_quality_tier(value: &str) -> Result<GraphicsQualityTier, EngineError> {
    match value {
        "low" => Ok(GraphicsQualityTier::Low),
        "medium" => Ok(GraphicsQualityTier::Medium),
        "high" => Ok(GraphicsQualityTier::High),
        "ultra" => Ok(GraphicsQualityTier::Ultra),
        other => invalid_cli(
            "quality",
            format!("unknown quality tier {other}; expected low, medium, high, or ultra"),
        ),
    }
}

fn write_report_with_readback(
    path: &Path,
    report: &RuntimeGameRunReport,
) -> Result<(), EngineError> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|error| {
            cli_error(
                "readback.parent",
                format!("create {}: {error}", parent.display()),
            )
        })?;
    }
    let bytes =
        serde_json::to_vec_pretty(report).map_err(|error| EngineError::SerializationFailed {
            format: "json",
            reason: format!("serialize litd-game readback: {error}"),
        })?;
    fs::write(path, &bytes).map_err(|error| {
        cli_error(
            "readback.write",
            format!("write {}: {error}", path.display()),
        )
    })?;
    let readback = fs::read(path)
        .map_err(|error| cli_error("readback.read", format!("read {}: {error}", path.display())))?;
    if readback != bytes {
        return invalid_cli("readback.verify", "readback JSON changed after write");
    }
    Ok(())
}

fn usage() -> &'static str {
    "usage: litd-game --package <path.litdgame[.json]> [--readback <package-report.json>] [--runtime-state <state.json>] [--max-frames <n>] [--quality <low|medium|high|ultra>] [--validate-only] [--gpu-validation] [--hidden-window]"
}

fn invalid_cli<T>(field: impl Into<String>, reason: impl Into<String>) -> Result<T, EngineError> {
    Err(cli_error(field, reason))
}

fn cli_error(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    let field = format!("litd_game.cli.{}", field.into());
    let reason = reason.into();
    tracing::error!(
        field = %field,
        reason = %reason,
        code = "LITD-GAME-CLI-VALIDATION",
        "litd-game CLI rejected invocation"
    );
    EngineError::GamePackageInvalidConfig { field, reason }
}

fn print_validated_report(report: &RuntimeGameRunReport) {
    tracing::info!(
        runtime_id = %report.runtime_id,
        package_id = %report.package_id,
        package_sha256 = %report.package_sha256,
        manifest_integrity_verified = report.manifest_integrity_verified,
        runtime_lock_verified = report.runtime_lock_verified,
        playable_on_litd_runtime = report.playable_on_litd_runtime,
        "LitD package accepted by runtime"
    );
    println!(
        "litd-game accepted package={} sha={} playable={}",
        report.package_id, report.package_sha256, report.playable_on_litd_runtime
    );
}

fn print_runtime_report(report: &RuntimeHostFinalReport) {
    let state = &report.final_state;
    tracing::info!(
        package_id = %state.package_id,
        package_sha256 = %state.package_sha256,
        status = %state.status,
        frame = state.app_frame.as_ref().map(|frame| frame.frame_index).unwrap_or(0),
        fixed_tick_total = state.counters.fixed_tick_total,
        update_total = state.counters.update_total,
        "LitD package ran on runtime host"
    );
    let state_path = report
        .state_readback
        .as_ref()
        .map(|readback| readback.path.as_str())
        .unwrap_or("<not-requested>");
    println!(
        "litd-game ran package={} status={} frames={} fixed_ticks={} quality={} state={}",
        state.package_id,
        state.status,
        state
            .app_frame
            .as_ref()
            .map(|frame| frame.frame_index)
            .unwrap_or(0),
        state.counters.fixed_tick_total,
        state
            .quality
            .as_ref()
            .map(|quality| quality.tier.as_str())
            .unwrap_or("default"),
        state_path
    );
}

#[cfg(test)]
mod tests {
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
}
