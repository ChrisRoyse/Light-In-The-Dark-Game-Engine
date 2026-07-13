//! Full State Verification for #845 -- WC3 cinematics (letterbox, unit
//! transmissions, cine-filter fades, subtitles, voice hooks, camera sequences).
//! Headless (T2): plays a real `CinematicScript` through `CinematicRuntime` on a
//! presentation clock, writes a readback report, reads it back, and proves the
//! letterbox flag, voice-cue-fires-once hook, subtitle/transmission windows, fade
//! interpolation, and keyframed camera interpolation, plus 3 edge cases (invalid
//! subtitle, non-monotonic camera, zero-duration transmission).

use std::fs;

use litd_engine::{
    fsv_artifacts::begin_issue_run,
    math::FixedVec3,
    sim::SimBodyId,
    wc3::{
        CameraKeyframe, CinematicRuntime, CinematicScript, FilterFade, PlayerId, Subtitle,
        Transmission,
    },
};

fn sample_script() -> CinematicScript {
    let mut s = CinematicScript::new().with_letterbox(500);
    s.add_fade(FilterFade {
        start_ms: 0,
        duration_ms: 1000,
        from_rgba: [0, 0, 0, 255],
        to_rgba: [0, 0, 0, 0],
    });
    s.add_transmission(Transmission {
        start_ms: 1000,
        duration_ms: 3000,
        player: PlayerId::new(0).unwrap(),
        unit: Some(SimBodyId::from_raw(1)),
        speaker_name: "Uther".to_string(),
        message: "For the Light!".to_string(),
        voice_cue: Some("uther_line_01".to_string()),
    });
    s.add_subtitle(Subtitle {
        start_ms: 4000,
        duration_ms: 2000,
        text: "The siege begins.".to_string(),
        voice_cue: Some("narration_01".to_string()),
    });
    s.add_camera_keyframe(CameraKeyframe {
        time_ms: 0,
        position: FixedVec3::from_i32s(0, 0, 100),
        target: FixedVec3::ZERO,
        fov_milli: 70_000,
    });
    s.add_camera_keyframe(CameraKeyframe {
        time_ms: 2000,
        position: FixedVec3::from_i32s(100, 0, 100),
        target: FixedVec3::from_i32s(100, 0, 0),
        fov_milli: 90_000,
    });
    s
}

fn invalid_code<F: FnOnce() -> Result<CinematicRuntime, litd_engine::wc3::Wc3Error>>(
    f: F,
) -> String {
    f().map(|_| "UNEXPECTED_OK".to_string())
        .unwrap_or_else(|e| e.code().to_string())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue845_wc3_cinematics")?;
    let report_path = run.run_dir().join("wc3-cinematics-fsv.txt");

    let mut rt = CinematicRuntime::play(sample_script())?;
    let duration = rt.duration_ms_playing();
    let letterbox = rt.letterbox_active();

    // t=500: mid-fade (alpha ~127), no transmission yet.
    let cues_0_500 = rt.advance_ms(500);
    let fade_alpha_500 = rt.current_filter_rgba().map(|c| c[3]).unwrap_or(0);
    // t=1000: camera has interpolated halfway between kf@0 and kf@2000 (x ~50,
    // fov ~80000). Sample the pose exactly at the midpoint.
    let cues_500_1000 = rt.advance_ms(500);
    let pose = rt.camera_pose().unwrap();
    let cam_x = pose.position.x.to_f64();
    // t=1100: crosses the transmission start -> its voice cue fires exactly once.
    let cues_1000_1100 = rt.advance_ms(100);
    let transmissions_active = rt.active_transmissions().len();
    // t=4100: subtitle window active, its voice cue fires.
    let cues_1100_4100 = rt.advance_ms(3000);
    let subtitles_active = rt.active_subtitles().len();
    // Finish.
    let cues_tail = rt.advance_ms(2000);
    let finished = rt.is_finished();

    // Edge cases: three malformed scripts must fail loud at play().
    let bad_subtitle = invalid_code(|| {
        let mut s = CinematicScript::new();
        s.add_subtitle(Subtitle {
            start_ms: 0,
            duration_ms: 0,
            text: "x".to_string(),
            voice_cue: None,
        });
        CinematicRuntime::play(s)
    });
    let bad_camera = invalid_code(|| {
        let mut s = CinematicScript::new();
        s.add_camera_keyframe(CameraKeyframe {
            time_ms: 2000,
            position: FixedVec3::ZERO,
            target: FixedVec3::ZERO,
            fov_milli: 70_000,
        });
        s.add_camera_keyframe(CameraKeyframe {
            time_ms: 1000,
            position: FixedVec3::ZERO,
            target: FixedVec3::ZERO,
            fov_milli: 70_000,
        });
        CinematicRuntime::play(s)
    });
    let bad_transmission = invalid_code(|| {
        let mut s = CinematicScript::new();
        s.add_transmission(Transmission {
            start_ms: 0,
            duration_ms: 0,
            player: PlayerId::new(0).unwrap(),
            unit: None,
            speaker_name: "A".to_string(),
            message: "B".to_string(),
            voice_cue: None,
        });
        CinematicRuntime::play(s)
    });

    let all_cues: Vec<String> = cues_0_500
        .into_iter()
        .chain(cues_500_1000)
        .chain(cues_1000_1100)
        .chain(cues_1100_4100)
        .chain(cues_tail)
        .collect();

    let report = format!(
        "duration_ms={}\n\
         letterbox_active={}\n\
         fade_alpha_at_500={}\n\
         transmissions_active_at_1100={}\n\
         camera_x_at_1000={:.2}\n\
         camera_fov_at_1000={}\n\
         subtitles_active_at_4100={}\n\
         total_voice_cues={}\n\
         cue_sequence={}\n\
         finished={}\n\
         bad_subtitle_code={}\n\
         bad_camera_code={}\n\
         bad_transmission_code={}\n",
        duration,
        letterbox,
        fade_alpha_500,
        transmissions_active,
        cam_x,
        pose.fov_milli,
        subtitles_active,
        rt.fired_voice_cue_count(),
        all_cues.join(","),
        finished,
        bad_subtitle,
        bad_camera,
        bad_transmission,
    );
    fs::write(&report_path, &report)?;
    let persisted = fs::read_to_string(&report_path)?;
    if persisted != report {
        return Err("wc3 cinematics FSV report changed after physical write".into());
    }
    println!("{persisted}");

    for expected in [
        "duration_ms=6000",
        "letterbox_active=true",
        "transmissions_active_at_1100=1",
        "subtitles_active_at_4100=1",
        "total_voice_cues=2",
        "cue_sequence=uther_line_01,narration_01",
        "finished=true",
        "bad_subtitle_code=LITD-WC3-CINEMATIC-INVALID",
        "bad_camera_code=LITD-WC3-CINEMATIC-INVALID",
        "bad_transmission_code=LITD-WC3-CINEMATIC-INVALID",
    ] {
        if !persisted.lines().any(|l| l.trim() == expected) {
            return Err(format!("wc3 cinematics FSV readback missing {expected:?}").into());
        }
    }
    // Numeric bands for the interpolated values.
    let alpha_ok = (120..=135).contains(&fade_alpha_500);
    let cam_ok = (cam_x - 50.0).abs() < 0.5;
    let fov_ok = (79_000..=81_000).contains(&pose.fov_milli);
    if !(alpha_ok && cam_ok && fov_ok) {
        return Err(format!(
            "interpolation out of band: alpha={fade_alpha_500} cam_x={cam_x} fov={}",
            pose.fov_milli
        )
        .into());
    }
    println!(
        "issue845 wc3 cinematics FSV wrote {}",
        report_path.display()
    );
    Ok(())
}
