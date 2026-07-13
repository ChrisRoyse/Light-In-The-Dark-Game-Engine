use std::{
    fs,
    path::{Path, PathBuf},
};

use litd_engine::calyx_content::canonical_gameeditor_calyx_root;

type FsvResult<T> = Result<T, Box<dyn std::error::Error>>;

pub(super) fn prepare_real_vault() -> FsvResult<PathBuf> {
    let canonical_root = canonical_gameeditor_calyx_root()?;
    reject_reparse_point(&canonical_root)?;
    let tmp = canonical_root.join("tmp");
    ensure_real_directory(&tmp)?;
    let scratch = tmp.join("issue1670-fsv");
    ensure_real_directory(&scratch)?;
    let vault = scratch.join("aster-vault");
    if fs::symlink_metadata(&vault).is_ok() {
        reject_reparse_point(&vault)?;
        return Err(format!(
            "issue1670 FSV vault {} already exists; inspect and safely remove the owned non-junction scratch before rerunning",
            vault.display()
        )
        .into());
    }
    fs::create_dir(&vault)
        .map_err(|error| format!("create issue1670 vault {}: {error}", vault.display()))?;
    reject_reparse_point(&vault)?;
    let canonical_vault = fs::canonicalize(&vault)
        .map_err(|error| format!("canonicalize issue1670 vault {}: {error}", vault.display()))?;
    if canonical_vault == canonical_root || !canonical_vault.starts_with(&canonical_root) {
        return Err(format!(
            "issue1670 vault escaped canonical Calyx root: root={}, vault={}",
            canonical_root.display(),
            canonical_vault.display()
        )
        .into());
    }
    Ok(canonical_vault)
}

fn ensure_real_directory(path: &Path) -> FsvResult<()> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir(path).map_err(|error| format!("create {}: {error}", path.display()))?;
            fs::symlink_metadata(path)?
        }
        Err(error) => return Err(format!("inspect {}: {error}", path.display()).into()),
    };
    if !metadata.is_dir() {
        return Err(format!("scratch ancestor is not a directory: {}", path.display()).into());
    }
    reject_reparse_point(path)
}

fn reject_reparse_point(path: &Path) -> FsvResult<()> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| format!("inspect issue1670 path {}: {error}", path.display()))?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(format!("forbidden reparse point: {}", path.display()).into());
        }
    }
    #[cfg(not(windows))]
    if metadata.file_type().is_symlink() {
        return Err(format!("forbidden symlink: {}", path.display()).into());
    }
    Ok(())
}
