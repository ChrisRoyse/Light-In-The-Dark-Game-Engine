use std::{env, fs, path::PathBuf};

use litd_engine::{
    EngineError,
    math::{Aabb, Vec2, Vec3},
    render::batching::{
        BATCHING_CULLING_WGSL, BatchingSettings, Frustum, HzbOccluder, RenderInstance, ScreenRect,
        build_batch_plan,
    },
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let path = env::var("LITD_BATCHING_FSV_STATS")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("tmp/issue1092-batching-fsv.txt"));

    let (settings, frustum, occluders, instances) = fixture()?;
    let plan = build_batch_plan(settings, &frustum, &occluders, &instances)?;
    let draw_limit_code = match draw_limit_probe()? {
        Err(err @ EngineError::BatchingDrawLimitExceeded { .. }) => err.code(),
        other => panic!("expected BatchingDrawLimitExceeded, got {other:?}"),
    };

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(
        &path,
        format!(
            "input_instances={}\n\
             visible_instances={}\n\
             visible_ids={}\n\
             frustum_culled={}\n\
             frustum_culled_ids={}\n\
             occlusion_culled={}\n\
             occlusion_culled_ids={}\n\
             draw_batches={}\n\
             indirect_commands={}\n\
             first_batch={}|{}|{}\n\
             first_command_instances={}\n\
             wgsl_has_frustum={}\n\
             wgsl_has_hzb={}\n\
             wgsl_has_indirect={}\n\
             draw_limit_code={}\n",
            instances.len(),
            plan.visible_instance_ids.len(),
            join_ids(&plan.visible_instance_ids),
            plan.frustum_culled_ids.len(),
            join_ids(&plan.frustum_culled_ids),
            plan.occlusion_culled_ids.len(),
            join_ids(&plan.occlusion_culled_ids),
            plan.draw_batches.len(),
            plan.indirect_commands.len(),
            plan.draw_batches[0].key.mesh_id,
            plan.draw_batches[0].key.material_id,
            plan.draw_batches[0].instance_ids.len(),
            plan.indirect_commands[0].instance_count,
            BATCHING_CULLING_WGSL.contains("litd_frustum_visible"),
            BATCHING_CULLING_WGSL.contains("litd_hzb_occluded"),
            BATCHING_CULLING_WGSL.contains("IndirectDrawCommand"),
            draw_limit_code,
        ),
    )?;
    println!("wrote batching FSV stats to {}", path.display());
    Ok(())
}

fn draw_limit_probe() -> Result<Result<(), EngineError>, EngineError> {
    let (_, frustum, occluders, instances) = fixture()?;
    let settings = BatchingSettings {
        max_draw_batches: 1,
        ..BatchingSettings::default()
    };
    Ok(build_batch_plan(settings, &frustum, &occluders, &instances).map(|_| ()))
}

fn fixture() -> Result<
    (
        BatchingSettings,
        Frustum,
        Vec<HzbOccluder>,
        Vec<RenderInstance>,
    ),
    EngineError,
> {
    let settings = BatchingSettings::default();
    let frustum = Frustum::orthographic(Aabb::new(
        Vec3::new(-5.0, -5.0, 0.0),
        Vec3::new(5.0, 5.0, 10.0),
    )?)?;
    let occluders = vec![HzbOccluder::new(rect(0.42, 0.42, 0.58, 0.58)?, 0.40)];
    let instances = vec![
        instance(
            1,
            "tree",
            "leaf",
            Vec3::new(-2.0, 0.0, 3.0),
            rect(0.10, 0.10, 0.20, 0.25)?,
            0.35,
            96,
        )?,
        instance(
            2,
            "tree",
            "leaf",
            Vec3::new(-1.0, 0.0, 4.0),
            rect(0.24, 0.10, 0.34, 0.24)?,
            0.37,
            96,
        )?,
        instance(
            3,
            "tree",
            "leaf",
            Vec3::new(12.0, 0.0, 4.0),
            rect(0.50, 0.10, 0.58, 0.20)?,
            0.30,
            96,
        )?,
        instance(
            4,
            "unit",
            "blue",
            Vec3::new(0.0, 0.0, 4.0),
            rect(0.46, 0.46, 0.54, 0.54)?,
            0.82,
            128,
        )?,
        instance(
            5,
            "unit",
            "blue",
            Vec3::new(1.0, 0.0, 4.0),
            rect(0.62, 0.44, 0.70, 0.55)?,
            0.22,
            128,
        )?,
        instance(
            6,
            "unit",
            "blue",
            Vec3::new(2.0, 0.0, 4.0),
            rect(0.72, 0.44, 0.78, 0.55)?,
            0.24,
            128,
        )?,
    ];
    Ok((settings, frustum, occluders, instances))
}

fn instance(
    id: u64,
    mesh_id: &str,
    material_id: &str,
    center: Vec3,
    screen_rect: ScreenRect,
    nearest_depth: f32,
    index_count: u32,
) -> Result<RenderInstance, EngineError> {
    Ok(RenderInstance {
        id,
        mesh_id: mesh_id.to_string(),
        material_id: material_id.to_string(),
        world_bounds: Aabb::from_center_half_extents(center, Vec3::splat(0.4))?,
        screen_rect,
        nearest_depth,
        index_count,
    })
}

fn rect(min_x: f32, min_y: f32, max_x: f32, max_y: f32) -> Result<ScreenRect, EngineError> {
    ScreenRect::new(Vec2::new(min_x, min_y), Vec2::new(max_x, max_y))
}

fn join_ids(ids: &[u64]) -> String {
    ids.iter().map(u64::to_string).collect::<Vec<_>>().join(",")
}
