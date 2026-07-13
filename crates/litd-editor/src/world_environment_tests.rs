use super::*;

fn default_env() -> WorldEnvironment {
    WorldEnvironment::default()
}

#[test]
fn default_environment_validates() {
    default_env().validate().expect("default env valid");
}

#[test]
fn noon_is_brighter_than_midnight() {
    let lighting = WorldLighting::default();
    let noon = lighting.sample(12.0).expect("sample noon");
    let midnight = lighting.sample(0.0).expect("sample midnight");
    assert!(
        noon.sun_intensity > midnight.sun_intensity,
        "noon sun {} should exceed midnight sun {}",
        noon.sun_intensity,
        midnight.sun_intensity
    );
    assert!(noon.ambient_intensity > midnight.ambient_intensity);
}

#[test]
fn sample_interpolates_between_keyframes() {
    let lighting = WorldLighting::default();
    // Hour 9 is halfway between the 06:00 (0.55) and 12:00 (1.00) keyframes.
    let mid = lighting.sample(9.0).expect("sample 9");
    assert!(
        (mid.sun_intensity - 0.775).abs() < 1e-4,
        "expected ~0.775 got {}",
        mid.sun_intensity
    );
}

#[test]
fn sample_wraps_around_midnight() {
    let lighting = WorldLighting::default();
    // 21:00 is halfway between 18:00 (0.50) and the wrapped 00:00 (0.05).
    let late = lighting.sample(21.0).expect("sample 21");
    assert!(
        (late.sun_intensity - 0.275).abs() < 1e-4,
        "expected ~0.275 got {}",
        late.sun_intensity
    );
}

#[test]
fn sample_hour_out_of_range_wraps() {
    let lighting = WorldLighting::default();
    let a = lighting.sample(30.0).expect("sample 30");
    let b = lighting.sample(6.0).expect("sample 6");
    assert_eq!(a.sun_intensity, b.sun_intensity);
}

#[test]
fn single_keyframe_is_constant() {
    let lighting = WorldLighting {
        time_of_day_hours: 8.0,
        day_night_cycle_enabled: false,
        cycle_duration_seconds: 300.0,
        keyframes: vec![LightingKeyframe {
            hour: 8.0,
            sun_color: [0.5, 0.5, 0.5],
            sun_intensity: 0.7,
            ambient_color: [0.2, 0.2, 0.2],
            ambient_intensity: 0.3,
        }],
    };
    assert_eq!(lighting.sample(2.0).unwrap().sun_intensity, 0.7);
    assert_eq!(lighting.sample(20.0).unwrap().sun_intensity, 0.7);
}

#[test]
fn rejects_time_of_day_out_of_range() {
    let mut lighting = WorldLighting::default();
    lighting.time_of_day_hours = 24.0;
    assert!(lighting.validate().is_err());
    lighting.time_of_day_hours = -1.0;
    assert!(lighting.validate().is_err());
}

#[test]
fn rejects_empty_and_unordered_keyframes() {
    let mut lighting = WorldLighting::default();
    lighting.keyframes.clear();
    assert!(lighting.validate().is_err());

    let mut unordered = WorldLighting::default();
    unordered.keyframes.reverse();
    assert!(unordered.validate().is_err());
}

#[test]
fn rejects_zero_cycle_duration() {
    let mut lighting = WorldLighting::default();
    lighting.cycle_duration_seconds = 0.0;
    assert!(lighting.validate().is_err());
}

#[test]
fn weather_validation() {
    let mut weather = WorldWeather {
        kind: WeatherKind::Rain,
        intensity: 0.8,
        wind_direction_degrees: 45.0,
        wind_speed: 12.0,
    };
    weather.validate().expect("rain valid");

    weather.intensity = 1.5;
    assert!(weather.validate().is_err());

    let contradictory = WorldWeather {
        kind: WeatherKind::Clear,
        intensity: 0.4,
        wind_direction_degrees: 0.0,
        wind_speed: 0.0,
    };
    assert!(contradictory.validate().is_err());

    let bad_wind = WorldWeather {
        kind: WeatherKind::Snow,
        intensity: 0.5,
        wind_direction_degrees: 360.0,
        wind_speed: 5.0,
    };
    assert!(bad_wind.validate().is_err());
}

#[test]
fn fog_validation_and_visibility() {
    let fog = WorldFog {
        enabled: true,
        color: [0.5, 0.5, 0.6],
        density: 0.4,
        start_distance: 10.0,
        end_distance: 180.0,
    };
    fog.validate().expect("fog valid");
    assert_eq!(fog.visibility_distance(), 180.0);

    let inverted = WorldFog {
        end_distance: 5.0,
        start_distance: 20.0,
        ..fog.clone()
    };
    assert!(inverted.validate().is_err());

    let bad_color = WorldFog {
        color: [1.5, 0.0, 0.0],
        ..fog
    };
    assert!(bad_color.validate().is_err());
}
