use clock_core::animation::AnimationConfig;
use clock_core::config::{
    Color, Config, LastLiveState, PixelRange, Preset, ScheduleRule, MAX_JSON_BYTES,
};
use clock_core::{profiles, render};

fn calibrated(mut config: Config) -> Config {
    config.calibration_confirmed = true;
    config.calibrated_ceiling = 100;
    config
}

fn red() -> AnimationConfig {
    AnimationConfig::solid(Color::new(255, 0, 0))
}
fn preset(name: &str) -> Preset {
    Preset {
        name: name.into(),
        brightness: 5,
        animation: red(),
    }
}

fn mapped(config: &Config) -> Vec<usize> {
    let mut pixels = Vec::new();
    for group in config
        .strip
        .digits
        .iter()
        .flat_map(|d| d.segments())
        .chain(config.strip.colon.iter().map(Vec::as_slice))
    {
        for range in group {
            pixels.extend(range.bounds().map(usize::from));
        }
    }
    pixels.sort_unstable();
    pixels
}

#[test]
fn exact_reference_layouts_and_uncalibrated_fail_off() {
    for (profile, expected_spare, count) in [
        (profiles::bedroom(), vec![2, 5, 15, 16, 19, 22, 32, 35], 30),
        (
            profiles::living_room(),
            vec![
                28, 29, 58, 59, 66, 67, 96, 97, 154, 155, 184, 185, 192, 193, 222, 223,
            ],
            236,
        ),
    ] {
        assert!(profile.validate().is_err());
        assert!(render::render(&profile, None, 255, &red(), 0, true)
            .iter()
            .all(|p| *p == render::OFF));
        let profile = calibrated(profile);
        profile.validate().unwrap();
        let pixels = mapped(&profile);
        assert_eq!(pixels.len(), count);
        assert_eq!(pixels.windows(2).filter(|p| p[0] == p[1]).count(), 0);
        let spare: Vec<_> = (0..usize::from(profile.strip.pixel_count))
            .filter(|p| !pixels.contains(p))
            .collect();
        assert_eq!(spare, expected_spare);
    }
}

#[test]
fn exact_segment_wiring_matches_reference_for_both_devices() {
    let bedroom = [
        [4, 7, 24, 37, 23, 6, 21],
        [3, 9, 26, 36, 25, 8, 20],
        [1, 12, 29, 34, 28, 11, 18],
        [0, 14, 31, 33, 30, 13, 17],
    ];
    for (digit, expected) in profiles::bedroom().strip.digits.iter().zip(bedroom) {
        for (segment, pixel) in digit.segments().iter().zip(expected) {
            assert_eq!(
                *segment,
                &[PixelRange {
                    start: pixel,
                    end: pixel,
                }]
            );
        }
    }
    let living = [
        [
            [(102, 105), (114, 117)],
            [(98, 101), (118, 121)],
            [(134, 137), (138, 141)],
            [(130, 133), (142, 145)],
            [(126, 129), (146, 149)],
            [(106, 109), (110, 113)],
            [(122, 125), (150, 153)],
        ],
        [
            [(72, 75), (84, 87)],
            [(68, 71), (88, 91)],
            [(164, 167), (168, 171)],
            [(160, 163), (172, 175)],
            [(156, 159), (176, 179)],
            [(76, 79), (80, 83)],
            [(92, 95), (180, 183)],
        ],
        [
            [(34, 37), (46, 49)],
            [(30, 33), (50, 53)],
            [(202, 205), (206, 209)],
            [(198, 201), (210, 213)],
            [(194, 197), (214, 217)],
            [(38, 41), (42, 45)],
            [(54, 57), (218, 221)],
        ],
        [
            [(4, 7), (16, 19)],
            [(0, 3), (20, 23)],
            [(232, 235), (236, 239)],
            [(228, 231), (240, 243)],
            [(224, 227), (244, 247)],
            [(8, 11), (12, 15)],
            [(24, 27), (248, 251)],
        ],
    ];
    for (digit, expected) in profiles::living_room().strip.digits.iter().zip(living) {
        for (segment, pairs) in digit.segments().iter().zip(expected) {
            let expected = pairs.map(|(start, end)| PixelRange { start, end });
            assert_eq!(*segment, expected);
        }
    }
    assert_eq!(
        profiles::bedroom()
            .strip
            .colon
            .into_iter()
            .flatten()
            .collect::<Vec<_>>(),
        vec![
            PixelRange { start: 10, end: 10 },
            PixelRange { start: 27, end: 27 }
        ]
    );
    assert_eq!(
        profiles::living_room()
            .strip
            .colon
            .into_iter()
            .flatten()
            .collect::<Vec<_>>(),
        vec![
            PixelRange { start: 60, end: 65 },
            PixelRange {
                start: 186,
                end: 191,
            }
        ]
    );
}

#[test]
fn all_digits_12_hour_conversion_and_spares() {
    let segments = [
        "abcdef", "bc", "abdeg", "abcdg", "bcfg", "acdfg", "acdefg", "abc", "abcdefg", "abcdfg",
    ];
    for config in [
        calibrated(profiles::bedroom()),
        calibrated(profiles::living_room()),
    ] {
        let pixels = mapped(&config);
        for hour in 0..24u8 {
            for minute in 0..60u8 {
                let mask = render::display_mask(&config, Some((hour, minute)), false).unwrap();
                let displayed_hour = if hour % 12 == 0 { 12 } else { hour % 12 };
                let digits = [
                    displayed_hour / 10,
                    displayed_hour % 10,
                    minute / 10,
                    minute % 10,
                ];
                for (digit_index, digit) in config.strip.digits.iter().enumerate() {
                    let expected = if digit_index == 0 && digits[0] == 0 {
                        ""
                    } else {
                        segments[usize::from(digits[digit_index])]
                    };
                    for (i, ranges) in digit.segments().iter().enumerate() {
                        let on = expected.as_bytes().contains(&(b'a' + i as u8));
                        for range in *ranges {
                            for pixel in range.bounds() {
                                assert_eq!(
                                    mask[usize::from(pixel)],
                                    on,
                                    "{hour}:{minute:02}, digit {digit_index} segment {i}"
                                );
                            }
                        }
                    }
                }
                for range in config.strip.colon.iter().flatten() {
                    for p in range.bounds() {
                        assert!(mask[usize::from(p)]);
                    }
                }
                for (p, on) in mask.iter().enumerate() {
                    if !pixels.contains(&p) {
                        assert!(!on);
                    }
                }
            }
        }
    }
}

#[test]
fn brightness_levels_use_the_calibrated_raw_range() {
    let mut config = calibrated(profiles::bedroom());
    config.minimum_brightness = 20;
    config.calibrated_ceiling = 80;
    config.startup_brightness = 1;
    config.default_brightness = 100;
    config.validate().unwrap();
    assert!(config.validate_settings(0, &red()).is_err());
    assert!(config.validate_settings(101, &red()).is_err());
    for (level, raw) in [(1, 20), (50, 50), (100, 80)] {
        config.validate_settings(level, &red()).unwrap();
        let frame = render::render(&config, Some((12, 0)), level, &red(), 0, true);
        assert_eq!(frame[3], Color::new(raw, 0, 0));
        assert_eq!(frame[10], Color::new(raw, raw / 2, 0));
    }
    let startup = render::render(&config, None, 100, &red(), 0, true);
    assert_eq!(startup[10], Color::new(20, 10, 0));
}

#[test]
fn every_brightness_level_stays_inside_calibrated_bounds() {
    for (min, max) in [
        (2, 2),
        (2, 3),
        (2, 20),
        (2, 100),
        (2, 255),
        (20, 80),
        (250, 255),
    ] {
        let mut config = calibrated(profiles::bedroom());
        config.minimum_brightness = min;
        config.calibrated_ceiling = max;
        config.startup_brightness = 1;
        config.default_brightness = 100;
        config.validate().unwrap();
        let mut previous = min;
        for level in 1..=100 {
            let frame = render::render(&config, Some((12, 0)), level, &red(), 0, true);
            let raw = frame[3].r;
            assert!(raw >= previous && raw >= min && raw <= max);
            assert_eq!(frame[10].r, raw);
            assert!(frame[10].g > 0);
            assert!(frame
                .iter()
                .all(|pixel| pixel.r <= max && pixel.g <= max && pixel.b <= max));
            if level == 1 {
                assert_eq!(raw, min);
            }
            if level == 100 {
                assert_eq!(raw, max);
            }
            previous = raw;
        }
    }
}

#[test]
fn startup_animation_fault_and_ceiling_are_safe() {
    let mut config = calibrated(profiles::bedroom());
    config.startup_brightness = 1;
    let first = render::render(&config, None, 100, &red(), 0, false);
    let later = render::render(&config, None, 100, &red(), 100_000, false);
    let mask = render::display_mask(&config, None, false).unwrap();
    assert_eq!(mask.iter().filter(|b| **b).count(), 4);
    assert!(first
        .iter()
        .zip(&mask)
        .all(|(p, on)| (*p != render::OFF) == *on));
    assert!(later
        .iter()
        .zip(&mask)
        .all(|(p, on)| (*p != render::OFF) == *on));
    assert!(first.iter().zip(&later).any(|(a, b)| a != b));
    let fault = render::render(&config, None, 100, &red(), 0, true);
    for range in config.strip.colon.iter().flatten() {
        for p in range.bounds() {
            assert_eq!(fault[usize::from(p)], Color::new(2, 1, 0));
        }
    }
    let fault = render::render(&config, Some((12, 34)), 255, &red(), 3, true);
    let fault_later = render::render(&config, Some((12, 34)), 255, &red(), 900, true);
    assert_eq!(fault, fault_later);
    for range in config.strip.colon.iter().flatten() {
        for p in range.bounds() {
            assert_eq!(fault[usize::from(p)], Color::new(100, 50, 0));
        }
    }
    assert!(fault.iter().all(|p| p.r <= 100 && p.g <= 100 && p.b <= 100));
    let blank = render::render(&config, Some((24, 0)), 3, &red(), 0, true);
    assert!(blank.iter().all(|p| *p == render::OFF));
    assert!(render::render(&config, Some((10, 0)), 0, &red(), 0, false)
        .iter()
        .all(|p| *p == render::OFF));
    let green = AnimationConfig::solid(Color::new(0, 255, 0));
    let red_frame = render::render(&config, Some((11, 0)), 10, &red(), 0, false);
    let green_frame = render::render(&config, Some((11, 0)), 10, &green, 0, false);
    assert!(red_frame
        .iter()
        .zip(green_frame)
        .all(|(a, b)| { (a.r != 0) == (b.g != 0) && a.r == b.g && a.g == 0 && b.r == 0 }));
}

#[test]
fn normalized_colors_and_every_valid_brightness_stay_nonblack() {
    let mut config = calibrated(profiles::bedroom());
    config.calibrated_ceiling = 255;
    for n in [0, 1, 127, 254, 255] {
        for color in [
            Color::new(255, n, 0),
            Color::new(0, 255, n),
            Color::new(n, 0, 255),
        ] {
            let animation = AnimationConfig::solid(color);
            for brightness in 1..=100 {
                let frame =
                    render::render(&config, Some((11, 11)), brightness, &animation, 0, false);
                let mask = render::display_mask(&config, Some((11, 11)), false).unwrap();
                assert!(frame
                    .iter()
                    .zip(mask)
                    .all(|(p, on)| (*p != render::OFF) == on));
                assert!(frame.iter().all(|p| p.r <= config.calibrated_ceiling
                    && p.g <= config.calibrated_ceiling
                    && p.b <= config.calibrated_ceiling));
            }
        }
    }
}

#[test]
fn primary_and_white_channel_values_are_exact_after_gamma_and_brightness() {
    let mut config = calibrated(profiles::bedroom());
    config.calibrated_ceiling = 255;
    for gamma in 10..=40 {
        config.strip.color_gamma_tenths = gamma;
        for (brightness, raw) in [(1, 2), (8, 20), (25, 63), (50, 127), (100, 255)] {
            for color in [
                Color::new(255, 0, 0),
                Color::new(0, 255, 0),
                Color::new(0, 0, 255),
                Color::new(255, 255, 255),
            ] {
                let animation = AnimationConfig::solid(color);
                let frame =
                    render::render(&config, Some((12, 0)), brightness, &animation, 0, false);
                let expected = Color::new(
                    if color.r == 255 { raw } else { 0 },
                    if color.g == 255 { raw } else { 0 },
                    if color.b == 255 { raw } else { 0 },
                );
                let mask = render::display_mask(&config, Some((12, 0)), false).unwrap();
                for (pixel, on) in frame.iter().zip(mask) {
                    assert_eq!(*pixel, if on { expected } else { render::OFF });
                }
            }
        }
    }
}

#[test]
fn solid_gamma_is_uniform_across_digits_and_preserves_fault_and_spare_pixels() {
    for mut config in [
        calibrated(profiles::bedroom()),
        calibrated(profiles::living_room()),
    ] {
        assert_eq!(config.strip.color_gamma_tenths, 28);
        config.calibrated_ceiling = 255;
        let animation = AnimationConfig::solid(Color::new(102, 128, 255));
        for (gamma, brightness, expected, fault_color) in [
            (10, 25, Color::new(25, 31, 63), Color::new(63, 31, 0)),
            (28, 50, Color::new(9, 18, 127), Color::new(127, 63, 0)),
            (40, 100, Color::new(7, 16, 255), Color::new(255, 128, 0)),
        ] {
            config.strip.color_gamma_tenths = gamma;
            for fault in [false, true] {
                let frame =
                    render::render(&config, Some((23, 58)), brightness, &animation, 0, fault);
                let mask = render::display_mask(&config, Some((23, 58)), fault).unwrap();
                for (index, (pixel, on)) in frame.iter().zip(mask).enumerate() {
                    let is_colon = config
                        .strip
                        .colon
                        .iter()
                        .flatten()
                        .any(|range| range.bounds().contains(&(index as u16)));
                    let expected = if !on {
                        render::OFF
                    } else if fault && is_colon {
                        fault_color
                    } else {
                        expected
                    };
                    assert_eq!(*pixel, expected, "pixel {index}, gamma {gamma}");
                }
            }
        }
    }
}

#[test]
fn layout_bounds_overlap_missing_and_resource_limits_rejected() {
    for config in [
        calibrated(profiles::bedroom()),
        calibrated(profiles::living_room()),
    ] {
        let mut invalid = config.clone();
        invalid.strip.digits[0].a[0].end = config.strip.pixel_count;
        assert!(invalid.validate().is_err());
        assert!(render::render(&invalid, Some((1, 0)), 5, &red(), 0, true)
            .iter()
            .all(|p| *p == render::OFF));
        let mut invalid = config.clone();
        invalid.strip.digits[0].a[0] = config.strip.digits[0].b[0];
        assert_eq!(invalid.validate(), Err("overlapping pixel ranges".into()));
        let mut invalid = config.clone();
        invalid.strip.colon[0] = invalid.strip.digits[0].a.clone();
        assert!(invalid.validate().is_err());
        let mut invalid = config.clone();
        invalid.strip.digits[0].g.clear();
        assert!(invalid.validate().is_err());
        let mut invalid = config;
        invalid.strip.colon[0] = vec![PixelRange { start: 0, end: 0 }; 33];
        assert!(invalid.validate().is_err());
    }
}

#[test]
fn json_roundtrip_limits_redaction_and_invalid_fields() {
    let config = calibrated(profiles::bedroom());
    let bytes = config.export_json().unwrap();
    assert_eq!(Config::from_json(&bytes).unwrap(), config);
    assert!(!String::from_utf8(bytes.clone())
        .unwrap()
        .contains("credential"));
    assert!(!String::from_utf8(bytes.clone())
        .unwrap()
        .contains("last_live_state"));
    let mut json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    json.as_object_mut().unwrap().remove("timezone");
    json["strip"].as_object_mut().unwrap().remove("data_pin");
    json["strip"].as_object_mut().unwrap().remove("color_order");
    json["strip"]
        .as_object_mut()
        .unwrap()
        .remove("color_gamma_tenths");
    json["strip"].as_object_mut().unwrap().remove("strip_type");
    assert_eq!(
        Config::from_json(&serde_json::to_vec(&json).unwrap()).unwrap(),
        config
    );
    json["version"] = 2.into();
    assert!(Config::from_json(&serde_json::to_vec(&json).unwrap()).is_err());
    json["version"] = 1.into();
    json["wifi"] = serde_json::json!({"password":"secret"});
    assert!(Config::from_json(&serde_json::to_vec(&json).unwrap()).is_err());
    assert!(Config::from_json(b"{").is_err());
    assert!(Config::from_json(&vec![b' '; MAX_JSON_BYTES + 1]).is_err());
    let mut invalid = config.clone();
    invalid.default_animation = AnimationConfig::solid(Color::new(254, 0, 0));
    assert!(invalid.validate().is_err());
    invalid.default_animation = red();
    invalid.minimum_brightness = 0;
    assert!(invalid.validate().is_err());
    invalid.minimum_brightness = 1;
    assert!(invalid.validate().is_err());
    invalid.minimum_brightness = 2;
    invalid.startup_brightness = 101;
    assert!(invalid.validate().is_err());
    let mut invalid = config;
    invalid.strip.data_pin = 18;
    assert!(invalid.validate().is_ok());
    invalid.strip.data_pin = 6;
    assert!(invalid.validate().is_err());
    invalid.strip.data_pin = 34;
    assert!(invalid.validate().is_err());
    invalid.strip.data_pin = 1;
    assert!(invalid.validate().is_err());
    invalid.strip.data_pin = 3;
    assert!(invalid.validate().is_err());
    invalid.strip.data_pin = 17;
    invalid.strip.color_gamma_tenths = 9;
    assert!(invalid.validate().is_err());
    invalid.strip.color_gamma_tenths = 41;
    assert!(invalid.validate().is_err());
    invalid.strip.color_gamma_tenths = 28;
    invalid.schedule.push(ScheduleRule {
        start_minute: 1440,
        preset: "missing".into(),
    });
    assert!(invalid.validate().is_err());
}

#[test]
fn colon_segments_load_saved_flat_ranges_and_preserve_independent_groups() {
    let config = calibrated(profiles::living_room());
    let mut json = serde_json::to_value(&config).unwrap();
    json["strip"]["colon"] =
        serde_json::to_value(config.strip.colon.iter().flatten().collect::<Vec<_>>()).unwrap();
    let loaded = Config::from_json(&serde_json::to_vec(&json).unwrap()).unwrap();
    assert_eq!(loaded, config);

    let mut edited = loaded;
    let range = edited.strip.colon[0][0];
    edited.strip.colon[0] = vec![
        PixelRange { end: 62, ..range },
        PixelRange { start: 63, ..range },
    ];
    let bytes = edited.export_json().unwrap();
    let saved = Config::from_json(&bytes).unwrap();
    assert_eq!(saved.strip.colon[0].len(), 2);
    assert_eq!(saved.strip.colon[1].len(), 1);
    assert_eq!(saved.strip.colon, edited.strip.colon);
    let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert!(value["strip"]["colon"][0].is_array());
    assert!(value["strip"]["colon"][1].is_array());
    let mut invalid = value;
    invalid["strip"]["colon"] = serde_json::json!([[], [], []]);
    assert!(Config::from_json(&serde_json::to_vec(&invalid).unwrap()).is_err());
}

#[test]
fn range_endpoints_encode_direction_and_load_saved_direction_flags() {
    for (json, start, end) in [
        (r#"{"start":20,"end":25}"#, 20, 25),
        (r#"{"start":25,"end":20}"#, 25, 20),
        (r#"{"start":20,"end":25,"reversed":true}"#, 25, 20),
        (r#"{"start":20,"end":25,"reversed":false}"#, 20, 25),
        (r#"{"start":20,"end":20,"reversed":true}"#, 20, 20),
    ] {
        let range: PixelRange = serde_json::from_str(json).unwrap();
        assert_eq!(range, PixelRange { start, end });
        assert_eq!(
            serde_json::to_value(range).unwrap(),
            serde_json::json!({"start":start,"end":end}),
        );
        assert_eq!(range.pixel_count(), usize::from(start.abs_diff(end)) + 1);
    }
    assert!(serde_json::from_str::<PixelRange>(r#"{"start":20,"end":25,"extra":true}"#).is_err());
    assert!(serde_json::from_str::<PixelRange>(r#"{"start":65536,"end":0}"#).is_err());
    assert_eq!(
        PixelRange {
            start: 65535,
            end: 0
        }
        .pixel_count(),
        65536
    );
}

#[test]
fn descending_ranges_preserve_masks_and_enforce_both_bounds_and_overlap_checks() {
    let config = calibrated(profiles::living_room());
    let mask = render::display_mask(&config, Some((12, 34)), true).unwrap();
    let mut descending = config.clone();
    let range = &mut descending.strip.digits[0].a[0];
    std::mem::swap(&mut range.start, &mut range.end);
    let range = &mut descending.strip.colon[0][0];
    std::mem::swap(&mut range.start, &mut range.end);
    descending.validate().unwrap();
    assert_eq!(
        render::display_mask(&descending, Some((12, 34)), true).unwrap(),
        mask
    );
    assert_eq!(
        Config::from_json(&descending.export_json().unwrap()).unwrap(),
        descending
    );
    descending.strip.digits[0].a[0].start = descending.strip.pixel_count;
    assert!(descending.validate().is_err());
    assert!(
        render::render(&descending, Some((12, 34)), 100, &red(), 0, true)
            .iter()
            .all(|p| *p == render::OFF)
    );
    descending.strip.digits[0].a[0] = PixelRange {
        start: 105,
        end: 98,
    };
    assert!(descending.validate().is_err());
}

#[test]
fn preset_names_references_and_atomic_rename() {
    let mut config = calibrated(profiles::bedroom());
    config.put_preset(preset("  Dark Red  "), false).unwrap();
    assert_eq!(config.presets[0].name, "Dark Red");
    for name in ["", "   ", "a\nb", "\nred", &"x".repeat(65)] {
        assert!(config.put_preset(preset(name), false).is_err());
    }
    assert!(config.put_preset(preset("dark red"), false).is_err());
    config.put_preset(preset("Straße"), false).unwrap();
    assert!(config.put_preset(preset("STRASSE"), false).is_err());
    config.put_preset(preset("Purple"), false).unwrap();
    config.default_preset = Some("DARK RED".into());
    config.schedule.push(ScheduleRule {
        start_minute: 0,
        preset: "dark red".into(),
    });
    assert!(config.delete_preset("dark red").is_err());
    let mut active = Some("dark red".into());
    let mut last = Some(LastLiveState::Preset {
        preset: "Dark Red".into(),
    });
    let previous = (config.clone(), active.clone(), last.clone());
    assert!(config
        .rename_preset("Dark Red", "purple", &mut active, &mut last)
        .is_err());
    assert_eq!((config.clone(), active.clone(), last.clone()), previous);
    config
        .rename_preset("dark red", " Sunset ", &mut active, &mut last)
        .unwrap();
    assert_eq!(config.default_preset.as_deref(), Some("Sunset"));
    assert_eq!(config.schedule[0].preset, "Sunset");
    assert_eq!(active.as_deref(), Some("Sunset"));
    assert_eq!(
        last,
        Some(LastLiveState::Preset {
            preset: "Sunset".into()
        })
    );
    assert!(config.delete_preset("Sunset").is_err());
    config.delete_preset("purple").unwrap();
}

#[test]
fn live_state_json_requires_exact_fields_and_valid_settings() {
    let mut config = calibrated(profiles::bedroom());
    config.put_preset(preset("Red"), false).unwrap();
    for json in [
        r#"{"preset":"Red"}"#,
        r##"{"preset":null,"brightness":2,"animation":{"id":"solid","speed":50,"params":{"color":"#FF0000"}}}"##,
    ] {
        let state = LastLiveState::from_json(json.as_bytes(), &config).unwrap();
        assert_eq!(
            LastLiveState::from_json(&serde_json::to_vec(&state).unwrap(), &config).unwrap(),
            state
        );
    }
    for json in [
        r#"{"preset":"missing"}"#,
        r#"{"preset":"Red","extra":true}"#,
        r#"{"preset":"Red","preset":"Red"}"#,
        r#"{"preset":"Red","brightness":null}"#,
        r##"{"brightness":2,"animation":{"id":"solid","speed":50,"params":{"color":"#FF0000"}}}"##,
        r##"{"preset":null,"brightness":0,"animation":{"id":"solid","speed":50,"params":{"color":"#FF0000"}}}"##,
        r##"{"preset":null,"brightness":2,"animation":{"id":"solid","speed":50,"params":{"color":"#010000"}}}"##,
    ] {
        assert!(
            LastLiveState::from_json(json.as_bytes(), &config).is_err(),
            "{json}"
        );
    }
}
