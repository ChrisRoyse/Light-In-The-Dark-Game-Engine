use super::*;

#[test]
fn one_shot_fires_exactly_once_then_stops() {
    let mut set = TimerSet::new();
    set.insert(Timer::start("countdown", TimerMode::OneShot, 10).unwrap())
        .unwrap();
    let fired = set.advance(9);
    assert!(fired.is_empty());
    let fired = set.advance(1);
    assert_eq!(fired.len(), 1);
    assert_eq!(fired[0].fire_count, 1);
    assert!(set.get("countdown").unwrap().expired);
    // Further advances never fire again.
    assert!(set.advance(100).is_empty());
    assert_eq!(set.get("countdown").unwrap().elapsed_periods, 1);
}

#[test]
fn periodic_fires_every_period() {
    let mut set = TimerSet::new();
    set.insert(Timer::start("tick", TimerMode::Periodic, 5).unwrap())
        .unwrap();
    assert!(set.advance(4).is_empty());
    let fired = set.advance(1);
    assert_eq!(fired[0].fire_count, 1);
    let fired = set.advance(5);
    assert_eq!(fired[0].fire_count, 1);
    assert_eq!(set.get("tick").unwrap().elapsed_periods, 2);
}

#[test]
fn periodic_large_advance_resolves_all_crossings() {
    let mut set = TimerSet::new();
    set.insert(Timer::start("rapid", TimerMode::Periodic, 3).unwrap())
        .unwrap();
    // 20 ticks over a period of 3 = 6 full fires (18 ticks), 2 ticks remain.
    let fired = set.advance(20);
    assert_eq!(fired[0].fire_count, 6);
    assert_eq!(set.get("rapid").unwrap().remaining_ticks, 1);
}

#[test]
fn paused_timer_does_not_fire() {
    let mut set = TimerSet::new();
    set.insert(Timer::start("t", TimerMode::Periodic, 2).unwrap())
        .unwrap();
    set.pause("t", true).unwrap();
    assert!(set.advance(100).is_empty());
    set.pause("t", false).unwrap();
    let fired = set.advance(2);
    assert_eq!(fired[0].fire_count, 1);
}

#[test]
fn empty_set_advance_fires_nothing() {
    let mut set = TimerSet::new();
    assert!(set.advance(1_000).is_empty());
    assert_eq!(set.tick, 1_000);
}

#[test]
fn zero_period_rejected() {
    assert!(Timer::start("x", TimerMode::OneShot, 0).is_err());
}

#[test]
fn duplicate_timer_id_rejected() {
    let mut set = TimerSet::new();
    set.insert(Timer::start("t", TimerMode::OneShot, 1).unwrap())
        .unwrap();
    assert!(
        set.insert(Timer::start("t", TimerMode::OneShot, 1).unwrap())
            .is_err()
    );
}

#[test]
fn timer_window_renders_mm_ss() {
    let mut set = TimerSet::new();
    set.insert(Timer::start("boss", TimerMode::OneShot, 90 * 32).unwrap())
        .unwrap();
    let window = TimerWindow {
        id: "w".to_string(),
        timer_id: "boss".to_string(),
        title: "Boss Spawn".to_string(),
    };
    let view = window.render(&set, 32).unwrap();
    assert_eq!(view.remaining_display, "01:30");
    assert!(!view.expired);
}

#[test]
fn timer_window_unknown_timer_errors() {
    let set = TimerSet::new();
    let window = TimerWindow {
        id: "w".to_string(),
        timer_id: "missing".to_string(),
        title: "x".to_string(),
    };
    assert!(window.render(&set, 32).is_err());
}

#[test]
fn timer_window_zero_tps_rejected() {
    let mut set = TimerSet::new();
    set.insert(Timer::start("t", TimerMode::OneShot, 32).unwrap())
        .unwrap();
    let window = TimerWindow {
        id: "w".to_string(),
        timer_id: "t".to_string(),
        title: "x".to_string(),
    };
    assert!(window.render(&set, 0).is_err());
}

#[test]
fn state_fingerprint_is_deterministic() {
    let mut a = TimerSet::new();
    let mut b = TimerSet::new();
    a.insert(Timer::start("t", TimerMode::Periodic, 4).unwrap())
        .unwrap();
    b.insert(Timer::start("t", TimerMode::Periodic, 4).unwrap())
        .unwrap();
    a.advance(6);
    b.advance(6);
    assert_eq!(
        a.state_fingerprint().unwrap(),
        b.state_fingerprint().unwrap()
    );
    b.advance(1);
    assert_ne!(
        a.state_fingerprint().unwrap(),
        b.state_fingerprint().unwrap()
    );
}
