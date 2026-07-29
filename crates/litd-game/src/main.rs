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
mod replay_viewer;
mod runtime_audio;
mod runtime_host;
mod runtime_host_module;
mod runtime_renderer;
mod runtime_state;
mod runtime_state_writer;

#[cfg(test)]
mod replay_viewer_tests;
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

use replay_viewer::{ReplaySpeed, ReplayViewer, ReplayViewerSnapshot};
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
        Ok(RunnerOutcome::Replayed(snapshot)) => print_replay_report(&snapshot),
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
    if let Some(replay_path) = cli.replay_viewer_path {
        let manifest = readback.runtime.as_ref().ok_or_else(|| {
            invalid_cli(
                "replay_viewer",
                "package has no single-map runtime datasets for replay playback",
            )
            .expect_err("invalid CLI always errors")
        })?;
        let mut viewer = ReplayViewer::load(manifest, &replay_path).map_err(|error| {
            invalid_cli("replay_viewer", error.to_string()).expect_err("invalid CLI always errors")
        })?;
        viewer.set_speed(cli.replay_speed);
        viewer
            .set_perspective(cli.replay_perspective)
            .map_err(|error| {
                invalid_cli("replay_perspective", error.to_string())
                    .expect_err("invalid CLI always errors")
            })?;
        viewer.set_paused(cli.replay_paused);
        let snapshot = if cli.replay_paused {
            viewer.snapshot()
        } else {
            viewer.run_to_completion()
        }
        .map_err(|error| {
            invalid_cli("replay_viewer", error.to_string()).expect_err("invalid CLI always errors")
        })?;
        return Ok(RunnerOutcome::Replayed(snapshot));
    }
    let runtime_report = run_runtime_host(
        readback,
        RuntimeHostConfig {
            runtime_state_path: cli.runtime_state_path,
            max_frames: cli.max_frames,
            quality: cli.quality,
            gpu_validation: cli.gpu_validation,
            window_visible: !cli.hidden_window,
            inject_ability_mask: cli.inject_ability_mask,
        },
    )?;
    Ok(RunnerOutcome::Ran(Box::new(runtime_report)))
}

#[derive(Debug)]
enum RunnerOutcome {
    Validated(Box<RuntimeGameRunReport>),
    Ran(Box<RuntimeHostFinalReport>),
    Replayed(ReplayViewerSnapshot),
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
    /// #1894 FSV: one-shot QWER ability-slot bitmask (0..=15).
    inject_ability_mask: Option<u8>,
    replay_viewer_path: Option<PathBuf>,
    replay_speed: ReplaySpeed,
    replay_perspective: u32,
    replay_paused: bool,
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
    let mut inject_ability_mask = None;
    let mut replay_viewer_path = None;
    let mut replay_speed = ReplaySpeed::Normal;
    let mut replay_perspective = 0;
    let mut replay_paused = false;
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
            "--inject-ability-mask" => {
                if inject_ability_mask.is_some() {
                    return invalid_cli(
                        "inject_ability_mask",
                        "--inject-ability-mask was provided more than once",
                    );
                }
                let value = args.next().ok_or_else(|| {
                    cli_error(
                        "inject_ability_mask",
                        "--inject-ability-mask requires an integer 1..=15",
                    )
                })?;
                let parsed = value.parse::<u8>().map_err(|error| {
                    cli_error(
                        "inject_ability_mask",
                        format!("--inject-ability-mask must be an integer: {error}"),
                    )
                })?;
                if parsed == 0 || parsed > 15 {
                    return invalid_cli(
                        "inject_ability_mask",
                        "--inject-ability-mask must be 1..=15 (QWER bits 0..=3)",
                    );
                }
                inject_ability_mask = Some(parsed);
            }
            "--replay-viewer" => {
                let value = args.next().ok_or_else(|| {
                    cli_error("replay_viewer", "--replay-viewer requires a replay path")
                })?;
                replay_viewer_path = Some(PathBuf::from(value));
            }
            "--replay-speed" => {
                let value = args
                    .next()
                    .ok_or_else(|| cli_error("replay_speed", "--replay-speed requires a value"))?;
                replay_speed = value
                    .parse()
                    .map_err(|error| cli_error("replay_speed", error))?;
            }
            "--replay-perspective" => {
                let value = args.next().ok_or_else(|| {
                    cli_error(
                        "replay_perspective",
                        "--replay-perspective requires a player id",
                    )
                })?;
                replay_perspective = value.parse::<u32>().map_err(|error| {
                    cli_error(
                        "replay_perspective",
                        format!("player id must be a u32: {error}"),
                    )
                })?;
            }
            "--replay-paused" => replay_paused = true,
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
        inject_ability_mask,
        replay_viewer_path,
        replay_speed,
        replay_perspective,
        replay_paused,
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
    "usage: litd-game --package <path.litdgame[.json]> [--replay-viewer <save.ron> \
     [--replay-speed <0.5|1|2|4|8>] [--replay-perspective <player>] [--replay-paused]] \
     [--readback <package-report.json>] [--runtime-state <state.json>] [--max-frames <n>] \
     [--quality <low|medium|high|ultra>] [--validate-only] [--gpu-validation] \
     [--hidden-window] [--inject-ability-mask <1..=15>]"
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

fn print_replay_report(snapshot: &ReplayViewerSnapshot) {
    println!(
        "litd-game replay status={} speed={} perspective={} tick={} orders={}/{} \
         state_hash={:016x} expected_hash={:016x} final_hash_matches={} \
         fog_masked={} fog_explored={} fog_visible={}",
        if snapshot.paused {
            "paused"
        } else if snapshot.complete {
            "complete"
        } else {
            "playing"
        },
        snapshot.speed.label(),
        snapshot.perspective,
        snapshot.applied_tick,
        snapshot.order_cursor,
        snapshot.order_count,
        snapshot.state_hash,
        snapshot.expected_final_hash,
        snapshot.final_hash_matches,
        snapshot.perspective_fog.0,
        snapshot.perspective_fog.1,
        snapshot.perspective_fog.2,
    );
}

#[cfg(test)]
#[path = "main_cli_tests.rs"]
mod tests;
