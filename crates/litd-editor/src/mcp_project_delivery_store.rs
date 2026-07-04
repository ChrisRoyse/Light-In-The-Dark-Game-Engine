use std::{fs, io::Write, path::Path, process};

use litd_engine::EngineError;
use litd_hash::sha256_hex;

use crate::quick_share::{LITD_LOCK_IN_POLICY, LITD_RUNTIME_ID, load_quick_share_package};

use super::super::mcp_project_aster_store::{
    AsterJsonSpec, read_json_record, read_json_record_optional, write_json_record,
};
use super::super::mcp_project_tools_validation::validate_path;
use super::mcp_project_delivery_types::{
    BlobWriteback, DeliverLitdGameArgs, DeliveredGameRecord, DeliveryStoreManifest,
    DeliveryStoreManifestReadback, InstalledGameRecord, LITDGAME_INSTALL_MANIFEST_SCHEMA,
    LitdGameInstallManifest, LitdGameInstallManifestReadback,
};
use super::mcp_project_delivery_validation::{
    blob_relative_path, delivery_error, validate_delivery_store_manifest,
    validate_install_manifest, validate_installed_record, verify_package_bytes,
};

const DELIVERY_STORE_SOURCE_OF_TRUTH: &str =
    "Calyx Aster delivery manifest + content-addressed .litdgame blob store";
const INSTALL_MANIFEST_SOURCE_OF_TRUTH: &str = "Calyx Aster installed .litdgame package manifest";
const DELIVERY_STORE_SPEC: AsterJsonSpec = AsterJsonSpec {
    label: "delivery_store_manifest",
    collection: "litd_project_delivery_store",
    row: b"mcp_project/delivery_store/current",
    column: b"delivery_store_manifest_json",
    format: "litd-delivery-store-manifest-json",
};
const INSTALL_MANIFEST_SPEC: AsterJsonSpec = AsterJsonSpec {
    label: "install_manifest",
    collection: "litd_project_install_manifest",
    row: b"mcp_project/install_manifest/current",
    column: b"litdgame_install_manifest_json",
    format: "litd-install-manifest-json",
};

pub fn read_delivery_store_manifest(
    path: impl AsRef<Path>,
) -> Result<DeliveryStoreManifestReadback, EngineError> {
    let path = path.as_ref();
    validate_path("delivery_manifest_path", path)?;
    let readback = read_json_record(path, &DELIVERY_STORE_SPEC, validate_delivery_store_manifest)?;
    Ok(DeliveryStoreManifestReadback {
        path: readback.path,
        bytes: readback.bytes,
        sha256: readback.sha256,
        manifest: readback.value,
    })
}

pub fn read_litdgame_install_manifest(
    path: impl AsRef<Path>,
) -> Result<LitdGameInstallManifestReadback, EngineError> {
    let path = path.as_ref();
    validate_path("install_manifest_path", path)?;
    let readback = read_json_record(path, &INSTALL_MANIFEST_SPEC, validate_install_manifest)?;
    Ok(LitdGameInstallManifestReadback {
        path: readback.path,
        bytes: readback.bytes,
        sha256: readback.sha256,
        manifest: readback.value,
    })
}

pub fn load_or_create_delivery_store_manifest(
    path: impl AsRef<Path>,
    store_id: &str,
    blob_root_path: &str,
) -> Result<DeliveryStoreManifest, EngineError> {
    let path = path.as_ref();
    validate_path("delivery_manifest_path", path)?;
    if let Some(readback) =
        read_json_record_optional(path, &DELIVERY_STORE_SPEC, validate_delivery_store_manifest)?
    {
        let manifest = readback.value;
        if manifest.store_id != store_id || manifest.blob_root_path != blob_root_path {
            return Err(delivery_error(
                "delivery_manifest.identity",
                "delivery store id or blob root mismatch",
            ));
        }
        Ok(manifest)
    } else {
        let manifest = DeliveryStoreManifest {
            schema: super::mcp_project_delivery_types::DELIVERY_STORE_SCHEMA.to_string(),
            issue: 1158,
            store_id: store_id.to_string(),
            source_of_truth: DELIVERY_STORE_SOURCE_OF_TRUTH.to_string(),
            blob_root_path: blob_root_path.to_string(),
            entry_count: 0,
            entries: Vec::new(),
        };
        validate_delivery_store_manifest(&manifest)?;
        Ok(manifest)
    }
}

pub fn load_or_create_install_manifest(
    path: impl AsRef<Path>,
    install_id: &str,
    install_root_path: &str,
) -> Result<LitdGameInstallManifest, EngineError> {
    let path = path.as_ref();
    validate_path("install_manifest_path", path)?;
    if let Some(readback) =
        read_json_record_optional(path, &INSTALL_MANIFEST_SPEC, validate_install_manifest)?
    {
        let manifest = readback.value;
        if manifest.install_id != install_id || manifest.install_root_path != install_root_path {
            return Err(delivery_error(
                "install_manifest.identity",
                "install id or root mismatch",
            ));
        }
        Ok(manifest)
    } else {
        let manifest = LitdGameInstallManifest {
            schema: LITDGAME_INSTALL_MANIFEST_SCHEMA.to_string(),
            issue: 1158,
            install_id: install_id.to_string(),
            source_of_truth: INSTALL_MANIFEST_SOURCE_OF_TRUTH.to_string(),
            install_root_path: install_root_path.to_string(),
            record_count: 0,
            records: Vec::new(),
        };
        validate_install_manifest(&manifest)?;
        Ok(manifest)
    }
}

pub fn write_delivery_store_manifest(
    path: impl AsRef<Path>,
    manifest: &DeliveryStoreManifest,
) -> Result<DeliveryStoreManifestReadback, EngineError> {
    validate_delivery_store_manifest(manifest)?;
    let readback = write_json_record(
        path.as_ref(),
        &DELIVERY_STORE_SPEC,
        manifest,
        validate_delivery_store_manifest,
    )?;
    Ok(DeliveryStoreManifestReadback {
        path: readback.path,
        bytes: readback.bytes,
        sha256: readback.sha256,
        manifest: readback.value,
    })
}

pub fn write_litdgame_install_manifest(
    path: impl AsRef<Path>,
    manifest: &LitdGameInstallManifest,
) -> Result<LitdGameInstallManifestReadback, EngineError> {
    validate_install_manifest(manifest)?;
    let readback = write_json_record(
        path.as_ref(),
        &INSTALL_MANIFEST_SPEC,
        manifest,
        validate_install_manifest,
    )?;
    Ok(LitdGameInstallManifestReadback {
        path: readback.path,
        bytes: readback.bytes,
        sha256: readback.sha256,
        manifest: readback.value,
    })
}

pub fn write_or_verify_blob(
    root: &Path,
    sha256: &str,
    bytes: &[u8],
) -> Result<BlobWriteback, EngineError> {
    validate_path("blob_root_path", root)?;
    let relative_path = blob_relative_path(sha256)?;
    let path = root.join(&relative_path);
    let deduplicated = if path.exists() {
        let existing = fs::read(&path).map_err(|error| {
            delivery_error(
                "blob.existing.read",
                format!("read {}: {error}", path.display()),
            )
        })?;
        if existing != bytes {
            return Err(delivery_error(
                "blob.existing.bytes",
                format!(
                    "{} exists for sha256={sha256} but bytes differ",
                    path.display()
                ),
            ));
        }
        true
    } else {
        write_bytes_create_new(&path, bytes, "blob")?;
        false
    };
    let readback = fs::read(&path).map_err(|error| {
        delivery_error("blob.readback", format!("read {}: {error}", path.display()))
    })?;
    verify_package_bytes(&readback, bytes.len(), sha256)?;
    Ok(BlobWriteback {
        path: path.display().to_string(),
        relative_path: relative_path.display().to_string(),
        bytes: readback.len(),
        sha256: sha256_hex(&readback),
        deduplicated,
    })
}

pub fn install_litdgame_from_blob(
    args: &DeliverLitdGameArgs,
    delivered: &DeliveredGameRecord,
) -> Result<InstalledGameRecord, EngineError> {
    let install_path = Path::new(&args.install_root_path)
        .join(&delivered.publish_id)
        .join(format!("{}.litdgame.json", delivered.package_id));
    let blob_bytes = fs::read(&delivered.stored_blob_path).map_err(|error| {
        delivery_error(
            "install.source_blob.read",
            format!("read {}: {error}", delivered.stored_blob_path),
        )
    })?;
    verify_package_bytes(
        &blob_bytes,
        delivered.package_bytes,
        &delivered.package_sha256,
    )?;
    write_bytes_replace(&install_path, &blob_bytes, "install_package")?;
    let installed_bytes = fs::read(&install_path).map_err(|error| {
        delivery_error(
            "install.readback",
            format!("read {}: {error}", install_path.display()),
        )
    })?;
    verify_package_bytes(
        &installed_bytes,
        delivered.package_bytes,
        &delivered.package_sha256,
    )?;
    let client = load_quick_share_package(
        &install_path,
        LITD_RUNTIME_ID,
        "mcp.project.delivery.install_readback",
    )?;
    let record = InstalledGameRecord {
        project_id: delivered.project_id.clone(),
        package_id: delivered.package_id.clone(),
        publish_id: delivered.publish_id.clone(),
        content_address: delivered.content_address.clone(),
        source_blob_path: delivered.stored_blob_path.clone(),
        installed_package_path: install_path.display().to_string(),
        installed_package_sha256: sha256_hex(&installed_bytes),
        installed_package_bytes: installed_bytes.len(),
        runtime_id: LITD_RUNTIME_ID.to_string(),
        lock_in_policy: LITD_LOCK_IN_POLICY.to_string(),
        world_hash_matches: client.world_hash_matches,
        runtime_lock_verified: client.runtime_lock_verified,
        installed_by: args.installed_by.clone(),
    };
    validate_installed_record(&record)?;
    Ok(record)
}

fn write_bytes_create_new(path: &Path, bytes: &[u8], label: &str) -> Result<(), EngineError> {
    let parent = parent_dir(path, label)?;
    fs::create_dir_all(parent).map_err(|error| {
        delivery_error(
            format!("{label}.parent"),
            format!("create {}: {error}", parent.display()),
        )
    })?;
    let temp_path = temp_path_for(parent, path, label);
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp_path)
        .map_err(|error| {
            delivery_error(
                format!("{label}.temp.create"),
                format!("create {}: {error}", temp_path.display()),
            )
        })?;
    file.write_all(bytes).map_err(|error| {
        delivery_error(
            format!("{label}.temp.write"),
            format!("write {}: {error}", temp_path.display()),
        )
    })?;
    file.sync_all().map_err(|error| {
        delivery_error(
            format!("{label}.temp.sync"),
            format!("sync {}: {error}", temp_path.display()),
        )
    })?;
    drop(file);
    verify_temp_bytes(&temp_path, bytes, label)?;
    fs::rename(&temp_path, path).map_err(|error| {
        delivery_error(
            format!("{label}.rename"),
            format!(
                "rename {} -> {}: {error}",
                temp_path.display(),
                path.display()
            ),
        )
    })
}

fn write_bytes_replace(path: &Path, bytes: &[u8], label: &str) -> Result<(), EngineError> {
    let parent = parent_dir(path, label)?;
    fs::create_dir_all(parent).map_err(|error| {
        delivery_error(
            format!("{label}.parent"),
            format!("create {}: {error}", parent.display()),
        )
    })?;
    let temp_path = temp_path_for(parent, path, label);
    fs::write(&temp_path, bytes).map_err(|error| {
        delivery_error(
            format!("{label}.temp.write"),
            format!("write {}: {error}", temp_path.display()),
        )
    })?;
    verify_temp_bytes(&temp_path, bytes, label)?;
    if path.exists() {
        fs::remove_file(path).map_err(|error| {
            delivery_error(
                format!("{label}.replace"),
                format!("remove {}: {error}", path.display()),
            )
        })?;
    }
    fs::rename(&temp_path, path).map_err(|error| {
        delivery_error(
            format!("{label}.rename"),
            format!(
                "rename {} -> {}: {error}",
                temp_path.display(),
                path.display()
            ),
        )
    })
}

fn verify_temp_bytes(path: &Path, expected: &[u8], label: &str) -> Result<(), EngineError> {
    let persisted = fs::read(path).map_err(|error| {
        delivery_error(
            format!("{label}.temp.readback"),
            format!("read {}: {error}", path.display()),
        )
    })?;
    if persisted != expected {
        return Err(delivery_error(
            format!("{label}.temp.readback"),
            "temp readback bytes changed",
        ));
    }
    Ok(())
}

fn temp_path_for(parent: &Path, path: &Path, label: &str) -> std::path::PathBuf {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(label);
    parent.join(format!("{name}.{}.tmp", process::id()))
}

fn parent_dir<'a>(path: &'a Path, label: &str) -> Result<&'a Path, EngineError> {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| delivery_error(format!("{label}.path"), "path has no parent"))
}
