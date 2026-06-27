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
fn camera_rejects_non_bird_eye_pitch() {
    let camera = EditorWorldCameraState {
        target_world: Vec3::ZERO,
        distance: 128.0,
        yaw_degrees: 45.0,
        pitch_degrees: 4.0,
    };
    match camera.validate() {
        Err(EngineError::EditorWorldRendererInvalidConfig { field, reason }) => {
            assert_eq!(field, "camera");
            assert!(reason.contains("negative bird-eye"));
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
