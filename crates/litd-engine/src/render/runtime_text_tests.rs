use super::*;
use crate::{
    math::{Mat4, Vec3, Vec4},
    render::{
        font::{FontAtlasBuildRequest, reference_windows_font_path},
        ui::UiRenderSettings,
    },
};

const CHARSET: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789 ";

fn atlas_request() -> FontAtlasBuildRequest {
    FontAtlasBuildRequest::for_text(reference_windows_font_path(), CHARSET, 40.0, 64, 8, 12)
}

fn settings() -> UiRenderSettings {
    UiRenderSettings {
        viewport_width: 1280.0,
        viewport_height: 720.0,
    }
}

fn label(id: &str, text: &str, world: Vec3) -> WorldLabel {
    WorldLabel {
        id: id.to_string(),
        text: text.to_string(),
        world_position: world,
        world_offset: Vec3::ZERO,
        font_px: 32.0,
        color: Vec4::ONE,
    }
}

fn damage(id: &str, text: &str, world: Vec3) -> DamageNumber {
    DamageNumber {
        id: id.to_string(),
        text: text.to_string(),
        world_position: world,
        age_seconds: 0.5,
        lifetime_seconds: 1.0,
        rise_px_per_second: 30.0,
        font_px: 28.0,
        color: Vec4::ONE,
    }
}

#[cfg(feature = "full-tests")]
#[test]
fn atlas_cache_builds_once_and_reuses() {
    let mut cache = FontAtlasCache::new();
    let first = cache.get_or_build(atlas_request()).unwrap();
    assert_eq!(cache.misses(), 1);
    assert_eq!(cache.hits(), 0);
    let second = cache.get_or_build(atlas_request()).unwrap();
    assert_eq!(cache.misses(), 1, "identical request must not rebuild");
    assert_eq!(cache.hits(), 1);
    assert_eq!(cache.len(), 1);
    // Same underlying atlas, shared (not re-cloned).
    assert!(std::sync::Arc::ptr_eq(&first, &second));
}

#[cfg(feature = "full-tests")]
#[test]
fn plan_renders_onscreen_label_and_damage_and_verifies() {
    let mut cache = FontAtlasCache::new();
    let scene = RuntimeTextScene {
        settings: settings(),
        view_projection: Mat4::IDENTITY,
        labels: vec![label("onscreen", "Ashen Reach", Vec3::ZERO)],
        damage_numbers: vec![damage("hit", "245", Vec3::ZERO)],
    };
    let plan = build_runtime_text_plan(&mut cache, &atlas_request(), &scene).unwrap();

    assert_eq!(cache.misses(), 1);

    let outcome = |id: &str| {
        plan.entries
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.outcome)
            .unwrap()
    };

    match outcome("onscreen") {
        RuntimeTextOutcome::Rendered { quad_count, .. } => assert_eq!(quad_count, 11),
        other => panic!("onscreen label not rendered: {other:?}"),
    }
    match outcome("hit") {
        RuntimeTextOutcome::Rendered { quad_count, .. } => assert_eq!(quad_count, 3),
        other => panic!("damage number not rendered: {other:?}"),
    }

    assert_eq!(plan.rendered_count, 2);
    assert_eq!(plan.label_quad_count, 11);
    assert_eq!(plan.damage_quad_count, 3);
    assert_eq!(
        plan.quads.len(),
        plan.label_quad_count + plan.damage_quad_count
    );

    verify_runtime_text_plan_integrity(&plan).unwrap();

    let _ = build_runtime_text_plan(&mut cache, &atlas_request(), &scene).unwrap();
    assert_eq!(cache.misses(), 1);
    assert!(cache.hits() >= 1);
}

#[cfg(feature = "full-tests")]
#[test]
fn damage_number_fades_alpha_over_lifetime() {
    let mut cache = FontAtlasCache::new();
    let scene = RuntimeTextScene {
        settings: settings(),
        view_projection: Mat4::IDENTITY,
        labels: Vec::new(),
        damage_numbers: vec![damage("hit", "5", Vec3::ZERO)],
    };
    let plan = build_runtime_text_plan(&mut cache, &atlas_request(), &scene).unwrap();
    // age/lifetime = 0.5 -> alpha halved from 1.0.
    let quad = plan.quads.first().unwrap();
    assert!(
        (quad.color.w - 0.5).abs() < 1e-6,
        "alpha faded to {}",
        quad.color.w
    );
}
