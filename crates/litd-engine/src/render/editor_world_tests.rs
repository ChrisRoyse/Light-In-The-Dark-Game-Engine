use super::*;

#[test]
fn viewport_rejects_zero_size() {
    match EditorViewportRect::new(0, 0, 0, 720) {
        Err(EngineError::EditorWorldRendererInvalidConfig { field, reason }) => {
            assert_eq!(field, "viewport_rect");
            assert!(reason.contains("non-zero"));
        }
        other => panic!("expected EditorWorldRendererInvalidConfig, got {other:?}"),
    }
}

#[test]
fn viewport_rejects_surface_overflow() {
    match EditorViewportRect::from_float_bounds(12.0, 40.0, 820.0, 720.0, 800, 720) {
        Err(EngineError::EditorWorldRendererInvalidConfig { field, reason }) => {
            assert_eq!(field, "viewport_rect");
            assert!(reason.contains("exceeds surface"));
        }
        other => panic!("expected EditorWorldRendererInvalidConfig, got {other:?}"),
    }
}

#[test]
fn viewport_float_bounds_round_inside_chrome_edges() {
    let viewport =
        EditorViewportRect::from_float_bounds(410.001, 74.001, 1548.999, 820.999, 1920, 1080)
            .unwrap();

    assert_eq!(viewport.x, 411);
    assert_eq!(viewport.y, 75);
    assert_eq!(viewport.x + viewport.width, 1548);
    assert_eq!(viewport.y + viewport.height, 820);
}

#[test]
fn camera_allows_level_runtime_pitch_for_first_person_playtest() {
    let camera = EditorWorldCameraState {
        target_world: Vec3::ZERO,
        distance: 128.0,
        yaw_degrees: 45.0,
        pitch_degrees: 0.0,
    };
    camera.validate().unwrap();
}

#[test]
fn camera_rejects_extreme_pitch() {
    let camera = EditorWorldCameraState {
        target_world: Vec3::ZERO,
        distance: 128.0,
        yaw_degrees: 45.0,
        pitch_degrees: 92.0,
    };
    match camera.validate() {
        Err(EngineError::EditorWorldRendererInvalidConfig { field, reason }) => {
            assert_eq!(field, "camera");
            assert!(reason.contains("pitch -89..89"));
        }
        other => panic!("expected EditorWorldRendererInvalidConfig, got {other:?}"),
    }
}

#[test]
fn reference_scene_is_real_indexed_geometry() {
    let metrics = reference_editor_world_scene_metrics().unwrap();
    assert!(metrics.vertex_count > 200);
    assert!(metrics.index_count > 300);
    assert!(metrics.triangle_count > 100);
    assert_eq!(metrics.index_count, metrics.triangle_count * 3);
}

#[test]
fn blank_scene_allows_zero_authored_geometry() {
    let scene = EditorWorldSceneBuffers::new(
        "blank_world.authoring_test",
        "litd.test.blank_world",
        "generated://test/blank-world",
        0,
        0,
        0,
        0,
        Vec::new(),
        Vec::new(),
        0,
        test_texture("base"),
        test_texture("normal"),
        test_texture("metallic-roughness"),
    )
    .unwrap();

    let metrics = scene.metrics().unwrap();

    assert_eq!(metrics.vertex_count, 0);
    assert_eq!(metrics.index_count, 0);
    assert_eq!(metrics.triangle_count, 0);
    assert_eq!(metrics.mesh_primitives, 0);
}

#[test]
fn partial_blank_scene_buffers_fail_loud() {
    let vertex = EditorWorldVertex::new(
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 0.0, 0.0, 1.0],
        [0.0, 0.0],
        [1.0, 1.0, 1.0, 0.0],
        [0.0, 0.8, 1.0, 0.0],
    );
    let error = match EditorWorldSceneBuffers::new(
        "broken_blank_world",
        "litd.test.broken_blank_world",
        "generated://test/broken-blank-world",
        0,
        0,
        0,
        0,
        vec![vertex],
        Vec::new(),
        1,
        test_texture("base"),
        test_texture("normal"),
        test_texture("metallic-roughness"),
    ) {
        Ok(_) => panic!("expected partial blank scene buffers to fail"),
        Err(error) => error,
    };

    match error {
        EngineError::EditorWorldRendererInvalidConfig { field, reason } => {
            assert_eq!(field, "reference_scene");
            assert!(reason.contains("empty scene requires zero vertices"));
        }
        other => panic!("expected EditorWorldRendererInvalidConfig, got {other:?}"),
    }
}

#[test]
fn oversized_editor_world_scene_budget_fails_loud_before_gpu_allocation() {
    let vertex_count = editor_world_scene::MAX_EDITOR_WORLD_VERTEX_BUFFER_BYTES
        / std::mem::size_of::<EditorWorldVertex>()
        + 1;
    let index_count = editor_world_scene::MAX_EDITOR_WORLD_SCENE_TRIANGLES * 3 + 3;

    let error = match editor_world_scene::validate_scene_budget(vertex_count, index_count) {
        Ok(_) => panic!("expected oversized editor world scene budget to fail"),
        Err(error) => error,
    };

    match error {
        EngineError::EditorWorldRendererInvalidConfig { field, reason } => {
            assert_eq!(field, "reference_scene.budget");
            assert!(reason.contains("scene exceeds editor renderer budget"));
            assert!(reason.contains("vertex_buffer_bytes"));
            assert!(reason.contains("triangles"));
        }
        other => panic!("expected EditorWorldRendererInvalidConfig, got {other:?}"),
    }
}

#[test]
fn editor_world_shader_keeps_hdr_emissive_and_tonemap_contract() {
    assert!(EDITOR_WORLD_WGSL.contains("litd_editor_world_emissive_fs"));
    assert!(EDITOR_WORLD_WGSL.contains("litd_editor_world_atmosphere_fog"));
    assert!(EDITOR_WORLD_WGSL.contains("emissive_strength"));
    assert!(EDITOR_WORLD_WGSL.contains("bloom_hint"));
    assert!(EDITOR_WORLD_WGSL.contains("alpha_cutoff < -0.5"));
    assert!(EDITOR_WORLD_WGSL.contains("world.atmosphere"));
    assert!(EDITOR_WORLD_POST_WGSL.contains("litd_editor_world_blur_horizontal_fs"));
    assert!(EDITOR_WORLD_POST_WGSL.contains("litd_editor_world_blur_vertical_fs"));
    assert!(EDITOR_WORLD_POST_WGSL.contains("litd_editor_world_composite_fs"));
    assert!(EDITOR_WORLD_POST_WGSL.contains("litd_editor_world_post_tonemap_aces"));
    assert!(EDITOR_WORLD_POST_WGSL.contains("litd_editor_world_color_grade"));
    assert!(EDITOR_WORLD_POST_WGSL.contains("litd_editor_world_ed11_cinematic_veil"));
    assert!(EDITOR_WORLD_POST_WGSL.contains("smoke_band"));
    assert!(EDITOR_WORLD_POST_WGSL.contains("litd_editor_world_background_atmosphere"));
    assert!(EDITOR_WORLD_POST_WGSL.contains("litd_editor_world_clear_background_mask"));
    assert!(EDITOR_WORLD_POST_WGSL.contains("shadow_cool"));
    assert!(EDITOR_WORLD_POST_WGSL.contains("warm_highlights"));
    assert!(EDITOR_WORLD_POST_WGSL.contains("litd_editor_blank_world_grid"));
}

#[test]
fn editor_world_uniform_keeps_wgsl_vec4_alignment() {
    assert_eq!(std::mem::size_of::<EditorWorldUniform>(), 144);
    assert_eq!(
        editor_world_evidence::ATMOSPHERE_MODEL,
        "exponential_squared_distance_plus_height_fog"
    );
    assert!(editor_world_evidence::ATMOSPHERE_PROFILE.contains("fog_color=0.018,0.032,0.052"));
    assert!(editor_world_evidence::ATMOSPHERE_PROFILE.contains("height_reference=-12"));
    assert!(editor_world_evidence::ATMOSPHERE_PROFILE.contains("distance_start=96"));
    assert!(editor_world_evidence::ATMOSPHERE_PROFILE.contains("fog_max=0.58"));
}

#[test]
fn editor_world_evidence_reports_background_atmosphere_contract() {
    assert_eq!(
        editor_world_post::BACKGROUND_MODEL_LABEL,
        "ed11_clear_color_screen_space_atmosphere"
    );
    assert!(editor_world_post::BACKGROUND_PROFILE_LABEL.contains("clear=0.022,0.030,0.044"));
    assert!(editor_world_post::BACKGROUND_PROFILE_LABEL.contains("mist_band=0.43"));
    assert!(editor_world_post::EDITOR_WORLD_POST_WGSL.contains("ed11_cinematic_veil"));
}

#[test]
fn scene_layer_validation_rejects_non_triangle_aligned_ranges() {
    let error = match EditorWorldSceneBuffers::new_with_layers(
        "layered_world",
        "litd.test.layered_world",
        "generated://test/layered-world",
        0,
        0,
        0,
        0,
        vec![test_vertex(); 4],
        vec![0, 1, 2, 0, 2, 3],
        vec![EditorWorldSceneLayer::new(
            EditorWorldSceneLayerKind::Foliage,
            1,
            3,
        )],
        1,
        test_texture("base"),
        test_texture("normal"),
        test_texture("metallic-roughness"),
    ) {
        Ok(_) => panic!("expected misaligned foliage layer range to fail"),
        Err(error) => error,
    };

    match error {
        EngineError::EditorWorldRendererInvalidConfig { field, reason } => {
            assert_eq!(field, "reference_scene.layers");
            assert!(reason.contains("triangle indices"));
        }
        other => panic!("expected EditorWorldRendererInvalidConfig, got {other:?}"),
    }
}

#[test]
fn foliage_visibility_complements_scene_index_ranges() {
    let layers = vec![EditorWorldSceneLayer::new(
        EditorWorldSceneLayerKind::Foliage,
        3,
        6,
    )];
    editor_world_layers::validate_scene_layers(&layers, 12).unwrap();

    let visible = editor_world_layers::visible_index_ranges(
        12,
        &layers,
        EditorWorldLayerVisibility { foliage: true },
    );
    let hidden = editor_world_layers::visible_index_ranges(
        12,
        &layers,
        EditorWorldLayerVisibility { foliage: false },
    );

    assert_eq!(visible, vec![0..12]);
    assert_eq!(hidden, vec![0..3, 9..12]);
    assert_eq!(
        editor_world_layers::hidden_index_count(
            &layers,
            EditorWorldLayerVisibility { foliage: false }
        ),
        6
    );
}

fn test_vertex() -> EditorWorldVertex {
    EditorWorldVertex::new(
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 0.0, 0.0, 1.0],
        [0.0, 0.0],
        [1.0, 1.0, 1.0, 0.0],
        [0.0, 0.8, 1.0, 0.0],
    )
}

fn test_texture(label: &'static str) -> EditorWorldTextureData {
    EditorWorldTextureData::new(
        format!("test-{label}"),
        format!("generated://test/{label}"),
        1,
        1,
        vec![255, 255, 255, 255],
    )
    .unwrap()
}
