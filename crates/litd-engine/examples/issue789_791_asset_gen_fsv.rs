//! FSV harness for the AI asset-generation pipeline front half (epic #782): #789 concept-art
//! intake + provenance, #790 image->mesh + QA/retry, #791 auto-texture / PBR material.
//!
//! Every stage is driven for real and its physical source of truth is read back independently:
//! the concept-art provenance is read out of the Calyx Aster vault by content hash, the generated
//! GLB is round-tripped through the `gltf` importer (a different code path than the writer), and
//! the PBR material is validated + shaded through the engine's own Cook-Torrance path. Each
//! acceptance boolean gates the process (a failed verdict is a non-zero exit), and >=3 edge cases
//! per stage are proven to fail loud (doctrine #800).

use std::{fs, io};

use litd_engine::{
    asset_gen::{
        auto_material::auto_material,
        concept_art::{ConceptArtGenerator, ConceptArtRequest},
        concept_art_intake::ConceptArtIntake,
        concept_art_local::DeterministicLocalGenerator,
        glb_writer::validate_glb,
        mesh_gen::MeshGenRequest,
        mesh_gen_local::SilhouetteExtrudeGenerator,
        mesh_qa::{run_silhouette_mesh_pipeline, MeshQaConfig},
        AssetGenError,
    },
    calyx_persistence::{EngineCalyxDatabase, EngineCalyxDatabaseConfig},
    fsv_artifacts::begin_issue_run,
};
use serde_json::json;

const TS: i64 = 1_720_000_000;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue789_791_asset_gen")?;
    let vault_dir = run.run_dir().join("aster-vault");
    let image_dir = run.run_dir().join("concept-art");
    let database = EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir))?;
    let generator = DeterministicLocalGenerator::new();

    // ---- #789: generate + versioned intake + provenance readback by hash ----
    let request = ConceptArtRequest::square("obsidian golem statue", "litd-ref-v1", 42, 128);
    let image = generator.generate(&request, TS)?;
    let intake = ConceptArtIntake::new(database.clone(), &image_dir);
    let receipt = intake.intake("golem-concept", &image)?;

    // Independent readback: pull the provenance out of Aster by content hash.
    let stored = intake
        .version_for_hash("golem-concept", &image.bytes_sha256)?
        .ok_or_else(|| io::Error::other("provenance not found by hash"))?;
    let png_on_disk = fs::read(&receipt.png_path)?;
    let png_sha_matches = litd_hash::sha256_hex(&png_on_disk) == image.bytes_sha256;

    let intake_ok = receipt.version == 1
        && stored.provenance.prompt == "obsidian golem statue"
        && stored.provenance.seed == 42
        && stored.provenance.model_id == "litd-ref-v1"
        && stored.provenance.generated_at_unix == TS
        && stored.entry.bytes_sha256 == image.bytes_sha256
        && !receipt.version_record_sha256.is_empty()
        && png_sha_matches;

    // Edge cases (must fail loud): bad prompt, policy refusal, duplicate.
    let edge_bad_prompt = matches!(
        generator.generate(&ConceptArtRequest::square("  ", "m", 1, 64), TS),
        Err(AssetGenError::InvalidRequest { .. })
    );
    let edge_refusal = matches!(
        generator.generate(&ConceptArtRequest::square("nsfw golem", "m", 1, 64), TS),
        Err(AssetGenError::RefusedContent { .. })
    );
    let edge_duplicate = matches!(
        intake.intake("golem-concept", &image),
        Err(AssetGenError::DuplicateAsset { version: 1, .. })
    );
    let stage_789 = intake_ok && edge_bad_prompt && edge_refusal && edge_duplicate;
    ensure(stage_789, "stage #789 concept-art intake/provenance acceptance failed")?;

    // ---- #790: image -> mesh + QA, ship clean, flag hard ----
    let mesh_gen = SilhouetteExtrudeGenerator::new();
    let qa = MeshQaConfig::default();
    let outcome =
        run_silhouette_mesh_pipeline(&mesh_gen, &MeshGenRequest::faithful("golem-mesh"), &image, &qa)?;
    let artifact = outcome.require_shipped()?;
    let glb_path = run.artifact_path("golem-mesh.glb")?;
    fs::write(&glb_path, &artifact.glb)?;
    let glb_on_disk = fs::read(&glb_path)?;
    let validation = validate_glb(&glb_on_disk).map_err(io::Error::other)?;
    let glb_sha_matches = litd_hash::sha256_hex(&glb_on_disk) == artifact.glb_sha256;

    // Edge: a thin "strap" subject must be flagged for QA, never shipped.
    let strap_image = thin_strap_image(96);
    let strap_outcome =
        run_silhouette_mesh_pipeline(&mesh_gen, &MeshGenRequest::faithful("strap"), &strap_image, &qa)?;
    // Edge: empty silhouette fails loud.
    let blank = blank_image(64);
    let edge_blank = matches!(
        mesh_gen.generate(&MeshGenRequest::faithful("blank"), &blank),
        Err(AssetGenError::GeneratorOutput { .. })
    );
    // Edge: a malformed request fails loud before any generation.
    let edge_invalid_request = {
        let mut bad = MeshGenRequest::faithful("bad");
        bad.grid_resolution = 2;
        matches!(bad.validate(), Err(AssetGenError::InvalidRequest { .. }))
    };

    let stage_790 = !outcome.flagged_for_qa
        && validation.primitive_count == 1
        && validation.position_accessors == 1
        && validation.index_count == artifact.mesh.indices.len()
        && glb_sha_matches
        && strap_outcome.flagged_for_qa
        && strap_outcome.shipped.is_none()
        && edge_blank
        && edge_invalid_request;
    ensure(stage_790, "stage #790 mesh gen/QA acceptance failed")?;

    // ---- #791: auto-texture / PBR material + shade proof ----
    let material_report = auto_material("golem-material", &image)?;
    let edge_bad_factor = {
        let mut bad = material_report.material.clone();
        bad.roughness_factor = 0.0;
        matches!(
            litd_engine::asset_gen::auto_material::validate_material(&bad),
            Err(AssetGenError::MaterialInvalid(_))
        )
    };
    let edge_missing_slot = {
        let material = litd_engine::render::material::PbrMaterial::new("incomplete");
        matches!(
            litd_engine::asset_gen::auto_material::validate_material(&material),
            Err(AssetGenError::MaterialInvalid(_))
        )
    };
    let edge_bad_basecolor = {
        let mut bad = material_report.material.clone();
        bad.base_color_factor.x = 2.0;
        matches!(
            litd_engine::asset_gen::auto_material::validate_material(&bad),
            Err(AssetGenError::MaterialInvalid(_))
        )
    };
    let stage_791 = material_report.all_samples_finite
        && material_report.shade_samples.len() == 3
        && material_report
            .shade_samples
            .iter()
            .any(|s| s.color.iter().any(|c| *c > 0.0))
        && edge_bad_factor
        && edge_missing_slot
        && edge_bad_basecolor;
    ensure(stage_791, "stage #791 auto-material acceptance failed")?;

    let report = json!({
        "schema": "litd.engine.issue789_791.asset_gen_fsv.v1",
        "schema_version": 1,
        "issues": [789, 790, 791],
        "source_of_truth": {
            "report_path": run.report_path().display().to_string(),
            "vault_dir": vault_dir.display().to_string(),
            "concept_art_png": receipt.png_path,
            "generated_glb": glb_path.display().to_string(),
        },
        "stage_789_concept_art": {
            "accepted": stage_789,
            "asset_id": receipt.asset_id,
            "version": receipt.version,
            "bytes_sha256": image.bytes_sha256,
            "version_record_sha256": receipt.version_record_sha256,
            "ledger_record_sha256": receipt.ledger_record_sha256,
            "provenance": stored.provenance,
            "png_sha_matches": png_sha_matches,
            "edges": {
                "bad_prompt_failed_loud": edge_bad_prompt,
                "refusal_failed_loud": edge_refusal,
                "duplicate_failed_loud": edge_duplicate,
            }
        },
        "stage_790_mesh": {
            "accepted": stage_790,
            "shipped_glb_sha256": artifact.glb_sha256,
            "glb_validation": validation,
            "triangle_count": artifact.mesh.triangle_count(),
            "vertex_count": artifact.mesh.vertex_count(),
            "attempts": outcome.attempts,
            "strap_flagged_for_qa": strap_outcome.flagged_for_qa,
            "strap_attempts": strap_outcome.attempts,
            "edges": {
                "blank_silhouette_failed_loud": edge_blank,
                "invalid_request_failed_loud": edge_invalid_request
            }
        },
        "stage_791_material": {
            "accepted": stage_791,
            "material": material_report.material,
            "map_hashes": material_report.maps.iter().map(|m| json!({
                "slot": format!("{:?}", m.slot),
                "asset_id": m.asset_id,
                "sha256": m.bytes_sha256
            })).collect::<Vec<_>>(),
            "shade_samples": material_report.shade_samples,
            "edges": {
                "invalid_factor_failed_loud": edge_bad_factor,
                "missing_slot_failed_loud": edge_missing_slot,
                "out_of_range_base_color_failed_loud": edge_bad_basecolor,
            }
        },
        "acceptance": { "stage_789": stage_789, "stage_790": stage_790, "stage_791": stage_791 }
    });
    let readback_report = run.write_report(&report)?;
    println!(
        "ISSUE789_791_ASSET_GEN_FSV report={} sha256={} run_id={} img_sha={} glb_sha={} glb_prims={} tris={} strap_flagged={} shade_finite={} s789={} s790={} s791={}",
        readback_report.path.display(),
        readback_report.sha256,
        run.run_id(),
        &image.bytes_sha256[..16],
        &artifact.glb_sha256[..16],
        validation.primitive_count,
        artifact.mesh.triangle_count(),
        strap_outcome.flagged_for_qa,
        material_report.all_samples_finite,
        stage_789,
        stage_790,
        stage_791
    );
    Ok(())
}

fn ensure(condition: bool, message: &str) -> io::Result<()> {
    if condition {
        Ok(())
    } else {
        Err(io::Error::other(message))
    }
}

fn blank_image(edge: u32) -> litd_engine::asset_gen::concept_art::GeneratedImage {
    let rgba = vec![0u8; (edge * edge * 4) as usize];
    litd_engine::asset_gen::concept_art::GeneratedImage::from_rgba(edge, edge, rgba, provenance())
        .expect("blank image")
}

fn thin_strap_image(edge: u32) -> litd_engine::asset_gen::concept_art::GeneratedImage {
    let mut rgba = vec![0u8; (edge * edge * 4) as usize];
    let c = edge as i64 / 2;
    let mut set = |x: i64, y: i64| {
        if x >= 0 && y >= 0 && x < edge as i64 && y < edge as i64 {
            let idx = (y as usize * edge as usize + x as usize) * 4;
            rgba[idx] = 200;
            rgba[idx + 3] = 255;
        }
    };
    for t in -(c - 2)..=(c - 2) {
        set(c + t, c);
        set(c, c + t);
        set(c + t, c + t);
        set(c + t, c - t);
    }
    litd_engine::asset_gen::concept_art::GeneratedImage::from_rgba(edge, edge, rgba, provenance())
        .expect("strap image")
}

fn provenance() -> litd_engine::asset_gen::concept_art::ConceptArtProvenance {
    litd_engine::asset_gen::concept_art::ConceptArtProvenance {
        prompt: "edge-case".to_string(),
        negative_prompt: String::new(),
        seed: 0,
        model_id: "test".to_string(),
        generator_kind: litd_engine::asset_gen::concept_art::GeneratorKind::DeterministicLocal,
        tool_version: litd_engine::asset_gen::ASSET_GEN_TOOL_VERSION.to_string(),
        generated_at_unix: TS,
    }
}
