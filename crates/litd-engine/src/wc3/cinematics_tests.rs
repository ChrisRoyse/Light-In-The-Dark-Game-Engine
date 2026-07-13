//! Unit tests for #845 cinematics.

use super::*;
use crate::{math::FixedVec3, sim::SimBodyId};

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
        voice_cue: None,
    });
    s.add_camera_keyframe(CameraKeyframe {
        time_ms: 0,
        position: FixedVec3::from_i32s(0, 0, 100),
        target: FixedVec3::ZERO,
        fov_milli: 70000,
    });
    s.add_camera_keyframe(CameraKeyframe {
        time_ms: 2000,
        position: FixedVec3::from_i32s(100, 0, 100),
        target: FixedVec3::from_i32s(100, 0, 0),
        fov_milli: 90000,
    });
    s
}

#[test]
fn duration_spans_all_tracks() {
    let s = sample_script();
    // Subtitle ends at 6000, the latest.
    assert_eq!(s.duration_ms(), 6000);
    s.validate().unwrap();
}

#[test]
fn invalid_scripts_fail_loud() {
    let mut s = CinematicScript::new();
    s.add_subtitle(Subtitle {
        start_ms: 0,
        duration_ms: 0,
        text: "x".to_string(),
        voice_cue: None,
    });
    assert_eq!(
        s.validate().unwrap_err().code(),
        "LITD-WC3-CINEMATIC-INVALID"
    );

    let mut c = CinematicScript::new();
    c.add_camera_keyframe(CameraKeyframe {
        time_ms: 2000,
        position: FixedVec3::ZERO,
        target: FixedVec3::ZERO,
        fov_milli: 70000,
    });
    c.add_camera_keyframe(CameraKeyframe {
        time_ms: 1000, // goes backwards
        position: FixedVec3::ZERO,
        target: FixedVec3::ZERO,
        fov_milli: 70000,
    });
    assert_eq!(
        c.validate().unwrap_err().code(),
        "LITD-WC3-CINEMATIC-INVALID"
    );
}

#[test]
fn voice_cue_fires_once_when_crossed() {
    let mut rt = CinematicRuntime::play(sample_script()).unwrap();
    assert!(rt.letterbox_active());
    assert!(rt.advance_ms(500).is_empty()); // before transmission
    let cues = rt.advance_ms(600); // crosses 1000ms transmission start
    assert_eq!(cues, vec!["uther_line_01".to_string()]);
    // Not fired again on subsequent advances.
    assert!(rt.advance_ms(500).is_empty());
    assert_eq!(rt.fired_voice_cue_count(), 1);
}

#[test]
fn active_transmission_and_subtitle_windows() {
    let mut rt = CinematicRuntime::play(sample_script()).unwrap();
    rt.advance_ms(1500); // inside transmission [1000,4000)
    assert_eq!(rt.active_transmissions().len(), 1);
    assert!(rt.active_subtitles().is_empty());
    rt.advance_ms(3000); // now at 4500, inside subtitle [4000,6000)
    assert!(rt.active_transmissions().is_empty());
    assert_eq!(rt.active_subtitles().len(), 1);
}

#[test]
fn fade_color_interpolates() {
    let mut rt = CinematicRuntime::play(sample_script()).unwrap();
    rt.advance_ms(500); // halfway through the [0,1000) alpha 255->0 fade
    let rgba = rt.current_filter_rgba().unwrap();
    assert_eq!(&rgba[0..3], &[0, 0, 0]);
    assert!((120..=135).contains(&rgba[3]), "alpha {} not ~127", rgba[3]);
}

#[test]
fn camera_pose_interpolates_between_keyframes() {
    let mut rt = CinematicRuntime::play(sample_script()).unwrap();
    rt.advance_ms(1000); // halfway between kf@0 and kf@2000
    let pose = rt.camera_pose().unwrap();
    // x interpolates 0 -> 100 => ~50.
    assert!(
        (pose.position.x.to_f64() - 50.0).abs() < 0.5,
        "x {}",
        pose.position.x.to_f64()
    );
    // fov interpolates 70000 -> 90000 => ~80000.
    assert!(
        (79000..=81000).contains(&pose.fov_milli),
        "fov {}",
        pose.fov_milli
    );
}

#[test]
fn finishes_at_duration() {
    let mut rt = CinematicRuntime::play(sample_script()).unwrap();
    assert!(!rt.is_finished());
    rt.advance_ms(6000);
    assert!(rt.is_finished());
}
