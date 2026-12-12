use chrono::NaiveDate;
use clock_core::animation::AnimationConfig;
use clock_core::config::{Color, Config, LastLiveState, LiveStateWriter, Preset, ScheduleRule};
use clock_core::fault::{FaultTracker, TimeSource};
use clock_core::profiles;
use clock_core::schedule::{scheduled_rule, Controller};
use clock_core::time::{mountain_from_utc, mountain_rule_occurrences, next_mountain_boundary};
use std::time::Duration;

fn color(r: u8, g: u8, b: u8) -> AnimationConfig {
    AnimationConfig::solid(Color::new(r, g, b))
}
fn config() -> Config {
    let mut config = profiles::bedroom();
    config.calibration_confirmed = true;
    config.calibrated_ceiling = 100;
    config.presets = vec![
        Preset {
            name: "Day".into(),
            brightness: 50,
            animation: color(255, 255, 255),
        },
        Preset {
            name: "Night".into(),
            brightness: 2,
            animation: color(255, 0, 0),
        },
    ];
    config
}
fn rule(minute: u16, preset: &str) -> ScheduleRule {
    ScheduleRule {
        start_minute: minute,
        preset: preset.into(),
    }
}
fn utc(y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
    NaiveDate::from_ymd_opt(y, m, d)
        .unwrap()
        .and_hms_opt(h, min, 0)
        .unwrap()
        .and_utc()
        .timestamp()
}
fn mst(y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
    utc(y, m, d, h, min) + 7 * 3600
}
fn active(controller: &Controller) -> Option<&str> {
    controller
        .selection
        .as_ref()
        .unwrap()
        .active_preset
        .as_deref()
}

#[test]
fn schedule_wrap_and_duplicate_or_unknown_rules() {
    let rules = [rule(7 * 60, "Day"), rule(22 * 60, "Night")];
    assert_eq!(scheduled_rule(&rules, 0).unwrap().preset, "Night");
    assert_eq!(scheduled_rule(&rules, 419).unwrap().preset, "Night");
    assert_eq!(scheduled_rule(&rules, 420).unwrap().preset, "Day");
    assert!(scheduled_rule(&rules, 1440).is_none());
    assert!(scheduled_rule(&[], 0).is_none());
    let mut config = config();
    config.schedule = vec![rule(420, "Day"), rule(420, "Night")];
    assert!(config.validate().is_err());
    config.schedule = vec![rule(30, "missing")];
    assert!(config.validate().is_err());
    config.schedule.clear();
    config.default_preset = Some("missing".into());
    assert!(config.validate().is_err());
}

#[test]
fn spring_gap_applies_latest_skipped_rule_at_first_valid_instant() {
    let date = NaiveDate::from_ymd_opt(2026, 3, 8).unwrap();
    let transition = utc(2026, 3, 8, 9, 0);
    for minute in 120..180 {
        assert_eq!(
            mountain_rule_occurrences(date, minute).unwrap(),
            vec![transition]
        );
    }
    let before = mountain_from_utc(transition - 1).unwrap();
    let after = mountain_from_utc(transition).unwrap();
    assert_eq!(
        (
            before.hour,
            before.minute,
            before.second,
            before.utc_offset_seconds
        ),
        (1, 59, 59, -25200)
    );
    assert_eq!(
        (
            after.hour,
            after.minute,
            after.second,
            after.utc_offset_seconds
        ),
        (3, 0, 0, -21600)
    );
    let mut config = config();
    config.schedule = vec![
        rule(60, "Night"),
        rule(135, "Night"),
        rule(165, "Day"),
        rule(210, "Night"),
    ];
    assert_eq!(
        next_mountain_boundary(&config.schedule, transition - 60),
        Some(transition)
    );
    let mut controller = Controller::new(config, None).unwrap();
    controller.update(Some(transition - 60)).unwrap();
    controller.select_preset("Day").unwrap();
    assert_eq!(controller.override_boundary(), Some(transition));
    controller.update(Some(transition)).unwrap();
    assert_eq!(active(&controller), Some("Day"));
    assert_eq!(controller.override_boundary(), None);
}

#[test]
fn fall_repeated_hour_has_two_real_boundaries_and_wall_selection() {
    let date = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
    let first = utc(2026, 11, 1, 7, 30);
    let second = utc(2026, 11, 1, 8, 30);
    assert_eq!(
        mountain_rule_occurrences(date, 90).unwrap(),
        vec![first, second]
    );
    assert_eq!(mountain_from_utc(first).unwrap().utc_offset_seconds, -21600);
    assert_eq!(
        mountain_from_utc(second).unwrap().utc_offset_seconds,
        -25200
    );
    let mut config = config();
    config.schedule = vec![rule(90, "Day"), rule(120, "Night")];
    let mut controller = Controller::new(config, None).unwrap();
    controller.update(Some(first - 60)).unwrap();
    controller.select_preset("Day").unwrap();
    assert_eq!(controller.override_boundary(), Some(first));
    controller.update(Some(first)).unwrap();
    assert_eq!(active(&controller), Some("Day"));
    controller.select_preset("Night").unwrap();
    assert_eq!(controller.override_boundary(), Some(second));
    controller.update(Some(second)).unwrap();
    assert_eq!(active(&controller), Some("Day"));
    controller.update(Some(utc(2026, 11, 1, 8, 0))).unwrap();
    assert_eq!(active(&controller), Some("Night"));
}

#[test]
fn scheduled_override_expiry_resume_reboot_and_clock_corrections() {
    let mut config = config();
    config.schedule = vec![rule(420, "Day"), rule(600, "Day"), rule(1320, "Night")];
    let morning = mst(2026, 1, 15, 8, 0);
    let boundary = utc(2026, 1, 15, 17, 0);
    let persisted = Some(LastLiveState::Preset {
        preset: "Night".into(),
    });
    let mut c = Controller::new(config.clone(), persisted.clone()).unwrap();
    assert!(c.selection.is_none());
    c.update(None).unwrap();
    assert!(c.selection.is_none());
    c.update(Some(morning)).unwrap();
    assert_eq!(active(&c), Some("Day"));
    c.select_preset("Day").unwrap();
    assert_eq!(c.override_boundary(), Some(boundary));
    c.update(Some(boundary)).unwrap();
    assert!(c.override_boundary().is_none());
    c.select_preset("Night").unwrap();
    c.resume().unwrap();
    assert_eq!(active(&c), Some("Day"));
    c.select_preset("Night").unwrap();
    let mut reboot = Controller::new(config, persisted).unwrap();
    reboot.update(Some(boundary)).unwrap();
    assert_eq!(active(&reboot), Some("Day"));
    c.update(Some(boundary - 4 * 3600)).unwrap();
    assert_eq!(active(&c), Some("Night"));
    assert_eq!(c.override_boundary(), Some(utc(2026, 1, 15, 14, 0)));
    c.update(Some(boundary + 3600)).unwrap();
    assert_eq!(active(&c), Some("Day"));
    assert!(c.override_boundary().is_none());
}

#[test]
fn zero_rule_restore_fallback_adhoc_save_import_and_deleted_preset() {
    let mut cfg = config();
    cfg.default_preset = Some("Day".into());
    let when = utc(2026, 1, 15, 20, 0);
    let mut c = Controller::new(
        cfg.clone(),
        Some(LastLiveState::Preset {
            preset: "Night".into(),
        }),
    )
    .unwrap();
    c.update(None).unwrap();
    assert!(c.selection.is_none());
    assert!(c.select_preset("Night").is_err());
    c.update(Some(when)).unwrap();
    assert_eq!(active(&c), Some("Night"));
    c.set_ad_hoc(4, color(0, 255, 0)).unwrap();
    assert_eq!(active(&c), None);
    let saved_state = c.last_live_state.clone();
    let mut reboot = Controller::new(cfg.clone(), saved_state).unwrap();
    reboot.update(Some(when)).unwrap();
    assert_eq!(active(&reboot), None);
    assert_eq!(reboot.selection.as_ref().unwrap().brightness, 4);
    reboot.save_to_preset("Custom", false).unwrap();
    assert_eq!(active(&reboot), Some("Custom"));
    reboot.set_ad_hoc(5, color(0, 0, 255)).unwrap();
    reboot.save_to_preset("custom", true).unwrap();
    assert_eq!(active(&reboot), Some("Custom"));
    assert_eq!(reboot.config().preset("custom").unwrap().brightness, 5);
    cfg.delete_preset("Night").unwrap();
    for last in [
        None,
        Some(LastLiveState::Preset {
            preset: "Night".into(),
        }),
        Some(LastLiveState::AdHoc {
            preset: None,
            brightness: 0,
            animation: color(255, 0, 0),
        }),
    ] {
        let mut controller = Controller::new(cfg.clone(), last).unwrap();
        controller.update(Some(when)).unwrap();
        assert_eq!(active(&controller), Some("Day"));
    }
    cfg.default_preset = None;
    let mut fallback = Controller::new(cfg.clone(), None).unwrap();
    fallback.update(Some(when)).unwrap();
    assert_eq!(active(&fallback), None);
    assert_eq!(
        fallback.selection.as_ref().unwrap().brightness,
        cfg.default_brightness
    );
}

#[test]
fn scheduled_save_preserves_boundary_and_rename_references() {
    let mut config = config();
    config.schedule = vec![rule(420, "Day"), rule(1320, "Night")];
    config.default_preset = Some("Night".into());
    let saved = Some(LastLiveState::Preset {
        preset: "Night".into(),
    });
    let mut c = Controller::new(config, saved).unwrap();
    c.update(Some(utc(2026, 1, 15, 15, 0))).unwrap();
    c.set_ad_hoc(3, color(0, 0, 255)).unwrap();
    let boundary = c.override_boundary();
    c.save_to_preset("Night", true).unwrap();
    assert_eq!(c.override_boundary(), boundary);
    c.rename_preset("Night", "Blue").unwrap();
    assert_eq!(active(&c), Some("Blue"));
    assert_eq!(
        c.last_live_state,
        Some(LastLiveState::Preset {
            preset: "Blue".into()
        })
    );
    assert_eq!(c.config().default_preset.as_deref(), Some("Blue"));
    assert_eq!(c.config().schedule[1].preset, "Blue");
    c.update(boundary).unwrap();
    assert_eq!(active(&c), Some("Blue"));
    assert!(c.override_boundary().is_none());
}

#[test]
fn debounced_writes_skip_noops_and_retry_failures() {
    let a = LastLiveState::Preset { preset: "A".into() };
    let b = LastLiveState::Preset { preset: "B".into() };
    let mut writer = LiveStateWriter::new(Some(a.clone()), Duration::from_secs(3));
    writer.update(a.clone(), Duration::from_secs(0));
    assert!(writer.due(Duration::from_secs(99)).is_none());
    writer.update(b.clone(), Duration::from_secs(100));
    writer.update(b.clone(), Duration::from_secs(102));
    assert!(writer.due(Duration::from_secs(102)).is_none());
    assert_eq!(writer.due(Duration::from_secs(103)), Some(&b));
    assert_eq!(writer.due(Duration::from_secs(104)), Some(&b));
    writer.mark_written(&b);
    assert!(writer.due(Duration::from_secs(105)).is_none());
    writer.update(a, Duration::from_secs(106));
    writer.update(b, Duration::from_secs(107));
    assert!(writer.due(Duration::from_secs(200)).is_none());
}

#[test]
fn journal_sync_preserves_pending_edits_and_matches_persisted_state() {
    let old = LastLiveState::Preset {
        preset: "Old".into(),
    };
    let renamed = LastLiveState::Preset {
        preset: "New".into(),
    };
    let adhoc = LastLiveState::AdHoc {
        preset: None,
        brightness: 20,
        animation: config().default_animation,
    };
    let mut writer = LiveStateWriter::new(Some(old.clone()), Duration::from_secs(3));
    writer.update(adhoc.clone(), Duration::from_secs(1));
    writer.sync_written(Some(renamed.clone()));
    assert_eq!(writer.due(Duration::from_secs(4)), Some(&adhoc));
    writer.update(renamed.clone(), Duration::from_secs(5));
    assert!(writer.due(Duration::from_secs(20)).is_none());
    writer.update(adhoc.clone(), Duration::from_secs(21));
    writer.update(renamed.clone(), Duration::from_secs(22));
    writer.mark_written(&adhoc);
    assert_eq!(writer.due(Duration::from_secs(25)), Some(&renamed));
    writer.update(old, Duration::from_secs(26));
    writer.update(renamed.clone(), Duration::from_secs(27));
    writer.sync_written(Some(renamed));
    assert!(writer.due(Duration::from_secs(30)).is_none());
}

#[test]
fn faults_are_independent_monotonic_and_exact_at_thresholds() {
    let s = Duration::from_secs;
    let mut faults = FaultTracker::new(s(0), false, TimeSource::Unknown, None);
    assert!(!faults.status(s(59)).has_active_fault());
    let status = faults.status(s(60));
    assert!(status.wifi_disconnected && status.untrustworthy_time && !status.stale_ntp);
    faults.update(s(61), true, TimeSource::Unknown);
    assert!(!faults.status(s(61)).wifi_disconnected);
    assert!(faults.status(s(61)).untrustworthy_time);
    faults.update(s(62), true, TimeSource::RetainedRtcHrt);
    assert!(!faults.status(s(62)).has_active_fault());
    assert!(!faults.status(s(10800)).stale_ntp);
    let status = faults.status(s(10801));
    assert!(status.stale_ntp);
    assert_eq!(status.last_ntp_age, None);
    assert!(!status.ntp_succeeded);
    faults.ntp_success(s(10801));
    assert!(!faults.status(s(10801)).has_active_fault());
    faults.update(s(10802), false, TimeSource::RetainedRtcHrt);
    faults.update(s(100), false, TimeSource::RetainedRtcHrt);
    assert!(!faults.status(s(10861)).wifi_disconnected);
    assert!(faults.status(s(10862)).wifi_disconnected);
    assert!(faults.status(s(10862)).ntp_succeeded);
    assert_eq!(faults.status(s(10862)).last_ntp_age, Some(s(61)));
    assert!(!faults.status(s(21601)).stale_ntp);
    assert!(faults.status(s(21602)).stale_ntp);
    faults.update(s(21602), true, TimeSource::RetainedRtcHrt);
    assert!(faults.status(s(21602)).stale_ntp);
    faults.ntp_success(s(21603));
    assert!(!faults.status(s(21603)).has_active_fault());
}

#[test]
fn retained_provenance_and_known_ntp_age() {
    let mut tracker = FaultTracker::new(
        Duration::from_secs(10),
        true,
        TimeSource::RetainedRtcHrt,
        Some(Duration::from_secs(10800)),
    );
    assert!(!tracker.status(Duration::from_secs(10)).stale_ntp);
    assert!(tracker.status(Duration::from_secs(11)).stale_ntp);
    tracker.ntp_success(Duration::from_secs(11));
    assert!(!tracker.status(Duration::from_secs(11)).stale_ntp);
}
