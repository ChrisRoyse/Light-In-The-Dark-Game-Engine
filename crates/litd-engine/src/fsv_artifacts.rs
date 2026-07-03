use std::{
    fs,
    fs::OpenOptions,
    io::{self, Write},
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use litd_hash::sha256_hex;
use serde_json::{Value, json};

static RUN_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
pub(crate) struct FsvRun {
    issue_slug: String,
    run_id: String,
    run_dir: PathBuf,
    report_path: PathBuf,
    latest_manifest_path: PathBuf,
}

#[derive(Debug)]
pub(crate) struct FsvReportReadback {
    pub(crate) path: PathBuf,
    pub(crate) bytes: Vec<u8>,
    pub(crate) sha256: String,
    pub(crate) json: Value,
    pub(crate) latest_manifest_path: PathBuf,
    pub(crate) manifest: Value,
}

pub(crate) fn begin_issue_run(issue_slug: &str) -> io::Result<FsvRun> {
    let run_id = format!(
        "run-{}-{}-{}",
        unix_nanos(),
        process::id(),
        RUN_COUNTER.fetch_add(1, Ordering::SeqCst)
    );
    begin_issue_run_with_id(issue_slug, &run_id)
}

pub(crate) fn begin_issue_run_with_id(issue_slug: &str, run_id: &str) -> io::Result<FsvRun> {
    validate_id("issue_slug", issue_slug)?;
    validate_id("run_id", run_id)?;
    let root = issue_root(issue_slug);
    fs::create_dir_all(&root)?;
    let root = fs::canonicalize(root)?;
    let runs_dir = root.join("runs");
    fs::create_dir_all(&runs_dir)?;
    let run_dir = runs_dir.join(run_id);
    fs::create_dir(&run_dir)?;
    let report_path = run_dir.join("manual-fsv-report.json");
    let latest_manifest_path = root.join("latest-manifest.json");
    Ok(FsvRun {
        issue_slug: issue_slug.to_string(),
        run_id: run_id.to_string(),
        run_dir,
        report_path,
        latest_manifest_path,
    })
}

pub(crate) fn issue_root(issue_slug: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target")
        .join("fsv")
        .join(issue_slug)
}

impl FsvRun {
    pub(crate) fn run_id(&self) -> &str {
        &self.run_id
    }

    pub(crate) fn run_dir(&self) -> &Path {
        &self.run_dir
    }

    pub(crate) fn report_path(&self) -> &Path {
        &self.report_path
    }

    pub(crate) fn write_report(&self, report: &Value) -> io::Result<FsvReportReadback> {
        let bytes = serde_json::to_vec_pretty(report).map_err(invalid_data)?;
        write_create_new(&self.report_path, &bytes)?;
        let report_bytes = fs::read(&self.report_path)?;
        let report_json: Value = serde_json::from_slice(&report_bytes).map_err(invalid_data)?;
        let report_sha256 = sha256_hex(&report_bytes);
        let manifest = json!({
            "schema_version": 1,
            "issue_slug": self.issue_slug,
            "run_id": self.run_id,
            "run_dir": self.run_dir.display().to_string(),
            "report_path": self.report_path.display().to_string(),
            "report_bytes": report_bytes.len(),
            "report_sha256": report_sha256,
            "written_at_unix_nanos": unix_nanos(),
            "source_of_truth": "immutable run report; this manifest is only the latest pointer",
        });
        let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(invalid_data)?;
        fs::write(&self.latest_manifest_path, manifest_bytes)?;
        let manifest_readback = fs::read(&self.latest_manifest_path)?;
        let manifest_json: Value =
            serde_json::from_slice(&manifest_readback).map_err(invalid_data)?;
        if manifest_json["run_id"] != self.run_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "latest FSV manifest readback points at the wrong run_id",
            ));
        }
        if manifest_json["report_sha256"] != report_sha256 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "latest FSV manifest readback hash does not match report bytes",
            ));
        }
        Ok(FsvReportReadback {
            path: self.report_path.clone(),
            bytes: report_bytes,
            sha256: report_sha256,
            json: report_json,
            latest_manifest_path: self.latest_manifest_path.clone(),
            manifest: manifest_json,
        })
    }
}

fn validate_id(field: &str, value: &str) -> io::Result<()> {
    if value.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{field} must be non-empty"),
        ));
    }
    if !value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{field} contains unsafe path characters"),
        ));
    }
    Ok(())
}

fn write_create_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

fn invalid_data(error: serde_json::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

fn unix_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
}

#[test]
fn issue1344_immutable_fsv_runs_preserve_historical_reports() {
    let slug = "issue1344_immutable_fsv_artifacts";
    let before = artifact_state(slug);
    let first = begin_issue_run(slug).unwrap();
    let first_report = json!({
        "schema_version": 1,
        "issue": 1344,
        "sequence": "first",
        "expected": "this report must remain byte-stable after the second run",
    });
    let first_readback = first.write_report(&first_report).unwrap();
    let first_bytes_after_first = fs::read(&first_readback.path).unwrap();
    assert_eq!(sha256_hex(&first_bytes_after_first), first_readback.sha256);

    let second = begin_issue_run(slug).unwrap();
    let second_report = json!({
        "schema_version": 1,
        "issue": 1344,
        "sequence": "second",
        "expected": "latest manifest must point here without touching the first report",
    });
    let second_readback = second.write_report(&second_report).unwrap();
    let first_bytes_after_second = fs::read(&first_readback.path).unwrap();
    assert_eq!(first_bytes_after_second, first_bytes_after_first);
    assert_ne!(first_readback.path, second_readback.path);
    assert_eq!(first_readback.json["sequence"], "first");
    assert_eq!(second_readback.json["sequence"], "second");

    let latest_manifest_bytes = fs::read(&second_readback.latest_manifest_path).unwrap();
    let latest_manifest: Value = serde_json::from_slice(&latest_manifest_bytes).unwrap();
    assert_eq!(latest_manifest["run_id"], second.run_id());
    assert_eq!(latest_manifest["report_sha256"], second_readback.sha256);
    assert_eq!(
        latest_manifest["report_path"],
        second_readback.path.display().to_string()
    );

    let unsafe_slug = begin_issue_run_with_id("../bad", "run-edge").unwrap_err();
    let empty_run = begin_issue_run_with_id(slug, "").unwrap_err();
    let duplicate_run = begin_issue_run_with_id(slug, first.run_id()).unwrap_err();
    assert_eq!(unsafe_slug.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(empty_run.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(duplicate_run.kind(), io::ErrorKind::AlreadyExists);

    let after = artifact_state(slug);
    println!(
        "ISSUE1344_IMMUTABLE_FSV_READBACK before={} after={} first_path={} first_sha256={} second_path={} second_sha256={} latest_manifest={} latest_run_id={} unsafe_slug_error={} empty_run_error={} duplicate_run_error={}",
        before,
        after,
        first_readback.path.display(),
        first_readback.sha256,
        second_readback.path.display(),
        second_readback.sha256,
        second_readback.latest_manifest_path.display(),
        second_readback.manifest["run_id"],
        unsafe_slug.kind(),
        empty_run.kind(),
        duplicate_run.kind(),
    );
}

fn artifact_state(slug: &str) -> Value {
    let root = issue_root(slug);
    let runs_dir = root.join("runs");
    let run_count = fs::read_dir(&runs_dir)
        .map(|entries| entries.filter_map(Result::ok).count())
        .unwrap_or(0);
    json!({
        "root": root.display().to_string(),
        "root_exists": root.exists(),
        "runs_dir_exists": runs_dir.exists(),
        "run_count": run_count,
        "latest_manifest_exists": root.join("latest-manifest.json").exists(),
    })
}
