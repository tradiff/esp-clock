use clock_core::config::{Color, ValidatedConfig};
use clock_core::mapping::{
    Mapping, MappingTest, MappingUpdate, TestCommand, TestMode, TEST_DURATION,
};
use clock_core::{profiles, render::OFF};
use std::sync::Arc;
use std::time::Duration;

fn config() -> Arc<ValidatedConfig> {
    let mut config = profiles::living_room();
    config.calibration_confirmed = true;
    Arc::new(ValidatedConfig::try_new(config).unwrap())
}

fn update(config: &ValidatedConfig) -> MappingUpdate {
    MappingUpdate {
        expected_strip: config.strip.clone(),
        mapping: Mapping {
            digits: config.strip.digits.clone(),
            colon: config.strip.colon.clone(),
        },
    }
}

fn start(config: &ValidatedConfig, owner: &str, mode: TestMode) -> TestCommand {
    TestCommand::Start {
        owner: owner.into(),
        update: Box::new(update(config)),
        group: 1,
        range: Some(0),
        mode,
    }
}

#[test]
fn mapping_updates_preserve_other_settings_and_reject_stale_or_unsafe_candidates() {
    let current = config();
    let mut update = update(&current);
    let range = &mut update.mapping.digits[0].b[0];
    std::mem::swap(&mut range.start, &mut range.end);
    let candidate = update.candidate(&current).unwrap();
    assert_eq!(candidate.calibrated_ceiling, current.calibrated_ceiling);
    assert_eq!(candidate.default_animation, current.default_animation);
    assert_eq!(candidate.strip.data_pin, current.strip.data_pin);
    assert_eq!(candidate.strip.digits[0].b[0].start, 101);
    assert_eq!(candidate.strip.digits[0].b[0].end, 98);
    update.expected_strip.data_pin = 16;
    assert!(update.candidate(&current).is_err());
    update.expected_strip = current.strip.clone();
    update.mapping.digits[0].b.clear();
    assert!(update.candidate(&current).is_err());
    update.mapping.digits[0].b = current.strip.digits[0].a.clone();
    assert!(update.candidate(&current).is_err());
}

#[test]
fn tests_are_calibrated_masked_timed_and_leave_output_off_until_resume() {
    let config = config();
    let mut test = MappingTest::default();
    test.apply(
        start(&config, "browser-a", TestMode::Solid),
        &config,
        Duration::ZERO,
    )
    .unwrap();
    let (_, frame) = test.frame(Duration::ZERO).unwrap();
    for (index, &color) in frame.iter().enumerate() {
        assert_eq!(
            color,
            if (98..=101).contains(&index) {
                Color::new(6, 0, 0)
            } else {
                OFF
            }
        );
    }
    assert!(test
        .apply(
            start(&config, "browser-b", TestMode::Dot),
            &config,
            Duration::ZERO
        )
        .is_err());
    assert!(test
        .apply(
            TestCommand::Stop {
                owner: "browser-b".into()
            },
            &config,
            Duration::ZERO
        )
        .is_err());
    assert!(test
        .apply(
            TestCommand::Resume {
                owner: "browser-b".into()
            },
            &config,
            Duration::ZERO
        )
        .is_err());
    assert!(test
        .frame(TEST_DURATION)
        .unwrap()
        .1
        .iter()
        .all(|c| *c == OFF));
    assert!(test.paused());
    test.apply(
        TestCommand::Resume {
            owner: "browser-b".into(),
        },
        &config,
        TEST_DURATION,
    )
    .unwrap();
    assert!(!test.paused());
    assert!(test.frame(TEST_DURATION).is_none());
}

#[test]
fn dot_honors_direction_and_failed_start_does_not_replace_session() {
    let config = config();
    let mut command = start(&config, "browser-a", TestMode::Dot);
    if let TestCommand::Start { update, .. } = &mut command {
        let range = &mut update.mapping.digits[0].b[0];
        std::mem::swap(&mut range.start, &mut range.end);
    }
    let mut test = MappingTest::default();
    test.apply(command, &config, Duration::ZERO).unwrap();
    let frame = test.frame(Duration::from_millis(300)).unwrap().1;
    assert_eq!(frame.iter().filter(|c| **c != OFF).count(), 1);
    assert_eq!(frame[100], Color::new(6, 0, 0));
    let mut invalid = start(&config, "browser-a", TestMode::Solid);
    if let TestCommand::Start { group, .. } = &mut invalid {
        *group = 30;
    }
    assert!(test
        .apply(invalid, &config, Duration::from_secs(1))
        .is_err());
    assert_eq!(
        test.remaining(Duration::from_secs(1)),
        Duration::from_secs(9)
    );
    test.apply(
        TestCommand::Stop {
            owner: "browser-a".into(),
        },
        &config,
        Duration::from_secs(1),
    )
    .unwrap();
    assert!(test
        .frame(Duration::from_secs(1))
        .unwrap()
        .1
        .iter()
        .all(|c| *c == OFF));
}

#[test]
fn descending_endpoints_drive_dot_order_and_fill_the_same_solid_pixels() {
    let config = config();
    for (mode, elapsed, expected) in [
        (TestMode::Dot, 0, vec![101]),
        (TestMode::Dot, 300, vec![100]),
        (TestMode::Dot, 900, vec![98]),
        (TestMode::Dot, 1200, vec![101]),
        (TestMode::Solid, 0, vec![98, 99, 100, 101]),
    ] {
        let mut command = start(&config, "a", mode);
        if let TestCommand::Start { update, .. } = &mut command {
            let range = &mut update.mapping.digits[0].b[0];
            std::mem::swap(&mut range.start, &mut range.end);
        }
        let mut test = MappingTest::default();
        test.apply(command, &config, Duration::ZERO).unwrap();
        let frame = test.frame(Duration::from_millis(elapsed)).unwrap().1;
        let lit = frame
            .iter()
            .enumerate()
            .filter_map(|(index, color)| (*color != OFF).then_some(index))
            .collect::<Vec<_>>();
        assert_eq!(lit, expected);
    }
}

#[test]
fn whole_segment_colon_bounds_and_command_validation() {
    let config = config();
    let mut test = MappingTest::default();
    let command = TestCommand::Start {
        owner: "a".into(),
        update: Box::new(update(&config)),
        group: 28,
        range: None,
        mode: TestMode::Solid,
    };
    test.apply(command, &config, Duration::ZERO).unwrap();
    assert_eq!(
        test.frame(Duration::ZERO)
            .unwrap()
            .1
            .iter()
            .filter(|c| **c != OFF)
            .count(),
        6
    );
    let lower = TestCommand::Start {
        owner: "a".into(),
        update: Box::new(update(&config)),
        group: 29,
        range: None,
        mode: TestMode::Solid,
    };
    test.apply(lower, &config, Duration::ZERO).unwrap();
    let frame = test.frame(Duration::ZERO).unwrap().1;
    assert!(frame[186..=191].iter().all(|pixel| *pixel != OFF));
    assert!(frame[60..=65].iter().all(|pixel| *pixel == OFF));
    let mut command = start(&config, "a", TestMode::Dot);
    if let TestCommand::Start { range, .. } = &mut command {
        *range = Some(32);
    }
    assert!(test.apply(command, &config, Duration::ZERO).is_err());
    assert!(test
        .apply(start(&config, "", TestMode::Dot), &config, Duration::ZERO)
        .is_err());
    assert!(
        serde_json::from_str::<TestCommand>(r#"{"action":"stop","owner":"a","extra":true}"#)
            .is_err()
    );
}

#[test]
fn request_budget_accepts_large_valid_mappings_with_expected_and_new_ranges() {
    use clock_core::config::{Digit, PixelRange, MAX_JSON_BYTES};
    use clock_core::mapping::MAX_MAPPING_BYTES;

    let mut config = profiles::living_room();
    config.calibration_confirmed = true;
    config.strip.pixel_count = 512;
    let ranges = |group: u16| {
        (group..512)
            .step_by(30)
            .map(|index| PixelRange {
                start: index,
                end: index,
            })
            .collect()
    };
    config.strip.digits = std::array::from_fn(|digit| {
        let group = digit as u16 * 7;
        Digit {
            a: ranges(group),
            b: ranges(group + 1),
            c: ranges(group + 2),
            d: ranges(group + 3),
            e: ranges(group + 4),
            f: ranges(group + 5),
            g: ranges(group + 6),
        }
    });
    config.strip.colon = [ranges(28), ranges(29)];
    assert!(config.export_json().unwrap().len() <= MAX_JSON_BYTES);
    let request = serde_json::json!({
        "action": "start", "owner": "browser-a", "group": 0, "range": null, "mode": "solid",
        "update": {
            "expected_strip": config.strip,
            "mapping": {"digits": config.strip.digits, "colon": config.strip.colon}
        }
    });
    let bytes = serde_json::to_vec(&request).unwrap();
    assert!(bytes.len() <= MAX_MAPPING_BYTES);
    let command = serde_json::from_slice(&bytes).unwrap();
    let config = Arc::new(ValidatedConfig::try_new(config).unwrap());
    MappingTest::default()
        .apply(command, &config, Duration::ZERO)
        .unwrap();
}

#[test]
fn unchanged_test_frames_share_storage_and_expiry_does_not_mutate_older_snapshots() {
    let config = config();
    let mut test = MappingTest::default();
    test.apply(
        start(&config, "a", TestMode::Solid),
        &config,
        Duration::ZERO,
    )
    .unwrap();
    let first = test.frame(Duration::ZERO).unwrap().1;
    let same = test.frame(Duration::from_secs(1)).unwrap().1;
    assert!(Arc::ptr_eq(&first, &same));
    let expired = test.frame(TEST_DURATION).unwrap().1;
    assert!(expired.iter().all(|c| *c == OFF));
    assert_eq!(first[98], Color::new(6, 0, 0));
    assert!(Arc::ptr_eq(
        &expired,
        &test
            .frame(TEST_DURATION + Duration::from_secs(1))
            .unwrap()
            .1
    ));
}

#[test]
fn mapping_tests_use_brightness_fifty_without_exceeding_calibration() {
    for (minimum, ceiling, expected) in [(2, 2, 2), (2, 10, 6), (20, 80, 50), (2, 255, 127)] {
        let mut config = profiles::living_room();
        config.calibration_confirmed = true;
        config.minimum_brightness = minimum;
        config.calibrated_ceiling = ceiling;
        let config = Arc::new(ValidatedConfig::try_new(config).unwrap());
        for mode in [TestMode::Solid, TestMode::Dot] {
            let mut test = MappingTest::default();
            test.apply(start(&config, "a", mode), &config, Duration::ZERO)
                .unwrap();
            let frame = test.frame(Duration::ZERO).unwrap().1;
            assert_eq!(frame[98], Color::new(expected, 0, 0));
            assert!(frame
                .iter()
                .all(|pixel| pixel.r <= ceiling && pixel.g == 0 && pixel.b == 0));
        }
    }
}

#[test]
fn renewal_preserves_dot_phase_and_expires_after_last_renewal() {
    let config = config();
    let mut test = MappingTest::default();
    test.apply(start(&config, "a", TestMode::Dot), &config, Duration::ZERO)
        .unwrap();
    test.apply(
        TestCommand::Renew { owner: "a".into() },
        &config,
        Duration::from_secs(3),
    )
    .unwrap();
    assert_eq!(
        test.elapsed(Duration::from_millis(3300)),
        Duration::from_millis(3300)
    );
    assert_eq!(
        test.frame(Duration::from_millis(3300)).unwrap().1[101],
        Color::new(6, 0, 0)
    );
    assert!(test
        .frame(Duration::from_secs(10))
        .unwrap()
        .1
        .iter()
        .any(|c| *c != OFF));
    assert!(test
        .apply(
            TestCommand::Renew { owner: "b".into() },
            &config,
            Duration::from_secs(11)
        )
        .is_err());
    assert!(test
        .frame(Duration::from_secs(13))
        .unwrap()
        .1
        .iter()
        .all(|c| *c == OFF));
    assert!(test
        .apply(
            TestCommand::Renew { owner: "a".into() },
            &config,
            Duration::from_secs(13)
        )
        .is_err());
    assert!(test
        .apply(
            TestCommand::Renew { owner: "b".into() },
            &config,
            Duration::from_secs(13)
        )
        .is_err());
    assert!(test
        .frame(Duration::from_secs(14))
        .unwrap()
        .1
        .iter()
        .all(|c| *c == OFF));
}
