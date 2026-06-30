use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use super::template_model::{SavedPanelTemplate, TEMPLATE_INVALID, template_error};
use crate::error::CliResult;

pub(super) fn id_for_loaded(template: &SavedPanelTemplate) -> CliResult<String> {
    Ok(blake3::hash(&object_bytes(template)?).to_hex().to_string())
}

pub(super) fn object_bytes(template: &SavedPanelTemplate) -> CliResult<Vec<u8>> {
    Ok(serde_json::to_vec_pretty(template)?)
}

pub(super) fn object_rel_path(template_id: &str) -> String {
    format!("objects/{template_id}.json")
}

pub(super) fn write_immutable(path: &Path, bytes: &[u8]) -> CliResult {
    match fs::read(path) {
        Ok(existing) if existing == bytes => return Ok(()),
        Ok(_) => {
            return Err(template_error(
                TEMPLATE_INVALID,
                format!(
                    "immutable template object {} already exists with different bytes",
                    path.display()
                ),
                "do not edit immutable template objects; save a new template version",
            ));
        }
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
        Err(_) => {}
    }
    write_atomic(path, bytes)
}

pub(super) fn write_atomic(path: &Path, bytes: &[u8]) -> CliResult {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    {
        let mut file = File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}
