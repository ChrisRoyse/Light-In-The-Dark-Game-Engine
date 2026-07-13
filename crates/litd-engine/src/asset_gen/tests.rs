//! Unit tests for the asset-generation framework (#789/#790/#791).

use crate::{
    calyx_persistence::{EngineCalyxDatabase, EngineCalyxDatabaseConfig},
    test_temp::TestTempDir,
};

use super::{
    auto_material::{auto_material, build_material, derive_pbr_maps, validate_material, REQUIRED_SLOTS},
    concept_art::{ConceptArtGenerator, ConceptArtRequest, GeneratorKind},
    concept_art_intake::ConceptArtIntake,
    concept_art_local::DeterministicLocalGenerator,
    mesh_gen::{MeshGenRequest, MeshGenerator},
    mesh_gen_local::SilhouetteExtrudeGenerator,
    mesh_qa::{analyze_mesh, run_silhouette_mesh_pipeline, MeshQaConfig},
    png_encode::{adler32, crc32, encode_rgba_png},
    AssetGenError,
};
use crate::render::material::{PbrMaterial, TextureBinding, TextureSlot};

const TS: i64 = 1_720_000_000;

fn local_gen() -> DeterministicLocalGenerator {
    DeterministicLocalGenerator::new()
}

fn image(prompt: &str, seed: u64, edge: u32) -> super::concept_art::GeneratedImage {
    local_gen()
        .generate(&ConceptArtRequest::square(prompt, "litd-ref", seed, edge), TS)
        .expect("generate")
}

// ---- #789 concept-art generation + provenance ----

#[test]
fn empty_prompt_fails_loud() {
    let req = ConceptArtRequest::square("   ", "litd-ref", 1, 64);
    match local_gen().generate(&req, TS) {
        Err(AssetGenError::InvalidRequest { field, .. }) => assert_eq!(field, "prompt"),
        other => panic!("expected InvalidRequest, got {other:?}"),
    }
}

#[test]
fn oversize_canvas_fails_loud() {
    let req = ConceptArtRequest::square("knight", "litd-ref", 1, 99_999);
    assert!(matches!(
        local_gen().generate(&req, TS),
        Err(AssetGenError::InvalidRequest { .. })
    ));
}

#[test]
fn disallowed_prompt_is_refused() {
    let req = ConceptArtRequest::square("nsfw knight", "litd-ref", 1, 64);
    match local_gen().generate(&req, TS) {
        Err(AssetGenError::RefusedContent { term }) => assert_eq!(term, "nsfw"),
        other => panic!("expected RefusedContent, got {other:?}"),
    }
}

#[test]
fn generation_is_deterministic() {
    let a = image("stone golem", 7, 64);
    let b = image("stone golem", 7, 64);
    assert_eq!(a.bytes_sha256, b.bytes_sha256);
    assert_eq!(a.png, b.png);
    // A different seed yields different pixels.
    let c = image("stone golem", 8, 64);
    assert_ne!(a.bytes_sha256, c.bytes_sha256);
    assert_eq!(a.provenance.generator_kind, GeneratorKind::DeterministicLocal);
}

#[test]
fn generated_png_has_valid_signature_and_subject() {
    let img = image("wizard", 3, 64);
    assert_eq!(&img.png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    let opaque = img.rgba.chunks_exact(4).filter(|px| px[3] == 255).count();
    assert!(opaque > 0, "silhouette must contain a subject");
    assert!(opaque < (img.width * img.height) as usize, "must have transparent background");
}

#[test]
fn png_checksums_match_known_values() {
    // "IEND" CRC is a fixed constant in every PNG.
    assert_eq!(crc32(b"IEND"), 0xAE42_6082);
    assert_eq!(adler32(b""), 1);
    assert!(encode_rgba_png(0, 1, &[]).is_err());
}

#[test]
fn intake_versions_and_rejects_duplicates() {
    let tmp = TestTempDir::new("asset-gen-intake");
    let db = EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(
        tmp.path().join("vault"),
    ))
    .expect("open db");
    let intake = ConceptArtIntake::new(db, tmp.path().join("images"));

    let v1_img = image("orc chieftain", 1, 64);
    let r1 = intake.intake("orc-chief", &v1_img).expect("intake v1");
    assert_eq!(r1.version, 1);
    assert!(!r1.version_record_sha256.is_empty());

    // A new distinct image is version 2.
    let v2_img = image("orc chieftain", 2, 64);
    let r2 = intake.intake("orc-chief", &v2_img).expect("intake v2");
    assert_eq!(r2.version, 2);

    // Re-intaking identical bytes fails loud.
    match intake.intake("orc-chief", &v1_img) {
        Err(AssetGenError::DuplicateAsset { version, .. }) => assert_eq!(version, 1),
        other => panic!("expected DuplicateAsset, got {other:?}"),
    }

    // Readback by hash returns the stored provenance.
    let found = intake
        .version_for_hash("orc-chief", &v1_img.bytes_sha256)
        .expect("lookup")
        .expect("present");
    assert_eq!(found.version, 1);
    assert_eq!(found.provenance.prompt, "orc chieftain");
    assert_eq!(found.provenance.seed, 1);
    assert_eq!(intake.read_ledger("orc-chief").unwrap().versions.len(), 2);
}

// ---- #790 image -> mesh + QA ----

#[test]
fn solid_subject_extrudes_to_watertight_mesh() {
    // A filled rectangle is HV-convex, so its extrusion has no pinch points and is watertight.
    let img = solid_rect_image(64);
    let extruder = SilhouetteExtrudeGenerator::new();
    let req = MeshGenRequest::faithful("rect-mesh");
    let mesh = extruder.generate(&req, &img).expect("mesh");
    assert!(mesh.triangle_count() > 0);
    let report = analyze_mesh(&mesh);
    assert_eq!(report.degenerate_triangles, 0);
    assert_eq!(report.non_manifold_edges, 0);
    assert!(report.watertight, "extruded solid must be watertight: {report:?}");
}

#[test]
fn invalid_mesh_request_fails_loud() {
    let mut req = MeshGenRequest::faithful("bad");
    req.grid_resolution = 2; // below the 4..=512 floor
    assert!(matches!(
        req.validate(),
        Err(AssetGenError::InvalidRequest { .. })
    ));
}

#[test]
fn glb_roundtrips_through_gltf_importer() {
    let img = image("boulder", 5, 64);
    let extruder = SilhouetteExtrudeGenerator::new();
    let mesh = extruder
        .generate(&MeshGenRequest::faithful("boulder-mesh"), &img)
        .expect("mesh");
    let glb = mesh.to_glb("boulder-mesh").expect("glb");
    assert_eq!(&glb[..4], b"glTF");
    // Independent readback: parse with the gltf crate (a different code path than the writer).
    let imported = gltf::import_slice(&glb).expect("gltf import");
    let doc = imported.0;
    let prim_count: usize = doc.meshes().map(|m| m.primitives().count()).sum();
    assert_eq!(prim_count, 1);
}

#[test]
fn full_solid_ships_and_thin_input_is_flagged() {
    let extruder = SilhouetteExtrudeGenerator::new();
    let cfg = MeshQaConfig::default();

    // Solid subject: passes QA and ships.
    let solid = image("anvil", 9, 96);
    let out = run_silhouette_mesh_pipeline(&extruder, &MeshGenRequest::faithful("anvil"), &solid, &cfg)
        .expect("pipeline");
    assert!(!out.flagged_for_qa, "solid must ship: {:?}", out.attempts);
    let artifact = out.require_shipped().expect("shipped");
    assert!(!artifact.glb_sha256.is_empty());

    // Thin "strap" subject: an asterisk of 1-cell-wide arms that cleanup cannot rescue.
    let thin = thin_strap_image(96);
    let out = run_silhouette_mesh_pipeline(&extruder, &MeshGenRequest::faithful("strap"), &thin, &cfg)
        .expect("pipeline");
    assert!(out.flagged_for_qa, "thin strap must be flagged: {:?}", out.attempts);
    assert!(out.shipped.is_none(), "flagged mesh must NOT ship");
    assert!(matches!(
        out.require_shipped(),
        Err(AssetGenError::MeshFlaggedForQa { .. })
    ));
}

#[test]
fn empty_silhouette_fails_loud() {
    // A fully transparent image has no subject to extrude.
    let img = blank_image(64);
    let extruder = SilhouetteExtrudeGenerator::new();
    assert!(matches!(
        extruder.generate(&MeshGenRequest::faithful("blank"), &img),
        Err(AssetGenError::GeneratorOutput { .. })
    ));
}

// ---- #791 auto-texture / PBR material ----

#[test]
fn auto_material_builds_valid_material_and_shades() {
    let img = image("bronze shield", 11, 64);
    let report = auto_material("bronze-shield-mat", &img).expect("auto material");
    assert!(report.all_samples_finite);
    assert_eq!(report.shade_samples.len(), 3);
    for slot in REQUIRED_SLOTS {
        assert!(report.material.has_texture(slot), "missing {slot:?}");
    }
    // A shaded colour must be non-zero somewhere (the material actually reflects light).
    assert!(report
        .shade_samples
        .iter()
        .any(|s| s.color.iter().any(|c| *c > 0.0)));
}

#[test]
fn derived_maps_are_content_addressed() {
    let img = image("bronze shield", 11, 64);
    let maps = derive_pbr_maps(&img).expect("maps");
    for map in maps.iter() {
        assert_eq!(map.bytes_sha256.len(), 64);
        assert!(map.asset_id.starts_with("gen-tex/"));
    }
    assert_ne!(maps.base_color.bytes_sha256, maps.normal.bytes_sha256);
}

#[test]
fn invalid_material_factor_fails_loud() {
    let img = image("bronze shield", 11, 64);
    let maps = derive_pbr_maps(&img).expect("maps");
    let mut material = build_material("m", &maps).expect("build");
    material.roughness_factor = 0.0; // below the engine's 0.04 floor
    assert!(matches!(
        validate_material(&material),
        Err(AssetGenError::MaterialInvalid(_))
    ));
}

#[test]
fn material_missing_required_slot_fails_loud() {
    let material = PbrMaterial::new("incomplete")
        .with_texture(TextureBinding::new(TextureSlot::BaseColor, "base"));
    assert!(matches!(
        validate_material(&material),
        Err(AssetGenError::MaterialInvalid(_))
    ));
}

#[test]
fn material_out_of_range_base_color_fails_loud() {
    let img = image("bronze shield", 11, 64);
    let maps = derive_pbr_maps(&img).expect("maps");
    let mut material = build_material("m", &maps).expect("build");
    material.base_color_factor.x = 2.0; // above the engine's 0..=1 range
    assert!(matches!(
        validate_material(&material),
        Err(AssetGenError::MaterialInvalid(_))
    ));
}

// ---- helpers ----

fn blank_image(edge: u32) -> super::concept_art::GeneratedImage {
    let rgba = vec![0u8; (edge * edge * 4) as usize];
    let prov = super::concept_art::ConceptArtProvenance {
        prompt: "blank".to_string(),
        negative_prompt: String::new(),
        seed: 0,
        model_id: "test".to_string(),
        generator_kind: GeneratorKind::DeterministicLocal,
        tool_version: super::ASSET_GEN_TOOL_VERSION.to_string(),
        generated_at_unix: TS,
    };
    super::concept_art::GeneratedImage::from_rgba(edge, edge, rgba, prov).expect("blank")
}

/// A solid filled rectangle centred in the image (opaque interior, transparent margin). HV-convex,
/// so its extrusion is watertight with no pinch points.
fn solid_rect_image(edge: u32) -> super::concept_art::GeneratedImage {
    let mut rgba = vec![0u8; (edge * edge * 4) as usize];
    let margin = edge / 8;
    for y in margin..(edge - margin) {
        for x in margin..(edge - margin) {
            let idx = (y as usize * edge as usize + x as usize) * 4;
            rgba[idx] = 180;
            rgba[idx + 1] = 140;
            rgba[idx + 2] = 90;
            rgba[idx + 3] = 255;
        }
    }
    let prov = super::concept_art::ConceptArtProvenance {
        prompt: "solid rect".to_string(),
        negative_prompt: String::new(),
        seed: 0,
        model_id: "test".to_string(),
        generator_kind: GeneratorKind::DeterministicLocal,
        tool_version: super::ASSET_GEN_TOOL_VERSION.to_string(),
        generated_at_unix: TS,
    };
    super::concept_art::GeneratedImage::from_rgba(edge, edge, rgba, prov).expect("rect")
}

/// A thin asterisk: 1-cell-wide arms from the centre. Erosion during cleanup destroys the arms,
/// so QA can never rescue it -> it must be flagged, never shipped.
fn thin_strap_image(edge: u32) -> super::concept_art::GeneratedImage {
    let mut rgba = vec![0u8; (edge * edge * 4) as usize];
    let c = edge as i64 / 2;
    let set = |rgba: &mut [u8], x: i64, y: i64| {
        if x >= 0 && y >= 0 && x < edge as i64 && y < edge as i64 {
            let idx = (y as usize * edge as usize + x as usize) * 4;
            rgba[idx] = 200;
            rgba[idx + 3] = 255;
        }
    };
    for t in -(c - 2)..=(c - 2) {
        set(&mut rgba, c + t, c); // horizontal arm
        set(&mut rgba, c, c + t); // vertical arm
        set(&mut rgba, c + t, c + t); // diagonal arm
        set(&mut rgba, c + t, c - t); // anti-diagonal arm
    }
    let prov = super::concept_art::ConceptArtProvenance {
        prompt: "thin strap".to_string(),
        negative_prompt: String::new(),
        seed: 0,
        model_id: "test".to_string(),
        generator_kind: GeneratorKind::DeterministicLocal,
        tool_version: super::ASSET_GEN_TOOL_VERSION.to_string(),
        generated_at_unix: TS,
    };
    super::concept_art::GeneratedImage::from_rgba(edge, edge, rgba, prov).expect("strap")
}
