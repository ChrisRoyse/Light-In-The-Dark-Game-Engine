use super::*;

// A day of 480 ticks: dawn at 120 (06:00), dusk at 360 (18:00). Start at mid-day.
fn cycle() -> DayNightCycle {
    DayNightCycle::new(480, 120, 360, 240).unwrap()
}

#[test]
fn day_and_night_classification() {
    let mut c = cycle();
    assert!(c.is_day()); // 240 is mid-day
    c.time_of_day_ticks = 60; // pre-dawn
    assert!(c.is_night());
    c.time_of_day_ticks = 120; // exactly dawn -> day
    assert!(c.is_day());
    c.time_of_day_ticks = 360; // exactly dusk -> night
    assert!(c.is_night());
    c.time_of_day_ticks = 479; // late night
    assert!(c.is_night());
}

#[test]
fn advance_wraps_and_counts_days() {
    let mut c = cycle(); // start 240
    let days = c.advance(240); // -> 480 -> wraps to 0, 1 day crossed
    assert_eq!(days, 1);
    assert_eq!(c.time_of_day_ticks, 0);
    let days = c.advance(480 * 3 + 10); // 3 full days + 10
    assert_eq!(days, 3);
    assert_eq!(c.time_of_day_ticks, 10);
}

#[test]
fn phase_permille_is_normalized() {
    let mut c = cycle();
    c.time_of_day_ticks = 0;
    assert_eq!(c.phase_permille(), 0);
    c.time_of_day_ticks = 240;
    assert_eq!(c.phase_permille(), 500);
}

#[test]
fn zero_day_length_rejected() {
    assert!(DayNightCycle::new(0, 1, 2, 0).is_err());
}

#[test]
fn dawn_dusk_ordering_enforced() {
    assert!(DayNightCycle::new(480, 360, 120, 0).is_err()); // dawn >= dusk
    assert!(DayNightCycle::new(480, 120, 600, 0).is_err()); // dusk > day_length
}

#[test]
fn start_beyond_day_rejected() {
    assert!(DayNightCycle::new(480, 120, 360, 480).is_err());
}

#[test]
fn weather_add_toggle_intensity() {
    let mut w = WeatherSystem::new();
    w.add_effect("storm", WeatherKind::Rain, "north", 40)
        .unwrap();
    assert!(!w.get("storm").unwrap().active);
    assert!(w.active_effects().is_empty());
    w.set_active("storm", true).unwrap();
    w.set_intensity("storm", 90).unwrap();
    assert_eq!(w.get("storm").unwrap().intensity_pct, 90);
    assert_eq!(w.active_effects().len(), 1);
}

#[test]
fn weather_unknown_id_errors() {
    let mut w = WeatherSystem::new();
    assert!(w.set_active("nope", true).is_err());
    assert!(w.set_intensity("nope", 10).is_err());
    assert!(w.remove("nope").is_err());
}

#[test]
fn weather_rejects_bad_intensity_and_dup_and_empty() {
    let mut w = WeatherSystem::new();
    assert!(w.add_effect("x", WeatherKind::Fog, "r", 101).is_err());
    assert!(w.add_effect("", WeatherKind::Fog, "r", 10).is_err());
    w.add_effect("x", WeatherKind::Fog, "r", 10).unwrap();
    assert!(w.add_effect("x", WeatherKind::Fog, "r", 10).is_err());
    assert!(w.set_intensity("x", 200).is_err());
}

#[test]
fn weather_remove_works() {
    let mut w = WeatherSystem::new();
    w.add_effect("x", WeatherKind::Snow, "r", 10).unwrap();
    w.remove("x").unwrap();
    assert!(w.get("x").is_none());
}

#[test]
fn environment_fingerprint_is_deterministic_and_sensitive() {
    let a = Environment::new(cycle());
    let b = Environment::new(cycle());
    assert_eq!(
        a.state_fingerprint().unwrap(),
        b.state_fingerprint().unwrap()
    );
    let mut c = Environment::new(cycle());
    c.weather
        .add_effect("rain", WeatherKind::Rain, "r", 50)
        .unwrap();
    assert_ne!(
        a.state_fingerprint().unwrap(),
        c.state_fingerprint().unwrap()
    );
}
