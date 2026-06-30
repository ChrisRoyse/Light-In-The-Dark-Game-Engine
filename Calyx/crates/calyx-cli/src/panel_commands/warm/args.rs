use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use super::{Flags, WarmReport};
use crate::error::{CliError, CliResult};

impl Flags {
    pub(super) fn parse(args: &[String]) -> CliResult<Self> {
        let mut flags = Self::default();
        let mut idx = 0;
        while idx < args.len() {
            match args[idx].as_str() {
                "--home" => {
                    idx += 1;
                    flags.home = Some(value(args, idx, "--home")?.into());
                }
                "--template" => {
                    idx += 1;
                    flags.template = Some(value(args, idx, "--template")?.to_string());
                }
                "--hold-secs" => {
                    idx += 1;
                    let raw = value(args, idx, "--hold-secs")?;
                    flags.hold_secs = raw.parse::<u64>().map_err(|err| {
                        CliError::usage(format!("parse --hold-secs {raw}: {err}"))
                    })?;
                }
                "--out" => {
                    idx += 1;
                    flags.out = Some(value(args, idx, "--out")?.into());
                }
                "--progress-out" => {
                    idx += 1;
                    flags.progress_out = Some(value(args, idx, "--progress-out")?.into());
                }
                "--max-resident-vram-mib" => {
                    idx += 1;
                    let raw = value(args, idx, "--max-resident-vram-mib")?;
                    flags.max_resident_vram_mib = Some(raw.parse::<u64>().map_err(|err| {
                        CliError::usage(format!("parse --max-resident-vram-mib {raw}: {err}"))
                    })?);
                }
                "--resident-overhead-multiplier" => {
                    idx += 1;
                    let raw = value(args, idx, "--resident-overhead-multiplier")?;
                    flags.resident_overhead_multiplier_milli = Some(parse_multiplier_milli(raw)?);
                }
                "--max-load-secs" => {
                    idx += 1;
                    let raw = value(args, idx, "--max-load-secs")?;
                    flags.max_load_secs = Some(raw.parse::<u64>().map_err(|err| {
                        CliError::usage(format!("parse --max-load-secs {raw}: {err}"))
                    })?);
                }
                "--load-parallelism" => {
                    idx += 1;
                    let raw = value(args, idx, "--load-parallelism")?;
                    let value = raw.parse::<usize>().map_err(|err| {
                        CliError::usage(format!("parse --load-parallelism {raw}: {err}"))
                    })?;
                    if value == 0 {
                        return Err(CliError::usage("--load-parallelism must be > 0"));
                    }
                    flags.load_parallelism = Some(value);
                }
                other => {
                    return Err(CliError::usage(format!(
                        "unexpected panel warm flag {other}"
                    )));
                }
            }
            idx += 1;
        }
        Ok(flags)
    }
}
pub(super) fn write_report(path: &Path, report: &WarmReport) -> CliResult {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, serde_json::to_vec_pretty(report)?)?;
    Ok(())
}

pub(super) fn derive_progress_path(out: &Path) -> PathBuf {
    let file_name = out
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("warm.json");
    out.with_file_name(format!("{file_name}.progress.jsonl"))
}

fn value<'a>(args: &'a [String], index: usize, flag: &str) -> CliResult<&'a str> {
    args.get(index)
        .map(String::as_str)
        .ok_or_else(|| CliError::usage(format!("{flag} requires a value")))
}

pub(super) fn parse_multiplier_milli(raw: &str) -> CliResult<u64> {
    let value = raw.parse::<f64>().map_err(|err| {
        CliError::usage(format!("parse --resident-overhead-multiplier {raw}: {err}"))
    })?;
    if !value.is_finite() || value <= 0.0 {
        return Err(CliError::usage(format!(
            "--resident-overhead-multiplier must be a positive finite number, got {raw}"
        )));
    }
    Ok((value * 1000.0).ceil() as u64)
}

pub(super) fn calyx_home() -> CliResult<PathBuf> {
    env::var_os("CALYX_HOME")
        .map(PathBuf::from)
        .ok_or_else(|| CliError::usage("CALYX_HOME is required or pass --home <dir>"))
}

pub(super) fn source_of_truth(home: &Path, template_id: &str) -> String {
    format!(
        "{} + {} + in-process Registry + emitted warm report",
        home.join("panels")
            .join("templates")
            .join("index.json")
            .display(),
        home.join("panels")
            .join("templates")
            .join("objects")
            .join(format!("{template_id}.json"))
            .display()
    )
}
