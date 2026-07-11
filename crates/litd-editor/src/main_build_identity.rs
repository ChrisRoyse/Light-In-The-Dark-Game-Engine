use std::{
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

use litd_engine::EngineError;
use sha2::{Digest, Sha256};
use tracing::{info, warn};

const PACKAGE_VERSION: &str = env!("CARGO_PKG_VERSION");
const BUILD_GIT_COMMIT: &str = env!("LITD_BUILD_GIT_COMMIT");
const BUILD_GIT_DIRTY: &str = env!("LITD_BUILD_GIT_DIRTY");
const BUILD_PROFILE: &str = env!("LITD_BUILD_PROFILE");
const BUILD_TARGET: &str = env!("LITD_BUILD_TARGET");
const BUILD_TIMESTAMP_UNIX_SECONDS: &str = env!("LITD_BUILD_TIMESTAMP_UNIX_SECONDS");

#[derive(Debug, Clone)]
pub struct BuildIdentity {
    pub package_version: &'static str,
    pub build_git_commit: &'static str,
    pub build_git_dirty: bool,
    pub build_profile: &'static str,
    pub build_target: &'static str,
    pub build_timestamp_unix_seconds: &'static str,
    pub executable_path: PathBuf,
    pub executable_sha256: String,
    pub repo_root: Option<PathBuf>,
    pub repo_head_commit: Option<String>,
    pub repo_head_matches_build: Option<bool>,
}

impl BuildIdentity {
    pub fn current() -> Result<Self, EngineError> {
        validate_embedded_identity()?;
        let executable_path = env::current_exe()
            .map_err(|error| identity_error("executable_path", error.to_string()))
            .and_then(|path| {
                fs::canonicalize(&path).map_err(|error| {
                    identity_error(
                        "executable_path",
                        format!("failed to canonicalize {}: {error}", path.display()),
                    )
                })
            })?;
        let executable_sha256 = sha256_file(&executable_path).map_err(|error| {
            identity_error(
                "executable_sha256",
                format!("failed to hash {}: {error}", executable_path.display()),
            )
        })?;
        let repo_root = find_repo_root(&executable_path);
        let repo_head_commit = repo_root
            .as_deref()
            .map(read_repo_head_commit)
            .transpose()?;
        let repo_head_matches_build = repo_head_commit
            .as_ref()
            .map(|commit| commit.eq_ignore_ascii_case(BUILD_GIT_COMMIT));

        Ok(Self {
            package_version: PACKAGE_VERSION,
            build_git_commit: BUILD_GIT_COMMIT,
            build_git_dirty: BUILD_GIT_DIRTY == "true",
            build_profile: BUILD_PROFILE,
            build_target: BUILD_TARGET,
            build_timestamp_unix_seconds: BUILD_TIMESTAMP_UNIX_SECONDS,
            executable_path,
            executable_sha256,
            repo_root,
            repo_head_commit,
            repo_head_matches_build,
        })
    }

    pub fn log_startup(&self, log_path: &Path) {
        info!(
            version = self.package_version,
            build_git_commit = self.build_git_commit,
            build_git_dirty = self.build_git_dirty,
            build_profile = self.build_profile,
            build_target = self.build_target,
            build_timestamp_unix_seconds = self.build_timestamp_unix_seconds,
            executable_path = %self.executable_path.display(),
            executable_sha256 = %self.executable_sha256,
            repo_root = self.repo_root.as_ref().map(|path| path.display().to_string()).unwrap_or_else(|| "not_found".to_string()),
            repo_head_commit = self.repo_head_commit.as_deref().unwrap_or("not_found"),
            repo_head_matches_build = self.repo_head_matches_build.map(|value| value.to_string()).unwrap_or_else(|| "unknown".to_string()),
            log_path = %log_path.display(),
            "Light in the Dark editor starting"
        );
        if self.repo_head_matches_build == Some(false) {
            warn!(
                build_git_commit = self.build_git_commit,
                repo_head_commit = self.repo_head_commit.as_deref().unwrap_or("not_found"),
                executable_path = %self.executable_path.display(),
                executable_sha256 = %self.executable_sha256,
                "editor executable build identity differs from checked-out HEAD; rebuild this binary before FSV"
            );
        }
    }
}

fn validate_embedded_identity() -> Result<(), EngineError> {
    if !is_full_git_commit(BUILD_GIT_COMMIT) {
        return Err(identity_error(
            "build_git_commit",
            format!("missing or invalid embedded git commit '{BUILD_GIT_COMMIT}'"),
        ));
    }
    if BUILD_PROFILE.trim().is_empty() {
        return Err(identity_error(
            "build_profile",
            "missing embedded Cargo profile".to_string(),
        ));
    }
    if BUILD_TARGET.trim().is_empty() {
        return Err(identity_error(
            "build_target",
            "missing embedded target triple".to_string(),
        ));
    }
    if BUILD_TIMESTAMP_UNIX_SECONDS.parse::<u64>().is_err() {
        return Err(identity_error(
            "build_timestamp_unix_seconds",
            format!("invalid embedded timestamp '{BUILD_TIMESTAMP_UNIX_SECONDS}'"),
        ));
    }
    Ok(())
}

fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    Ok(format!("{:x}", digest.finalize()))
}

fn find_repo_root(executable_path: &Path) -> Option<PathBuf> {
    executable_path
        .ancestors()
        .find(|ancestor| ancestor.join(".git").exists())
        .map(Path::to_path_buf)
}

fn read_repo_head_commit(repo_root: &Path) -> Result<String, EngineError> {
    let git_dir = resolve_git_dir(repo_root)?;
    let head_path = git_dir.join("HEAD");
    let head = fs::read_to_string(&head_path).map_err(|error| {
        identity_error(
            "repo_head",
            format!("failed to read {}: {error}", head_path.display()),
        )
    })?;
    let head = head.trim();
    let commit = if let Some(reference) = head.strip_prefix("ref: ") {
        read_ref_commit(&git_dir, reference.trim())?
    } else {
        head.to_string()
    };
    if !is_full_git_commit(&commit) {
        return Err(identity_error(
            "repo_head",
            format!("repo HEAD did not resolve to a full commit: '{commit}'"),
        ));
    }
    Ok(commit)
}

fn resolve_git_dir(repo_root: &Path) -> Result<PathBuf, EngineError> {
    let git_path = repo_root.join(".git");
    if git_path.is_dir() {
        return Ok(git_path);
    }
    let text = fs::read_to_string(&git_path).map_err(|error| {
        identity_error(
            "repo_git_dir",
            format!("failed to read {}: {error}", git_path.display()),
        )
    })?;
    let Some(raw_path) = text.trim().strip_prefix("gitdir:") else {
        return Err(identity_error(
            "repo_git_dir",
            format!("{} is not a gitdir pointer", git_path.display()),
        ));
    };
    let raw_path = raw_path.trim();
    let git_dir = PathBuf::from(raw_path);
    if git_dir.is_absolute() {
        Ok(git_dir)
    } else {
        Ok(repo_root.join(git_dir))
    }
}

fn read_ref_commit(git_dir: &Path, reference: &str) -> Result<String, EngineError> {
    let loose_ref_path = git_dir.join(reference);
    if loose_ref_path.exists() {
        return fs::read_to_string(&loose_ref_path)
            .map(|value| value.trim().to_string())
            .map_err(|error| {
                identity_error(
                    "repo_head_ref",
                    format!("failed to read {}: {error}", loose_ref_path.display()),
                )
            });
    }
    let packed_refs_path = git_dir.join("packed-refs");
    let packed_refs = fs::read_to_string(&packed_refs_path).map_err(|error| {
        identity_error(
            "repo_head_ref",
            format!(
                "failed to read loose ref {} and packed refs {}: {error}",
                loose_ref_path.display(),
                packed_refs_path.display()
            ),
        )
    })?;
    for line in packed_refs.lines() {
        if line.starts_with('#') || line.starts_with('^') {
            continue;
        }
        let mut fields = line.split_whitespace();
        let Some(commit) = fields.next() else {
            continue;
        };
        if fields.next() == Some(reference) {
            return Ok(commit.to_string());
        }
    }
    Err(identity_error(
        "repo_head_ref",
        format!("HEAD reference '{reference}' was not found"),
    ))
}

fn identity_error(field: &'static str, reason: String) -> EngineError {
    EngineError::UiRenderInvalidConfig {
        field: format!("editor.build_identity.{field}"),
        reason,
    }
}

fn is_full_git_commit(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn sha256_file_reads_physical_file_bytes() {
        // #1535: TestTempDir auto-cleans on Drop.
        let _temp_root = litd_engine::test_temp::TestTempDir::new("editor-build-identity");
        let dir = _temp_root.path().to_path_buf();
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("hash.txt");
        fs::write(&path, b"abc").unwrap();

        assert_eq!(
            sha256_file(&path).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn repo_head_reader_resolves_loose_ref() {
        // #1535: TestTempDir auto-cleans on Drop.
        let _temp_root = litd_engine::test_temp::TestTempDir::new("editor-build-identity-loose");
        let root = _temp_root.path().to_path_buf();
        let git = root.join(".git");
        fs::create_dir_all(git.join("refs/heads")).unwrap();
        fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(
            git.join("refs/heads/main"),
            "0123456789abcdef0123456789abcdef01234567\n",
        )
        .unwrap();

        assert_eq!(
            read_repo_head_commit(&root).unwrap(),
            "0123456789abcdef0123456789abcdef01234567"
        );
    }

    #[test]
    fn repo_head_reader_resolves_packed_ref() {
        // #1535: TestTempDir auto-cleans on Drop.
        let _temp_root = litd_engine::test_temp::TestTempDir::new("editor-build-identity-packed");
        let root = _temp_root.path().to_path_buf();
        let git = root.join(".git");
        fs::create_dir_all(&git).unwrap();
        fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        let mut packed = fs::File::create(git.join("packed-refs")).unwrap();
        writeln!(packed, "# pack-refs with: peeled fully-peeled sorted").unwrap();
        writeln!(
            packed,
            "abcdef0123456789abcdef0123456789abcdef01 refs/heads/main"
        )
        .unwrap();

        assert_eq!(
            read_repo_head_commit(&root).unwrap(),
            "abcdef0123456789abcdef0123456789abcdef01"
        );
    }
}
