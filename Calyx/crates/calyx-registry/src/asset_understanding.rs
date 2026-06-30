use std::collections::{BTreeMap, BTreeSet};

use calyx_aster::vault::AsterVault;
use calyx_core::{
    CalyxError, Clock, Constellation, CxId, Input, Modality, Result, Seq, SlotId, SlotState,
    SlotVector, VaultStore,
};
use serde::{Deserialize, Serialize};

use crate::measure::{input_hash, measure_constellation};
use crate::runtime::adapters::{MultimodalAxis, validate_adapter_input};
use crate::{CALYX_PANEL_LENS_MISSING, VaultPanelState};

pub const ASSET_UNDERSTANDING_SCHEMA: &str = "calyx.asset_understanding.v1";
pub const DEFAULT_MIN_ASSET_UNDERSTANDING_LENSES: usize = 10;
pub const CALYX_ASSET_BYTES_INVALID: &str = "CALYX_ASSET_BYTES_INVALID";
pub const CALYX_ASSET_MODALITY_UNSUPPORTED: &str = "CALYX_ASSET_MODALITY_UNSUPPORTED";
pub const CALYX_ASSET_UNDERSTANDING_READBACK_MISMATCH: &str =
    "CALYX_ASSET_UNDERSTANDING_READBACK_MISMATCH";

const TAG_SEPARATOR: &str = ",";
const MAX_AUTO_TAGS: usize = 64;
const MAX_TEXT_TAG_CANDIDATES: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedAsset {
    pub asset_id: String,
    pub title: String,
    pub source_uri: String,
    pub modality: Modality,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetUnderstandingOptions {
    pub min_content_lenses: usize,
}

impl Default for AssetUnderstandingOptions {
    fn default() -> Self {
        Self {
            min_content_lenses: DEFAULT_MIN_ASSET_UNDERSTANDING_LENSES,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AssetUnderstandingReport {
    pub source_of_truth: String,
    pub cx_id: CxId,
    pub snapshot: Seq,
    pub panel_version: u32,
    pub modality: Modality,
    pub input_hash: String,
    pub sha256: String,
    pub auto_tags: Vec<String>,
    pub measured_content_slots: usize,
    pub measured_slots: Vec<MeasuredAssetSlot>,
    pub readback_metadata: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeasuredAssetSlot {
    pub slot_id: SlotId,
    pub slot_key: String,
    pub lens_id: String,
    pub vector_kind: String,
}

pub fn understand_imported_asset<C>(
    vault: &AsterVault<C>,
    state: &VaultPanelState,
    asset: ImportedAsset,
    now: u64,
) -> Result<AssetUnderstandingReport>
where
    C: Clock,
{
    understand_imported_asset_with_options(
        vault,
        state,
        asset,
        now,
        &AssetUnderstandingOptions::default(),
    )
}

pub fn understand_imported_asset_with_options<C>(
    vault: &AsterVault<C>,
    state: &VaultPanelState,
    asset: ImportedAsset,
    now: u64,
    options: &AssetUnderstandingOptions,
) -> Result<AssetUnderstandingReport>
where
    C: Clock,
{
    validate_asset(&asset)?;
    ensure_panel_ready(state, asset.modality, options.min_content_lenses)?;
    let input = Input::new(asset.modality, asset.bytes.clone()).with_pointer(&asset.source_uri);
    let mut constellation = measure_constellation(vault, state, input.clone(), now)?;
    let measured_slots = measured_slots(state, &constellation);
    if measured_slots.len() < options.min_content_lenses {
        return Err(panel_lens_missing(format!(
            "asset {} modality {:?} measured {} content slots; minimum {}",
            asset.asset_id,
            asset.modality,
            measured_slots.len(),
            options.min_content_lenses
        )));
    }
    let sha256 = sha256_hex(&asset.bytes);
    let auto_tags = auto_tags(&asset, &sha256)?;
    attach_metadata(
        &mut constellation,
        &asset,
        &sha256,
        &auto_tags,
        measured_slots.len(),
    );
    let cx_id = vault.put(constellation)?;
    vault.flush()?;
    let snapshot = vault.snapshot();
    let stored = vault.get(cx_id, snapshot)?;
    verify_readback(&asset, &stored, &auto_tags, &sha256, measured_slots.len())?;
    Ok(AssetUnderstandingReport {
        source_of_truth:
            "AsterVault Base CF plus per-slot CF rows read back through VaultStore::get".to_string(),
        cx_id,
        snapshot,
        panel_version: stored.panel_version,
        modality: stored.modality,
        input_hash: hex32(&input_hash(&input.bytes)),
        sha256,
        auto_tags,
        measured_content_slots: measured_slots.len(),
        measured_slots,
        readback_metadata: stored.metadata,
    })
}

fn validate_asset(asset: &ImportedAsset) -> Result<()> {
    if asset.asset_id.trim().is_empty() {
        return Err(asset_invalid("asset_id must be non-empty"));
    }
    if asset.title.trim().is_empty() {
        return Err(asset_invalid("title must be non-empty"));
    }
    if asset.source_uri.trim().is_empty() {
        return Err(asset_invalid("source_uri must be non-empty"));
    }
    if asset.bytes.is_empty() {
        return Err(asset_invalid("asset bytes must be non-empty"));
    }
    match asset.modality {
        Modality::Text => validate_text(&asset.bytes),
        Modality::Image => validate_adapter_input(
            MultimodalAxis::Image,
            &Input::new(Modality::Image, asset.bytes.clone()),
        )
        .map_err(|error| asset_invalid(error.message)),
        Modality::Audio => validate_adapter_input(
            MultimodalAxis::Audio,
            &Input::new(Modality::Audio, asset.bytes.clone()),
        )
        .map_err(|error| asset_invalid(error.message)),
        Modality::Structured => validate_mesh(&asset.bytes),
        unsupported => Err(CalyxError {
            code: CALYX_ASSET_MODALITY_UNSUPPORTED,
            message: format!(
                "asset {} modality {unsupported:?} is not supported for asset understanding",
                asset.asset_id
            ),
            remediation: "add a supported asset modality adapter before import",
        }),
    }
}

fn ensure_panel_ready(
    state: &VaultPanelState,
    modality: Modality,
    min_content_lenses: usize,
) -> Result<()> {
    let applicable = state
        .panel
        .slots
        .iter()
        .filter(|slot| {
            slot.state == SlotState::Active
                && !slot.retrieval_only
                && !slot.excluded_from_dedup
                && slot.modality == modality
        })
        .collect::<Vec<_>>();
    if applicable.len() < min_content_lenses {
        return Err(panel_lens_missing(format!(
            "panel v{} has {} active content slots for {:?}; minimum {}",
            state.panel.version,
            applicable.len(),
            modality,
            min_content_lenses
        )));
    }
    let missing = applicable
        .iter()
        .filter(|slot| !state.registry.contains(slot.lens_id))
        .map(|slot| slot.slot_key.key().to_string())
        .collect::<Vec<_>>();
    if !missing.is_empty() {
        return Err(panel_lens_missing(format!(
            "panel v{} has unregistered {:?} content slots: {}",
            state.panel.version,
            modality,
            missing.join(",")
        )));
    }
    Ok(())
}

fn attach_metadata(
    constellation: &mut Constellation,
    asset: &ImportedAsset,
    sha256: &str,
    auto_tags: &[String],
    measured_content_slots: usize,
) {
    constellation.metadata.insert(
        "asset.schema".to_string(),
        ASSET_UNDERSTANDING_SCHEMA.to_string(),
    );
    constellation
        .metadata
        .insert("asset.id".to_string(), asset.asset_id.clone());
    constellation
        .metadata
        .insert("asset.title".to_string(), asset.title.clone());
    constellation
        .metadata
        .insert("asset.source_uri".to_string(), asset.source_uri.clone());
    constellation
        .metadata
        .insert("asset.sha256".to_string(), sha256.to_string());
    constellation
        .metadata
        .insert("asset.auto_tags".to_string(), auto_tags.join(TAG_SEPARATOR));
    constellation.metadata.insert(
        "asset.measured_content_slots".to_string(),
        measured_content_slots.to_string(),
    );
}

fn verify_readback(
    asset: &ImportedAsset,
    stored: &Constellation,
    auto_tags: &[String],
    sha256: &str,
    measured: usize,
) -> Result<()> {
    let tags = stored.metadata_value("asset.auto_tags").unwrap_or_default();
    let expected_tags = auto_tags.join(TAG_SEPARATOR);
    let checks = [
        (
            stored.metadata_value("asset.schema") == Some(ASSET_UNDERSTANDING_SCHEMA),
            "schema",
        ),
        (
            stored.metadata_value("asset.id") == Some(asset.asset_id.as_str()),
            "asset.id",
        ),
        (
            stored.metadata_value("asset.sha256") == Some(sha256),
            "asset.sha256",
        ),
        (stored.modality == asset.modality, "modality"),
        (tags == expected_tags, "asset.auto_tags"),
        (
            stored.metadata_value("asset.measured_content_slots")
                == Some(measured.to_string().as_str()),
            "measured content slot count",
        ),
    ];
    if let Some((_, field)) = checks.iter().find(|(ok, _)| !ok) {
        return Err(CalyxError {
            code: CALYX_ASSET_UNDERSTANDING_READBACK_MISMATCH,
            message: format!(
                "Aster readback mismatch for {} field {field}",
                asset.asset_id
            ),
            remediation: "inspect Aster Base and Slot CF rows for the imported asset",
        });
    }
    Ok(())
}

fn measured_slots(
    state: &VaultPanelState,
    constellation: &Constellation,
) -> Vec<MeasuredAssetSlot> {
    state
        .panel
        .slots
        .iter()
        .filter(|slot| slot.counts_toward_degraded(constellation.modality))
        .filter_map(|slot| {
            let vector = constellation.slots.get(&slot.slot_id)?;
            (!vector.is_absent()).then(|| MeasuredAssetSlot {
                slot_id: slot.slot_id,
                slot_key: slot.slot_key.key().to_string(),
                lens_id: slot.lens_id.to_string(),
                vector_kind: vector_kind(vector).to_string(),
            })
        })
        .collect()
}

fn auto_tags(asset: &ImportedAsset, sha256: &str) -> Result<Vec<String>> {
    let mut tags = BTreeSet::new();
    tags.insert(format!("asset:{}", modality_tag(asset.modality)));
    tags.insert(format!("sha256:{}", &sha256[..12]));
    for token in title_tokens(&asset.title) {
        tags.insert(format!("title:{token}"));
    }
    match asset.modality {
        Modality::Text => {
            let text =
                std::str::from_utf8(&asset.bytes).map_err(|_| asset_invalid("text UTF-8"))?;
            for token in text
                .split(|ch: char| !ch.is_ascii_alphanumeric())
                .take(MAX_TEXT_TAG_CANDIDATES)
            {
                let token = token.to_ascii_lowercase();
                if token.len() >= 4 {
                    tags.insert(format!("text:{token}"));
                }
            }
        }
        Modality::Image if asset.bytes.starts_with(b"\x89PNG\r\n\x1a\n") => {
            tags.insert("image:png".to_string());
        }
        Modality::Image => {
            tags.insert("image:jpeg".to_string());
        }
        Modality::Audio => {
            tags.insert("audio:wav".to_string());
        }
        Modality::Structured if asset.bytes.starts_with(b"glTF") => {
            tags.insert("mesh:glb".to_string());
        }
        Modality::Structured => {
            tags.insert("mesh:gltf".to_string());
        }
        _ => {}
    }
    let mut tags = tags.into_iter().collect::<Vec<_>>();
    tags.truncate(MAX_AUTO_TAGS);
    Ok(tags)
}

fn validate_text(bytes: &[u8]) -> Result<()> {
    let text = std::str::from_utf8(bytes).map_err(|_| asset_invalid("text asset is not UTF-8"))?;
    if text.trim().is_empty() {
        return Err(asset_invalid("text asset must contain non-whitespace text"));
    }
    Ok(())
}

fn validate_mesh(bytes: &[u8]) -> Result<()> {
    if is_valid_glb(bytes) {
        return Ok(());
    }
    let value: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|error| asset_invalid(format!("mesh asset is not valid glTF JSON: {error}")))?;
    let version = value
        .get("asset")
        .and_then(|asset| asset.get("version"))
        .and_then(serde_json::Value::as_str);
    let meshes = value
        .get("meshes")
        .and_then(serde_json::Value::as_array)
        .map_or(0, Vec::len);
    if version == Some("2.0") && meshes > 0 {
        Ok(())
    } else {
        Err(asset_invalid(
            "mesh asset must be glTF 2.0 JSON with at least one mesh",
        ))
    }
}

fn is_valid_glb(bytes: &[u8]) -> bool {
    if bytes.len() < 12 || !bytes.starts_with(b"glTF") {
        return false;
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().expect("slice length checked"));
    let declared = u32::from_le_bytes(bytes[8..12].try_into().expect("slice length checked"));
    version == 2 && declared as usize == bytes.len()
}

fn title_tokens(title: &str) -> impl Iterator<Item = String> + '_ {
    title
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .map(str::to_ascii_lowercase)
        .filter(|token| token.len() >= 3)
}

fn modality_tag(modality: Modality) -> &'static str {
    match modality {
        Modality::Text => "text",
        Modality::Image => "image",
        Modality::Audio => "audio",
        Modality::Structured => "mesh",
        _ => "unsupported",
    }
}

fn vector_kind(vector: &SlotVector) -> &'static str {
    match vector {
        SlotVector::Dense { .. } => "dense",
        SlotVector::Sparse { .. } => "sparse",
        SlotVector::Multi { .. } => "multi",
        SlotVector::Absent { .. } => "absent",
    }
}

fn asset_invalid(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_ASSET_BYTES_INVALID,
        message: message.into(),
        remediation: "provide real asset bytes that match the declared modality",
    }
}

fn panel_lens_missing(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_PANEL_LENS_MISSING,
        message: message.into(),
        remediation: "configure at least 10 active registered content lenses for this modality",
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex32(&hasher.finalize().into())
}

fn hex32(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
