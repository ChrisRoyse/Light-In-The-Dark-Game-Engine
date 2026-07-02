//! `litd-game` — the game runner. Runs packaged `.litdgame` artifacts only
//! through the LitD runtime.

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
};

fn main() {
    litd_engine::init_logging();
    match run_from_env() {
        Ok(report) => {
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

fn run_from_env() -> Result<RuntimeGameRunReport, EngineError> {
    run_from_args(env::args().skip(1))
}

fn run_from_args<I, S>(args: I) -> Result<RuntimeGameRunReport, EngineError>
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
    Ok(report)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CliArgs {
    package_path: PathBuf,
    readback_path: Option<PathBuf>,
}

fn parse_args<I, S>(args: I) -> Result<CliArgs, EngineError>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut args = args.into_iter().map(Into::into).peekable();
    let mut package_path = None;
    let mut readback_path = None;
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
    })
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
    "usage: litd-game --package <path.litdgame[.json]> [--readback <path.json>]"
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
}
