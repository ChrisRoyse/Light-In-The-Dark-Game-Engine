use std::{env, fs, io, path::PathBuf};

use litd_engine::fsv_artifacts::{FsvRun, begin_issue_run};

pub fn artifact_path_from_env(
    env_var: &str,
    issue_slug: &str,
    default_relative_path: &str,
) -> io::Result<(FsvRun, PathBuf)> {
    let run = begin_issue_run(issue_slug)?;
    let relative_path = env::var(env_var).unwrap_or_else(|_| default_relative_path.to_string());
    let path = run.artifact_path(&relative_path)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    Ok((run, path))
}

pub fn artifact_dir(issue_slug: &str, relative_path: &str) -> io::Result<(FsvRun, PathBuf)> {
    let run = begin_issue_run(issue_slug)?;
    let path = run.artifact_dir(relative_path)?;
    Ok((run, path))
}

pub fn artifact_dir_from_env(
    env_var: &str,
    issue_slug: &str,
    default_relative_path: &str,
) -> io::Result<(FsvRun, PathBuf)> {
    let run = begin_issue_run(issue_slug)?;
    let relative_path = env::var(env_var).unwrap_or_else(|_| default_relative_path.to_string());
    let path = run.artifact_dir(&relative_path)?;
    Ok((run, path))
}
