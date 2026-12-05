//! Reference wiring only. Both ceilings are uncalibrated placeholders; validation
//! and rendering fail off until the actual Device has been measured and confirmed.

use crate::animation::AnimationConfig;
use crate::config::{
    Color, Config, Digit, PixelRange, Strip, DEFAULT_COLOR_GAMMA_TENTHS, DEFAULT_COLOR_ORDER,
    DEFAULT_DATA_PIN, DEFAULT_STRIP_TYPE, DEFAULT_TIMEZONE, SCHEMA_VERSION,
};

fn digit(groups: &[&[(u16, u16)]; 7]) -> Digit {
    let range = |index: usize| {
        groups[index]
            .iter()
            .map(|&(start, end)| PixelRange {
                start,
                end,
                reversed: false,
            })
            .collect()
    };
    Digit {
        a: range(0),
        b: range(1),
        c: range(2),
        d: range(3),
        e: range(4),
        f: range(5),
        g: range(6),
    }
}

fn profile(hostname: &str, count: u16, digits: [Digit; 4], colon: Vec<PixelRange>) -> Config {
    Config {
        version: SCHEMA_VERSION,
        hostname: hostname.into(),
        timezone: DEFAULT_TIMEZONE.into(),
        strip: Strip {
            pixel_count: count,
            data_pin: DEFAULT_DATA_PIN,
            strip_type: DEFAULT_STRIP_TYPE,
            color_order: DEFAULT_COLOR_ORDER,
            color_gamma_tenths: DEFAULT_COLOR_GAMMA_TENTHS,
            digits,
            colon,
        },
        calibration_confirmed: false,
        calibrated_ceiling: 10,
        minimum_brightness: 2,
        startup_brightness: 2,
        default_brightness: 2,
        default_animation: AnimationConfig::solid(Color::new(255, 0, 0)),
        default_preset: None,
        presets: vec![],
        schedule: vec![],
    }
}

pub fn bedroom() -> Config {
    let values = [
        [4, 7, 24, 37, 23, 6, 21],
        [3, 9, 26, 36, 25, 8, 20],
        [1, 12, 29, 34, 28, 11, 18],
        [0, 14, 31, 33, 30, 13, 17],
    ];
    let digits = values.map(|v| {
        let ranges = v.map(|n| {
            vec![PixelRange {
                start: n,
                end: n,
                reversed: false,
            }]
        });
        let [a, b, c, d, e, f, g] = ranges;
        Digit {
            a,
            b,
            c,
            d,
            e,
            f,
            g,
        }
    });
    profile(
        "bedroom-clock.local",
        38,
        digits,
        vec![
            PixelRange {
                start: 10,
                end: 10,
                reversed: false,
            },
            PixelRange {
                start: 27,
                end: 27,
                reversed: false,
            },
        ],
    )
}

pub fn living_room() -> Config {
    let digits = [
        digit(&[
            &[(102, 105), (114, 117)],
            &[(98, 101), (118, 121)],
            &[(134, 137), (138, 141)],
            &[(130, 133), (142, 145)],
            &[(126, 129), (146, 149)],
            &[(106, 109), (110, 113)],
            &[(122, 125), (150, 153)],
        ]),
        digit(&[
            &[(72, 75), (84, 87)],
            &[(68, 71), (88, 91)],
            &[(164, 167), (168, 171)],
            &[(160, 163), (172, 175)],
            &[(156, 159), (176, 179)],
            &[(76, 79), (80, 83)],
            &[(92, 95), (180, 183)],
        ]),
        digit(&[
            &[(34, 37), (46, 49)],
            &[(30, 33), (50, 53)],
            &[(202, 205), (206, 209)],
            &[(198, 201), (210, 213)],
            &[(194, 197), (214, 217)],
            &[(38, 41), (42, 45)],
            &[(54, 57), (218, 221)],
        ]),
        digit(&[
            &[(4, 7), (16, 19)],
            &[(0, 3), (20, 23)],
            &[(232, 235), (236, 239)],
            &[(228, 231), (240, 243)],
            &[(224, 227), (244, 247)],
            &[(8, 11), (12, 15)],
            &[(24, 27), (248, 251)],
        ]),
    ];
    profile(
        "livingroom-clock.local",
        252,
        digits,
        vec![
            PixelRange {
                start: 60,
                end: 65,
                reversed: false,
            },
            PixelRange {
                start: 186,
                end: 191,
                reversed: false,
            },
        ],
    )
}
