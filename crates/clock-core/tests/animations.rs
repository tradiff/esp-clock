use clock_core::animation::{
    blend_normalized, catalog, find, normalize_color, AnimationConfig, FrameContext, ParamValue,
    ANIMATIONS, DEFAULT_SPEED, GRADIENT_PALETTES, MAX_ANIMATION_PARAMS, MAX_SPEED, MIN_SPEED,
};
use clock_core::config::{Color, Config, LastLiveState, Preset, ValidatedConfig, MIN_BRIGHTNESS};
use clock_core::device_state::MAX_LIVE_STATE_BYTES;
use clock_core::geometry::{DigitGlyph, DisplayGeometry, PixelInfo, PixelLocation, Segment};
use clock_core::render::{self, DisplayRenderer, FAULT_ORANGE, OFF};
use clock_core::schedule::Selection;
use clock_core::{live_journal, profiles};
use std::collections::{BTreeMap, HashSet};

fn calibrated(mut config: Config) -> Config {
    config.calibration_confirmed = true;
    config.calibrated_ceiling = 100;
    config
}

fn anim(id: &str, speed: u8, pairs: &[(&str, ParamValue)]) -> AnimationConfig {
    let mut params = BTreeMap::new();
    if id == "wipe" {
        params.insert(
            "gradient".into(),
            ParamValue::Gradient(clock_core::animation::RAINBOW),
        );
    }
    for &(k, v) in pairs {
        params.insert(k.into(), v);
    }
    AnimationConfig {
        id: id.into(),
        speed,
        params,
    }
}

#[test]
fn registry_invariants_and_catalog_metadata() {
    let mut seen_ids = HashSet::new();
    assert!(!ANIMATIONS.is_empty());
    for &animation in ANIMATIONS {
        assert!(!animation.id().is_empty());
        assert!(animation
            .id()
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'));
        assert!(
            seen_ids.insert(animation.id()),
            "duplicate id {}",
            animation.id()
        );
        assert!(!animation.name().is_empty());
        assert!(animation.params().len() <= MAX_ANIMATION_PARAMS);

        let mut seen_keys = HashSet::new();
        for def in animation.params() {
            assert!(!def.key.is_empty());
            assert!(!def.label.is_empty());
            assert!(seen_keys.insert(def.key));
        }

        let default_cfg = AnimationConfig::default_for(animation);
        default_cfg.validate().unwrap();
        assert_eq!(find(animation.id()).unwrap().id(), animation.id());
    }

    let meta = catalog();
    assert_eq!(meta.len(), ANIMATIONS.len());
    let json = serde_json::to_value(&meta).unwrap();
    let arr = json.as_array().unwrap();
    for animation in arr {
        for param in animation["params"].as_array().unwrap() {
            if param["type"] == "gradient" {
                assert_eq!(param["key"], "gradient");
                assert_eq!(param["label"], "Gradient");
            }
        }
    }
    assert_eq!(arr[0]["id"], "solid");
    assert_eq!(arr[0]["params"][0]["key"], "color");
    assert_eq!(arr[0]["params"][0]["type"], "color");
    {
        let animation = arr.iter().find(|a| a["id"] == "wipe").unwrap();
        assert_eq!(animation["name"], "Wipe");
        assert_eq!(animation["params"][0]["default"], 100);
        assert!(animation["params"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["key"] == "gradient" && p["type"] == "gradient"));
        let direction = animation["params"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["key"] == "direction")
            .unwrap();
        assert_eq!(direction["type"], "enum");
        assert_eq!(
            direction["options"],
            serde_json::json!([
                {"value": 0, "label": "Right"}, {"value": 1, "label": "Left"},
                {"value": 2, "label": "Up"}, {"value": 3, "label": "Down"}
            ])
        );
    }
    let color_loop = arr.iter().find(|a| a["id"] == "color_loop").unwrap();
    assert_eq!(color_loop["name"], "Color Loop");
    assert_eq!(color_loop["params"].as_array().unwrap().len(), 1);
    assert_eq!(color_loop["params"][0]["key"], "gradient");
    assert_eq!(color_loop["params"][0]["type"], "gradient");
    let orbit = arr.iter().find(|a| a["id"] == "orbit").unwrap();
    assert_eq!(orbit["name"], "Orbit");
    assert_eq!(orbit["params"].as_array().unwrap().len(), 2);
    assert_eq!(orbit["params"][0]["key"], "gradient");
    assert_eq!(orbit["params"][0]["type"], "gradient");
    assert_eq!(orbit["params"][1]["key"], "direction");
    assert_eq!(orbit["params"][1]["type"], "enum");
    assert_eq!(orbit["params"][1]["default"], 0);
    assert_eq!(
        orbit["params"][1]["options"],
        serde_json::json!([
            {"value": 0, "label": "Counterclockwise"},
            {"value": 1, "label": "Clockwise"}
        ])
    );
}

#[test]
fn parameter_values_round_trip_and_reject_invalid_json_types() {
    for (json, expected) in [
        (r##""#6600FF""##, ParamValue::Color(Color::new(102, 0, 255))),
        ("-2147483648", ParamValue::Integer(i32::MIN)),
        ("2147483647", ParamValue::Integer(i32::MAX)),
    ] {
        let value: ParamValue = serde_json::from_str(json).unwrap();
        assert_eq!(value, expected);
        assert_eq!(serde_json::to_string(&value).unwrap(), json);
    }
    for json in [
        "2147483648",
        "-2147483649",
        "1.0",
        "true",
        "null",
        "[]",
        "{}",
    ] {
        assert!(serde_json::from_str::<ParamValue>(json).is_err(), "{json}");
    }
}

#[test]
fn animation_settings_round_trip() {
    let json = r##"{"id":"wipe","speed":50,"params":{"spread":64,"direction":0,"gradient":{"stops":[{"position":0,"color":"#FF0000"},{"position":50,"color":"#0000FF"}]}}}"##;
    let animation: AnimationConfig = serde_json::from_str(json).unwrap();
    animation.validate().unwrap();
    assert_eq!(
        serde_json::to_value(&animation).unwrap(),
        serde_json::from_str::<serde_json::Value>(json).unwrap()
    );
}

#[test]
fn gradient_stops_validate_round_trip_and_wrap() {
    let json =
        r##"{"stops":[{"position":25,"color":"#FF0000"},{"position":75,"color":"#0000FF"}]}"##;
    let value: ParamValue = serde_json::from_str(json).unwrap();
    assert_eq!(serde_json::to_string(&value).unwrap(), json);
    let ParamValue::Gradient(gradient) = value else {
        panic!("expected gradient")
    };
    assert_eq!(gradient.color_at(384), Color::new(255, 0, 0));
    assert_eq!(gradient.color_at(1152), Color::new(0, 0, 255));
    assert_eq!(gradient.color_at(0), Color::new(253, 0, 255));
    assert_eq!(gradient.color_at(0), gradient.color_at(1536));
    let boundary: ParamValue = serde_json::from_str(
        r##"{"stops":[{"position":50,"color":"#FF0000"},{"position":100,"color":"#0000FF"}]}"##,
    )
    .unwrap();
    let ParamValue::Gradient(boundary) = boundary else {
        panic!("expected gradient")
    };
    assert_eq!(boundary.color_at(0), Color::new(0, 0, 255));
    assert_eq!(boundary.color_at(768), Color::new(255, 0, 0));
    for json in [
        r##"{"stops":[{"position":0,"color":"#FF0000"}]}"##,
        r##"{"stops":[{"position":0,"color":"#FF0000"},{"position":0,"color":"#0000FF"}]}"##,
        r##"{"stops":[{"position":2,"color":"#FF0000"},{"position":1,"color":"#0000FF"}]}"##,
        r##"{"stops":[{"position":0,"color":"#000000"},{"position":1,"color":"#0000FF"}]}"##,
        r##"{"stops":[{"position":0,"color":"#AA0000"},{"position":1,"color":"#0000FF"}]}"##,
        r##"{"stops":[{"position":0,"color":"#FF0000"},{"position":100,"color":"#0000FF"}]}"##,
        r##"{"stops":[{"position":0,"color":"#FF0000"},{"position":101,"color":"#0000FF"}]}"##,
        r##"{"stops":[{"position":0,"color":"#FF0000"},{"position":1,"color":"#0000FF"},{"position":2,"color":"#0000FF"},{"position":3,"color":"#0000FF"},{"position":4,"color":"#0000FF"},{"position":5,"color":"#0000FF"},{"position":6,"color":"#0000FF"},{"position":7,"color":"#0000FF"}]}"##,
    ] {
        assert!(serde_json::from_str::<ParamValue>(json).is_err(), "{json}");
    }
}

#[test]
fn gradient_palettes_have_valid_stops_and_preserve_references_in_presets() {
    let mut ids = HashSet::new();
    assert_eq!(GRADIENT_PALETTES.len(), 10);
    for palette in GRADIENT_PALETTES {
        assert!(ids.insert(palette.id));
        assert!(!palette.name.is_empty());
        let definition = serde_json::to_value(palette).unwrap();
        let stops = &definition["gradient"];
        assert!(stops["stops"].is_array());
        let custom: clock_core::animation::Gradient =
            serde_json::from_value(stops.clone()).unwrap();
        let reference = serde_json::json!({"palette": palette.id});
        let selected: ParamValue = serde_json::from_value(reference.clone()).unwrap();
        assert_eq!(serde_json::to_value(selected).unwrap(), reference);
        let ParamValue::Gradient(gradient) = selected else {
            panic!("expected gradient");
        };
        for position in 0..1536 {
            let color = gradient.color_at(position);
            assert!(color.is_normalized());
            assert_eq!(color, custom.color_at(position));
        }
        let mut config = calibrated(profiles::bedroom());
        let mut animation = AnimationConfig::default_for(find("wipe").unwrap());
        animation.params.insert("gradient".into(), selected);
        config
            .put_preset(
                Preset {
                    name: palette.name.into(),
                    brightness: 20,
                    animation,
                },
                false,
            )
            .unwrap();
        let saved = serde_json::to_value(&config).unwrap();
        assert_eq!(
            saved["presets"][0]["animation"]["params"]["gradient"],
            reference
        );
        let restored: Config = serde_json::from_value(saved).unwrap();
        restored.validate().unwrap();
        assert_eq!(restored.presets[0].animation.params["gradient"], selected);
    }
    for invalid in [
        serde_json::json!({"palette": "missing"}),
        serde_json::json!({"palette": null}),
        serde_json::json!({"palette": "sunset", "stops": []}),
        serde_json::json!({"palette": "sunset", "extra": true}),
    ] {
        assert!(
            serde_json::from_value::<ParamValue>(invalid.clone()).is_err(),
            "{invalid}"
        );
    }
}

#[test]
fn startup_uses_wipe_defaults_with_startup_spread() {
    use clock_core::animation::{startup_animation, STARTUP_SPREAD};
    let (animation, startup) = startup_animation();
    let (_, defaults) = AnimationConfig::default_for(animation).resolve().unwrap();
    assert_eq!(startup.integer(0), STARTUP_SPREAD);
    assert_eq!(startup.integer(1), defaults.integer(1));
    assert_eq!(startup.gradient(2), defaults.gradient(2));
    assert_eq!(
        serde_json::to_value(startup.gradient(2)).unwrap(),
        serde_json::json!({"palette": "rainbow"})
    );
    assert_eq!(startup.gradient(2).color_at(128), Color::new(255, 125, 0));
}

#[test]
fn parameter_validation_rejects_bad_ids_speeds_types_bounds_and_fields() {
    // Unknown ID
    assert!(anim("nonexistent", DEFAULT_SPEED, &[]).validate().is_err());

    // Speed bounds
    let mut bad_speed = AnimationConfig::solid(Color::new(255, 0, 0));
    bad_speed.speed = MIN_SPEED - 1;
    assert!(bad_speed.validate().is_err());
    bad_speed.speed = MAX_SPEED + 1;
    assert!(bad_speed.validate().is_err());

    // Missing param
    assert!(anim("solid", 50, &[]).validate().is_err());
    let mut wipe = AnimationConfig::default_for(find("wipe").unwrap());
    wipe.params.remove("gradient");
    assert!(wipe.validate().is_err());
    let mut orbit = AnimationConfig::default_for(find("orbit").unwrap());
    orbit.params.remove("direction");
    assert!(orbit.validate().is_err());

    // Extra param
    assert!(anim(
        "solid",
        50,
        &[
            ("color", ParamValue::Color(Color::new(255, 0, 0))),
            ("extra", ParamValue::Integer(1)),
        ],
    )
    .validate()
    .is_err());

    // Wrong param type
    assert!(anim("solid", 50, &[("color", ParamValue::Integer(42))])
        .validate()
        .is_err());
    assert!(anim(
        "wipe",
        50,
        &[
            ("spread", ParamValue::Color(Color::new(255, 0, 0))),
            ("direction", ParamValue::Integer(0)),
        ],
    )
    .validate()
    .is_err());

    // Unnormalized / black color
    assert!(anim(
        "solid",
        50,
        &[("color", ParamValue::Color(Color::new(0, 0, 0)))],
    )
    .validate()
    .is_err());
    assert!(anim(
        "solid",
        50,
        &[("color", ParamValue::Color(Color::new(127, 0, 0)))],
    )
    .validate()
    .is_err());

    // Integer out of bounds
    assert!(anim(
        "wipe",
        50,
        &[
            ("spread", ParamValue::Integer(-1)),
            ("direction", ParamValue::Integer(0)),
        ],
    )
    .validate()
    .is_err());
    assert!(anim(
        "wipe",
        50,
        &[
            ("spread", ParamValue::Integer(101)),
            ("direction", ParamValue::Integer(0)),
        ],
    )
    .validate()
    .is_err());
    for direction in [-1, 4] {
        assert!(anim(
            "wipe",
            50,
            &[
                ("spread", ParamValue::Integer(50)),
                ("direction", ParamValue::Integer(direction)),
            ],
        )
        .validate()
        .is_err());
    }
    // JSON rejects float, bool, null, unknown fields, and bad colors
    for bad_json in [
        r##"{"type":"solid","color":"#FF0000"}"##,
        r##"{"id":"solid","speed":50,"params":{"color":"#FF0000"},"extra":1}"##,
        r##"{"id":"wipe","speed":50,"params":{"spread":1.5}}"##,
        r##"{"id":"wipe","speed":50,"params":{"spread":true}}"##,
        r##"{"id":"wipe","speed":50,"params":{"spread":null}}"##,
        r##"{"id":"solid","speed":50,"params":{"color":"#GG0000"}}"##,
    ] {
        assert!(
            serde_json::from_str::<AnimationConfig>(bad_json).is_err(),
            "expected error for {bad_json}"
        );
    }

    // Unknown animation config fails validation and keeps output off
    let mut cfg = calibrated(profiles::bedroom());
    let mut json: serde_json::Value = serde_json::from_slice(&cfg.export_json().unwrap()).unwrap();
    json["default_animation"] = serde_json::json!({"id": "solid", "extra": true});
    assert!(Config::from_json(&serde_json::to_vec(&json).unwrap()).is_err());
    cfg.default_animation = anim("unknown", 50, &[]);
    assert!(
        render::render(&cfg, Some((12, 0)), 20, &cfg.default_animation, 0, false)
            .iter()
            .all(|p| *p == OFF)
    );
}

#[test]
fn geometry_ordering_spares_and_reversed_lanes() {
    for cfg in [profiles::bedroom(), profiles::living_room()] {
        let geom = DisplayGeometry::from_strip(&cfg.strip);
        assert_eq!(geom.pixels.len(), usize::from(cfg.strip.pixel_count));

        // Average x increases monotonically: digit 0 < digit 1 < colon < digit 2 < digit 3
        let avg_x = |pred: &dyn Fn(PixelLocation) -> bool| -> f64 {
            let matching: Vec<f64> = geom
                .pixels
                .iter()
                .filter(|p| pred(p.location))
                .map(|p| f64::from(p.x))
                .collect();
            assert!(!matching.is_empty());
            matching.iter().sum::<f64>() / matching.len() as f64
        };

        let x0 = avg_x(&|l| matches!(l, PixelLocation::Digit { digit: 0, .. }));
        let x1 = avg_x(&|l| matches!(l, PixelLocation::Digit { digit: 1, .. }));
        let xc = avg_x(&|l| matches!(l, PixelLocation::Colon { .. }));
        let x2 = avg_x(&|l| matches!(l, PixelLocation::Digit { digit: 2, .. }));
        let x3 = avg_x(&|l| matches!(l, PixelLocation::Digit { digit: 3, .. }));
        assert!(x0 < x1 && x1 < xc && xc < x2 && x2 < x3);

        // Average y increases top -> bottom: A < G < D, and colon dot 0 < dot 1
        let avg_y = |pred: &dyn Fn(PixelLocation) -> bool| -> f64 {
            let matching: Vec<f64> = geom
                .pixels
                .iter()
                .filter(|p| pred(p.location))
                .map(|p| f64::from(p.y))
                .collect();
            assert!(!matching.is_empty());
            matching.iter().sum::<f64>() / matching.len() as f64
        };
        let ya = avg_y(&|l| {
            matches!(
                l,
                PixelLocation::Digit {
                    segment: Segment::A,
                    ..
                }
            )
        });
        let yg = avg_y(&|l| {
            matches!(
                l,
                PixelLocation::Digit {
                    segment: Segment::G,
                    ..
                }
            )
        });
        let yd = avg_y(&|l| {
            matches!(
                l,
                PixelLocation::Digit {
                    segment: Segment::D,
                    ..
                }
            )
        });
        assert!(ya < yg && yg < yd);

        let yc0 = avg_y(&|l| matches!(l, PixelLocation::Colon { dot: 0, .. }));
        let yc1 = avg_y(&|l| matches!(l, PixelLocation::Colon { dot: 1, .. }));
        assert!(yc0 < yc1);
    }

    // Reversed lane mirrors segment_pos and x so folded living-room lanes align
    let mut living = profiles::living_room();
    let range = &mut living.strip.digits[0].a[0];
    std::mem::swap(&mut range.start, &mut range.end);
    let geom = DisplayGeometry::from_strip(&living.strip);
    // Lane 0 (102..=105 reversed) should align in reverse with lane 1 (114..=117 forward)
    assert_eq!(geom.pixels[102].x, geom.pixels[117].x);
    assert_eq!(geom.pixels[105].x, geom.pixels[114].x);
    assert_eq!(geom.pixels[102].y, geom.pixels[117].y);
}

#[test]
fn color_helpers_stay_normalized_and_nonblack() {
    assert_eq!(normalize_color(OFF), None);
    assert_eq!(
        normalize_color(Color::new(50, 100, 25)),
        Some(Color::new(128, 255, 64))
    );
    let pairs = [
        (Color::new(255, 0, 0), Color::new(0, 0, 255)),
        (Color::new(255, 0, 0), Color::new(0, 255, 0)),
        (Color::new(255, 255, 0), Color::new(0, 0, 255)),
    ];
    for (a, b) in pairs {
        for t in [0, 1, 16384, 32768, 49152, 65535] {
            let c = blend_normalized(a, b, t);
            assert!(c.is_normalized(), "blend({a:?}, {b:?}, {t}) = {c:?}");
        }
    }
}

#[test]
fn every_registered_animation_obeys_safety_mask_fault_and_nonblack_invariants() {
    for mut cfg in [
        calibrated(profiles::bedroom()),
        calibrated(profiles::living_room()),
    ] {
        cfg.calibrated_ceiling = 80;
        for &animation in ANIMATIONS {
            let anim_cfg = AnimationConfig::default_for(animation);
            for time in [Some((12, 0)), Some((1, 5)), Some((9, 59)), Some((11, 48))] {
                for fault in [false, true] {
                    let mask = render::display_mask(&cfg, time, fault).unwrap();
                    for (brightness, effective_b) in
                        [(MIN_BRIGHTNESS, 2), (10, 9), (80, 64), (100, 80), (255, 80)]
                    {
                        let expected_fault = Color::new(
                            ((u16::from(FAULT_ORANGE.r) * u16::from(effective_b)) / 255) as u8,
                            ((u16::from(FAULT_ORANGE.g) * u16::from(effective_b)) / 255) as u8,
                            0,
                        );
                        for phase in [0, 25_000, 60_000, 130_000] {
                            let frame =
                                render::render(&cfg, time, brightness, &anim_cfg, phase, fault);
                            for (idx, (&px, &lit)) in frame.iter().zip(&mask).enumerate() {
                                if !lit {
                                    assert_eq!(px, OFF, "unlit pixel {idx} nonzero");
                                } else {
                                    assert_ne!(
                                        px,
                                        OFF,
                                        "lit pixel {idx} black for {} b={brightness} phase={phase}",
                                        animation.id()
                                    );
                                    assert!(
                                        px.r <= effective_b
                                            && px.g <= effective_b
                                            && px.b <= effective_b,
                                        "pixel {idx} exceeded ceiling {effective_b}: {px:?}"
                                    );
                                    let is_colon = cfg
                                        .strip
                                        .colon
                                        .iter()
                                        .flatten()
                                        .any(|r| r.bounds().contains(&(idx as u16)));
                                    if fault && is_colon {
                                        assert_eq!(px, expected_fault);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn color_loop_cycles_gradient_uniformly() {
    let mut cfg = calibrated(profiles::bedroom());
    cfg.calibrated_ceiling = 255;
    cfg.strip.color_gamma_tenths = 10;
    let mut color_loop = AnimationConfig::default_for(find("color_loop").unwrap());
    let gradient: ParamValue = serde_json::from_str(
        r##"{"stops":[{"position":0,"color":"#FF0000"},{"position":50,"color":"#0000FF"}]}"##,
    )
    .unwrap();
    color_loop.params.insert("gradient".into(), gradient);
    let mask = render::display_mask(&cfg, Some((10, 58)), false).unwrap();
    for (phase, expected) in [
        (0, Color::new(255, 0, 0)),
        (384 * 250, Color::new(255, 0, 253)),
        (768 * 250, Color::new(0, 0, 255)),
        (1536 * 250, Color::new(255, 0, 0)),
    ] {
        let frame = render::render(&cfg, Some((10, 58)), 100, &color_loop, phase, false);
        for (color, &lit) in frame.iter().zip(&mask) {
            assert_eq!(*color, if lit { expected } else { OFF });
        }
    }
}

#[test]
fn orbit_rotates_the_custom_gradient_around_the_display() {
    let mut config = AnimationConfig::default_for(find("orbit").unwrap());
    let gradient: ParamValue = serde_json::from_str(
        r##"{"stops":[{"position":0,"color":"#FF0000"},{"position":25,"color":"#00FF00"},{"position":50,"color":"#0000FF"},{"position":75,"color":"#FFFFFF"}]}"##,
    )
    .unwrap();
    config.params.insert("gradient".into(), gradient);
    let (animation, params) = config.resolve().unwrap();
    let ParamValue::Gradient(gradient) = gradient else {
        unreachable!()
    };
    let geometry = DisplayGeometry {
        pixels: [
            (65535, 32768),
            (32767, 65535),
            (0, 32768),
            (32768, 0),
            (0, 0),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, (x, y))| PixelInfo {
            index: index as u16,
            location: PixelLocation::Spare,
            x,
            y,
        })
        .collect(),
    };
    let mask = [true, true, true, true, false];
    let render = |phase| {
        let mut out = [OFF; 5];
        animation.render(
            &FrameContext {
                geometry: &geometry,
                mask: &mask,
                digits: [DigitGlyph::Blank; 4],
                colon_lit: false,
                phase,
            },
            &params,
            &mut out,
        );
        out
    };
    let start = render(0);
    for (actual, position) in start[..4].iter().zip([0, 384, 767, 1152]) {
        assert_eq!(*actual, gradient.color_at(position));
    }
    assert_eq!(start[4], OFF);
    let quarter_turn = render(384 * 592);
    for (actual, position) in quarter_turn[..4].iter().zip([384, 768, 1151, 0]) {
        assert_eq!(*actual, gradient.color_at(position));
    }
    assert_eq!(render(1536 * 592), start);

    let mut clockwise = config.clone();
    clockwise
        .params
        .insert("direction".into(), ParamValue::Integer(1));
    let (_, clockwise_params) = clockwise.resolve().unwrap();
    let mut reversed = [OFF; 5];
    animation.render(
        &FrameContext {
            geometry: &geometry,
            mask: &mask,
            digits: [DigitGlyph::Blank; 4],
            colon_lit: false,
            phase: 384 * 592,
        },
        &clockwise_params,
        &mut reversed,
    );
    for (actual, position) in reversed[..4].iter().zip([1152, 0, 383, 768]) {
        assert_eq!(*actual, gradient.color_at(position));
    }
    clockwise
        .params
        .insert("direction".into(), ParamValue::Integer(2));
    assert!(clockwise.validate().is_err());
}

#[test]
fn ripple_uses_the_gradient_across_space_and_time() {
    let mut config = AnimationConfig::default_for(find("ripple").unwrap());
    let gradient: ParamValue = serde_json::from_str(
        r##"{"stops":[{"position":0,"color":"#FF0000"},{"position":50,"color":"#0000FF"}]}"##,
    )
    .unwrap();
    config.params.insert("gradient".into(), gradient);
    let (animation, params) = config.resolve().unwrap();
    let ParamValue::Gradient(gradient) = gradient else {
        unreachable!()
    };
    let geometry = DisplayGeometry {
        pixels: [(0, 0), (65535, 65535), (32768, 32768)]
            .into_iter()
            .enumerate()
            .map(|(index, (x, y))| PixelInfo {
                index: index as u16,
                location: PixelLocation::Spare,
                x,
                y,
            })
            .collect(),
    };
    let render = |phase| {
        let mut out = [OFF; 3];
        animation.render(
            &FrameContext {
                geometry: &geometry,
                mask: &[true, true, false],
                digits: [DigitGlyph::Blank; 4],
                colon_lit: false,
                phase,
            },
            &params,
            &mut out,
        );
        out
    };
    assert_eq!(
        render(0),
        [gradient.color_at(95), gradient.color_at(914), OFF]
    );
    assert_eq!(
        render(50_000),
        [gradient.color_at(717), gradient.color_at(293), OFF]
    );
}

#[test]
fn color_list_validates_and_signal_bloom_cycles_pulse_colors() {
    let colors: ParamValue = serde_json::from_str(r##"["#FF0000","#00FF00"]"##).unwrap();
    assert_eq!(
        serde_json::to_string(&colors).unwrap(),
        r##"["#FF0000","#00FF00"]"##
    );
    for invalid in [
        r##"[]"##,
        r##"["#000000"]"##,
        r##"["#FF0000","#FF0000","#FF0000","#FF0000","#FF0000","#FF0000","#FF0000","#FF0000"]"##,
    ] {
        assert!(serde_json::from_str::<ParamValue>(invalid).is_err());
    }
    let mut config = AnimationConfig::default_for(find("signal_bloom").unwrap());
    config.params.insert("pulse_colors".into(), colors);
    let (animation, params) = config.resolve().unwrap();
    let geometry = DisplayGeometry {
        pixels: vec![PixelInfo {
            index: 0,
            location: PixelLocation::Spare,
            x: 32768,
            y: 32768,
        }],
    };
    let render = |phase| {
        let mut frame = [OFF];
        animation.render(
            &FrameContext {
                geometry: &geometry,
                mask: &[true],
                digits: [DigitGlyph::Blank; 4],
                colon_lit: false,
                phase,
            },
            &params,
            &mut frame,
        );
        frame[0]
    };
    assert_eq!(render(0), Color::new(255, 0, 0));
    assert_eq!(render(360_000), Color::new(0, 255, 0));
    assert_eq!(render(720_000), render(0));
    assert_eq!(render(300_000), params.color(0));
}

#[test]
fn wipe_direction_controls_spatial_axis_and_travel() {
    let mut cfg = calibrated(profiles::bedroom());
    cfg.strip.color_gamma_tenths = 10;
    cfg.calibrated_ceiling = 255;

    // Direction 0 (L->R) vs 1 (R->L): with spread > 0, top/bottom of same digit match, left/right differ and reverse.
    let lr = anim(
        "wipe",
        50,
        &[
            ("spread", ParamValue::Integer(50)),
            ("direction", ParamValue::Integer(0)),
        ],
    );
    let rl = anim(
        "wipe",
        50,
        &[
            ("spread", ParamValue::Integer(50)),
            ("direction", ParamValue::Integer(1)),
        ],
    );
    let f_lr = render::render(&cfg, Some((10, 58)), 255, &lr, 0, false);
    let f_rl = render::render(&cfg, Some((10, 58)), 255, &rl, 0, false);
    // Digit 3 ('8'): A = pixel 0 (top), D = pixel 33 (bottom) share x -> equal color in horizontal modes
    assert_eq!(f_lr[0], f_lr[33]);
    // Digit 0 B (pixel 7, left) vs Digit 3 B (pixel 14, right) differ horizontally and flip under R->L
    assert_ne!(f_lr[7], f_lr[14]);
    assert_ne!(f_lr[7], f_rl[7]);

    // Direction 2 (B->T) vs 3 (T->B): top (A=0) and bottom (D=33) differ, and equal-y pixels across digits match.
    let bt = anim(
        "wipe",
        50,
        &[
            ("spread", ParamValue::Integer(50)),
            ("direction", ParamValue::Integer(2)),
        ],
    );
    let tb = anim(
        "wipe",
        50,
        &[
            ("spread", ParamValue::Integer(50)),
            ("direction", ParamValue::Integer(3)),
        ],
    );
    let f_bt = render::render(&cfg, Some((10, 58)), 255, &bt, 0, false);
    let f_tb = render::render(&cfg, Some((10, 58)), 255, &tb, 0, false);
    assert_ne!(f_bt[0], f_bt[33]);
    // Digit 1 A (pixel 3) and Digit 3 A (pixel 0) share y -> equal color in vertical modes
    assert_eq!(f_bt[3], f_bt[0]);
    assert_eq!(f_tb[3], f_tb[0]);
    assert_ne!(f_bt[0], f_tb[0]);
}

#[test]
fn digit_chase_traces_one_digit_at_a_time_left_to_right_and_wraps() {
    let mut cfg = calibrated(profiles::bedroom());
    cfg.strip.color_gamma_tenths = 10;
    cfg.calibrated_ceiling = 255;

    let chase = anim(
        "digit_chase",
        50,
        &[
            ("base_color", ParamValue::Color(Color::new(0, 0, 255))),
            ("chase_color", ParamValue::Color(Color::new(255, 0, 0))),
            ("tail", ParamValue::Integer(25)),
        ],
    );

    let base_blue = Color::new(0, 0, 255);

    // At 9:09 -> digit 0 is Blank (all OFF), active digits left-to-right are:
    // digit 1 ('9', 6 steps), two colon dots, digit 2 ('0', 6 steps), digit 3 ('9', 6 steps).
    // Phase 14_000 is inside digit 1 step 0 (segment D = pixel 36): digit 1 chasing, digits 2 & 3 stay base blue.
    let f1 = render::render(&cfg, Some((9, 9)), 255, &chase, 14_000, false);

    // Leading zero digit 0 must be completely off
    for seg in cfg.strip.digits[0].segments() {
        for r in seg {
            for p in r.bounds() {
                assert_eq!(f1[usize::from(p)], OFF);
            }
        }
    }

    // Digit 1 ('9'): D (pixel 36) is step 0 -> strongly chased, A (pixel 3) is step 3 -> base blue
    assert!(
        f1[36].r > f1[3].r,
        "numeral 9 should start at D: D={:?} A={:?}",
        f1[36],
        f1[3]
    );
    // Digits 2 & 3 are inactive at this point in the cycle (tail is 1.25 steps, so all of digit 2 & start of digit 3 are base blue)
    assert_eq!(
        f1[1], base_blue,
        "digit 2 A should still be base blue while digit 1 traces"
    );
    assert_eq!(
        f1[33], base_blue,
        "digit 3 D should still be base blue while digit 1 traces"
    );

    // The colon is traced between the hours and minutes, one dot at a time.
    let top = render::render(&cfg, Some((9, 9)), 255, &chase, 122_000, false);
    assert!(top[10].r > 0, "upper colon dot should be chased");
    assert_eq!(top[27], base_blue);
    assert_eq!(top[1], base_blue);
    let bottom = render::render(&cfg, Some((9, 9)), 255, &chase, 140_000, false);
    assert!(bottom[27].r > 0, "lower colon dot should be chased");
    assert_eq!(bottom[1], base_blue);
    let fault = render::render(&cfg, Some((9, 9)), 255, &chase, 122_000, true);
    assert_eq!(fault[10], FAULT_ORANGE);
    assert_eq!(fault[27], FAULT_ORANGE);

    // Phase 8 * 18_000 + 14_000 is digit 2 ('0') step 0.
    let f2 = render::render(&cfg, Some((9, 9)), 255, &chase, 158_000, false);
    assert!(
        f2[1].r > f2[34].r,
        "numeral 0 should start at A: A={:?} D={:?}",
        f2[1],
        f2[34]
    );
    assert_eq!(
        f2[36], base_blue,
        "digit 1 D should be back to base blue while digit 2 traces"
    );
    assert_eq!(
        f2[33], base_blue,
        "digit 3 D should still be base blue while digit 2 traces"
    );

    // Phase 14 * 18_000 + 14_000 is digit 3 ('9') step 0.
    let f3 = render::render(&cfg, Some((9, 9)), 255, &chase, 266_000, false);
    assert!(
        f3[33].r > f3[0].r,
        "digit 3 numeral 9 should start at D: D={:?} A={:?}",
        f3[33],
        f3[0]
    );
    assert_eq!(
        f3[36], base_blue,
        "digit 1 D should be base blue while digit 3 traces"
    );
    assert_eq!(
        f3[1], base_blue,
        "digit 2 A should be base blue while digit 3 traces"
    );

    // Full loop wraps back to identical state: 20 * 18_000.
    let f_wrap = render::render(&cfg, Some((9, 9)), 255, &chase, 360_000 + 14_000, false);
    assert_eq!(f_wrap, f1);
}

#[test]
fn digit_chase_traces_eight_through_g_twice() {
    let mut cfg = calibrated(profiles::bedroom());
    cfg.calibrated_ceiling = 255;
    cfg.strip.color_gamma_tenths = 10;
    let mut chase = anim(
        "digit_chase",
        50,
        &[
            ("base_color", ParamValue::Color(Color::new(0, 0, 255))),
            ("chase_color", ParamValue::Color(Color::new(255, 0, 0))),
            ("tail", ParamValue::Integer(10)),
        ],
    );
    // At 9:08 the final digit starts after 9, the colon and 0: 14 steps.
    for (step, pixel) in [0, 14, 17, 30, 33, 31, 17, 13].into_iter().enumerate() {
        let phase = (14 + step as u64) * 18_000 + 14_000;
        let frame = render::render(&cfg, Some((9, 8)), 255, &chase, phase, false);
        assert!(
            frame[pixel].r > 0,
            "step {step}, pixel {pixel}: {:?}",
            frame[pixel]
        );
    }
    // A long tail may overlap both passes; the stronger pass wins.
    chase.params.insert("tail".into(), ParamValue::Integer(90));
    let frame = render::render(&cfg, Some((9, 8)), 255, &chase, 20 * 18_000 + 14_000, false);
    assert!(frame[17].r > 230, "second G pass: {:?}", frame[17]);

    let mut living = calibrated(profiles::living_room());
    living.calibrated_ceiling = 255;
    living.strip.color_gamma_tenths = 10;
    chase.params.insert("tail".into(), ParamValue::Integer(10));
    let start = render::render(
        &living,
        Some((9, 8)),
        255,
        &chase,
        20 * 18_000 + 5_400,
        false,
    );
    let end = render::render(
        &living,
        Some((9, 8)),
        255,
        &chase,
        20 * 18_000 + 16_200,
        false,
    );
    assert!(start[27].r > 0);
    assert_eq!(start[24], Color::new(0, 0, 255));
    assert!(end[24].r > 0);
    assert_eq!(end[27], Color::new(0, 0, 255));
}

#[test]
fn digit_chase_traces_colon_on_both_layouts_and_handles_one_dot() {
    let chase = anim(
        "digit_chase",
        50,
        &[
            ("base_color", ParamValue::Color(Color::new(0, 0, 255))),
            ("chase_color", ParamValue::Color(Color::new(255, 0, 0))),
            ("tail", ParamValue::Integer(25)),
        ],
    );
    for mut cfg in [profiles::bedroom(), profiles::living_room()] {
        cfg.calibration_confirmed = true;
        cfg.calibrated_ceiling = 255;
        cfg.strip.color_gamma_tenths = 10;
        // 10:09 has two hour digits: 1 (2 segments) followed by 0 (6).
        let top = render::render(&cfg, Some((10, 9)), 255, &chase, 158_000, false);
        let bottom = render::render(&cfg, Some((10, 9)), 255, &chase, 176_000, false);
        for index in cfg.strip.colon[0][0].start..=cfg.strip.colon[0][0].end {
            assert!(top[usize::from(index)].r > 0);
        }
        for index in cfg.strip.colon[1][0].start..=cfg.strip.colon[1][0].end {
            assert_eq!(top[usize::from(index)], Color::new(0, 0, 255));
            assert!(bottom[usize::from(index)].r > 0);
        }
    }

    let mut cfg = calibrated(profiles::bedroom());
    cfg.calibrated_ceiling = 255;
    cfg.strip.color_gamma_tenths = 10;
    cfg.strip.colon[1].clear();
    // No gap is reserved for a missing second dot.
    let minute = render::render(&cfg, Some((9, 9)), 255, &chase, 140_000, false);
    assert!(minute[1].r > 0);
    assert_eq!(minute[27], OFF);
}

#[test]
fn display_renderer_advances_dynamic_animations_and_keeps_smooth_phase_on_speed_change() {
    let cfg = ValidatedConfig::try_new(calibrated(profiles::bedroom())).unwrap();
    let mut renderer = DisplayRenderer::default();

    let mut sel = Selection {
        active_preset: None,
        brightness: 50,
        animation: anim(
            "wipe",
            50,
            &[
                ("spread", ParamValue::Integer(20)),
                ("direction", ParamValue::Integer(0)),
            ],
        ),
    };

    let f1 = renderer
        .next_frame(&cfg, 1, Some((10, 0)), Some(&sel), 40, false)
        .unwrap()
        .to_vec();
    renderer.commit();

    // Advance by 200ms -> frame changes
    let f2 = renderer
        .next_frame(&cfg, 1, Some((10, 0)), Some(&sel), 200, false)
        .unwrap()
        .to_vec();
    renderer.commit();
    assert_ne!(f1, f2);

    // Change speed with dt_ms = 0 -> phase must not reset or jump (so frame equals last_sent -> None)
    sel.animation.speed = 90;
    assert!(renderer
        .next_frame(&cfg, 1, Some((10, 0)), Some(&sel), 0, false)
        .is_none());

    // Solid frames remain deduplicated even as phase advances.
    sel.animation = AnimationConfig::solid(Color::new(255, 0, 0));
    assert!(renderer
        .next_frame(&cfg, 1, Some((10, 0)), Some(&sel), 40, false)
        .is_some());
    renderer.commit();
    assert!(renderer
        .next_frame(&cfg, 1, Some((10, 0)), Some(&sel), 40, false)
        .is_none());
    sel.animation.speed = 73;
    assert!(renderer
        .next_frame(&cfg, 1, Some((10, 0)), Some(&sel), 40, false)
        .is_none());
    assert!(renderer
        .next_frame(&cfg, 1, Some((10, 0)), Some(&sel), 40, true)
        .is_some());
}

#[test]
fn multi_param_live_state_journal_fits_within_limit() {
    let old = calibrated(profiles::bedroom());
    let mut new = old.clone();
    new.hostname = "bedroom-2.local".into();
    let state = LastLiveState::AdHoc {
        preset: None,
        brightness: 50,
        animation: anim(
            "digit_chase",
            75,
            &[
                ("base_color", ParamValue::Color(Color::new(0, 68, 255))),
                ("chase_color", ParamValue::Color(Color::new(255, 0, 128))),
                ("tail", ParamValue::Integer(45)),
            ],
        ),
    };
    let bytes = live_journal::transition(Some(&old), Some(&state), &new, Some(&state)).unwrap();
    assert!(
        bytes.len() <= MAX_LIVE_STATE_BYTES,
        "journal size {} exceeded {}",
        bytes.len(),
        MAX_LIVE_STATE_BYTES
    );
    assert_eq!(live_journal::resolve(&bytes, &new).unwrap(), Some(state));
}
