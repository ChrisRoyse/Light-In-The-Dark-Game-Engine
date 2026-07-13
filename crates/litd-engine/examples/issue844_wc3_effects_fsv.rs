//! Full State Verification for #844 -- WC3 special effects (attach models at
//! points / on units). Headless (T2): drives the real `SpecialEffectRuntime`,
//! writes a readback report, reads it back, and proves point/unit attachment,
//! timed-effect auto-expiry on the presentation clock, unit-death cleanup, and 3
//! edge cases (empty model, zero lifetime, destroy-missing).

use std::fs;

use litd_engine::{
    fsv_artifacts::begin_issue_run,
    math::FixedVec3,
    sim::SimBodyId,
    wc3::{EffectAnchor, SpecialEffectRuntime},
};

fn unit(i: u32) -> SimBodyId {
    SimBodyId::from_raw(i)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue844_wc3_effects")?;
    let report_path = run.run_dir().join("wc3-effects-fsv.txt");

    let mut rt = SpecialEffectRuntime::new();
    // A persistent aura on a unit, a persistent ground marker, and two one-shot
    // birth effects with different lifetimes.
    let aura = rt.add_effect_on_unit("Abilities\\holy_aura.mdx", unit(1), "overhead")?;
    let marker = rt.add_effect_at_point("Doodads\\rune.mdx", FixedVec3::from_i32s(10, 0, 10))?;
    rt.set_scale(aura, 1500)?;
    rt.add_timed_effect_at_point("Abilities\\blood.mdx", FixedVec3::from_i32s(5, 0, 5), 800)?;
    rt.add_timed_effect_at_point("Abilities\\spark.mdx", FixedVec3::from_i32s(6, 0, 6), 2000)?;

    let alive_start = rt.alive_count();
    let digest_start = rt.presentation_digest();

    // Advance the presentation clock: the 800ms effect expires by 1000ms, the
    // 2000ms one survives.
    let expired_at_1s = rt.advance_ms(1000);
    let alive_after_1s = rt.alive_count();
    let digest_after_1s = rt.presentation_digest();
    let digest_changed = digest_start != digest_after_1s;

    // Unit 1 dies -> its attached aura is cleaned up.
    let on_unit_before = rt.effects_on_unit(unit(1)).len();
    let cleaned = rt.destroy_effects_on_unit(unit(1));
    let aura_gone = rt.effect(aura).is_none();
    let marker_kept = matches!(
        rt.effect(marker).map(|e| &e.anchor),
        Some(EffectAnchor::Point(_))
    );

    // Edge 1: empty model path fails loud.
    let empty_code = rt
        .add_effect_at_point("   ", FixedVec3::ZERO)
        .map(|_| "UNEXPECTED_OK".to_string())
        .unwrap_or_else(|e| e.code().to_string());
    // Edge 2: zero lifetime timed effect fails loud.
    let zero_life_code = rt
        .add_timed_effect_at_point("m.mdx", FixedVec3::ZERO, 0)
        .map(|_| "UNEXPECTED_OK".to_string())
        .unwrap_or_else(|e| e.code().to_string());
    // Edge 3: destroying an already-destroyed effect fails loud.
    let destroy_missing_code = rt
        .destroy_effect(aura)
        .map(|_| "UNEXPECTED_OK".to_string())
        .unwrap_or_else(|e| e.code().to_string());

    let report = format!(
        "alive_start={}\n\
         expired_at_1s={}\n\
         alive_after_1s={}\n\
         expired_total={}\n\
         aura_scale_milli=1500\n\
         digest_changed={}\n\
         on_unit1_before_death={}\n\
         cleaned_on_death={}\n\
         aura_gone_after_death={}\n\
         marker_point_kept={}\n\
         clock_ms={}\n\
         empty_model_code={}\n\
         zero_lifetime_code={}\n\
         destroy_missing_code={}\n",
        alive_start,
        expired_at_1s,
        alive_after_1s,
        rt.expired_total(),
        digest_changed,
        on_unit_before,
        cleaned,
        aura_gone,
        marker_kept,
        rt.clock_ms(),
        empty_code,
        zero_life_code,
        destroy_missing_code,
    );
    fs::write(&report_path, &report)?;
    let persisted = fs::read_to_string(&report_path)?;
    if persisted != report {
        return Err("wc3 effects FSV report changed after physical write".into());
    }
    println!("{persisted}");

    for expected in [
        "alive_start=4",
        "expired_at_1s=1",
        "alive_after_1s=3",
        "expired_total=1",
        "digest_changed=true",
        "on_unit1_before_death=1",
        "cleaned_on_death=1",
        "aura_gone_after_death=true",
        "marker_point_kept=true",
        "empty_model_code=LITD-WC3-INVALID-CONFIG",
        "zero_lifetime_code=LITD-WC3-INVALID-CONFIG",
        "destroy_missing_code=LITD-WC3-EFFECT-MISSING",
    ] {
        if !persisted.lines().any(|l| l.trim() == expected) {
            return Err(format!("wc3 effects FSV readback missing {expected:?}").into());
        }
    }
    println!("issue844 wc3 effects FSV wrote {}", report_path.display());
    Ok(())
}
