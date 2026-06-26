use std::{env, fs, path::PathBuf};

use litd_engine::{
    EngineError,
    ecs::{Entity, Schedule, World},
    math::Vec3,
};

#[derive(Debug)]
struct Position(Vec3);

#[derive(Debug)]
struct Velocity(Vec3);

#[derive(Debug)]
struct Health(i32);

struct Damage {
    target: Entity,
    amount: i32,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let path = env::var("LITD_ECS_FSV_STATS")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("tmp/issue1082-ecs-fsv.txt"));

    let mut world = World::default();
    let unit = world.spawn((
        Position(Vec3::new(1.0, 2.0, 3.0)),
        Velocity(Vec3::new(0.5, 0.0, 1.5)),
        Health(10),
    ))?;
    let _marker = world.spawn((Position(Vec3::new(-2.0, 0.0, 1.0)),))?;
    let stale = world.spawn((Position(Vec3::ZERO),))?;
    world.despawn(stale)?;

    let baseline_tick = world.current_tick();
    world.send_event(Damage {
        target: unit,
        amount: 3,
    });

    let mut schedule = Schedule::default();
    schedule.add_system("parallel-move", |world| {
        world.for_each2_mut_parallel::<Position, Velocity, _>(|_, position, velocity| {
            position.0 += velocity.0;
        })?;
        Ok(())
    });
    schedule.add_system("damage-events", |world| {
        for event in world.drain_events::<Damage>() {
            world.get_mut::<Health>(event.target)?.0 -= event.amount;
        }
        Ok(())
    });
    let report = schedule.run(&mut world)?;

    let moved = world.get::<Position>(unit)?.0;
    let health = world.get::<Health>(unit)?.0;
    let stale_code = match world.get::<Position>(stale) {
        Err(err @ EngineError::EcsEntityNotAlive { .. }) => err.code(),
        other => panic!("expected EcsEntityNotAlive, got {other:?}"),
    };

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(
        &path,
        format!(
            "entity_count={}\n\
             archetype_count={}\n\
             schedule_systems={}\n\
             schedule_system_runs={}\n\
             moved_position={:.3},{:.3},{:.3}\n\
             health_after_damage={}\n\
             position_changed_since_baseline={}\n\
             velocity_changed_since_baseline={}\n\
             damage_events_after_drain={}\n\
             stale_entity_error_code={}\n",
            world.len(),
            world.archetype_count(),
            report.system_count,
            report.system_runs,
            moved.x,
            moved.y,
            moved.z,
            health,
            world.component_changed_since::<Position>(unit, baseline_tick)?,
            world.component_changed_since::<Velocity>(unit, baseline_tick)?,
            world.pending_event_count::<Damage>(),
            stale_code,
        ),
    )?;
    println!("wrote ECS FSV stats to {}", path.display());
    Ok(())
}
