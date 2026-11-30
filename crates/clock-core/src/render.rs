use crate::config::{Animation, Color, Config, PixelRange, ValidatedConfig, MIN_BRIGHTNESS};
use crate::schedule::Selection;

pub const OFF: Color = Color::new(0, 0, 0);
pub const FAULT_ORANGE: Color = Color::new(255, 128, 0);

const SEG_A: u8 = 1 << 0;
const SEG_B: u8 = 1 << 1;
const SEG_C: u8 = 1 << 2;
const SEG_D: u8 = 1 << 3;
const SEG_E: u8 = 1 << 4;
const SEG_F: u8 = 1 << 5;
const SEG_G: u8 = 1 << 6;

const DIGITS: [u8; 10] = [
    SEG_A | SEG_B | SEG_C | SEG_D | SEG_E | SEG_F,
    SEG_B | SEG_C,
    SEG_A | SEG_B | SEG_D | SEG_E | SEG_G,
    SEG_A | SEG_B | SEG_C | SEG_D | SEG_G,
    SEG_B | SEG_C | SEG_F | SEG_G,
    SEG_A | SEG_C | SEG_D | SEG_F | SEG_G,
    SEG_A | SEG_C | SEG_D | SEG_E | SEG_F | SEG_G,
    SEG_A | SEG_B | SEG_C,
    SEG_A | SEG_B | SEG_C | SEG_D | SEG_E | SEG_F | SEG_G,
    SEG_A | SEG_B | SEG_C | SEG_D | SEG_F | SEG_G,
];

fn include(mask: &mut [bool], ranges: &[PixelRange]) {
    for range in ranges {
        for pixel in range.start..=range.end {
            mask[usize::from(pixel)] = true;
        }
    }
}

/// Returns no mask for invalid configuration or invalid local time.
pub fn display_mask(config: &Config, time: Option<(u8, u8)>, fault: bool) -> Option<Vec<bool>> {
    config.validate().ok()?;
    let mut mask = Vec::new();
    fill_display_mask(config, time, fault, &mut mask).then_some(mask)
}

fn fill_display_mask(
    config: &Config,
    time: Option<(u8, u8)>,
    fault: bool,
    mask: &mut Vec<bool>,
) -> bool {
    mask.clear();
    mask.resize(usize::from(config.strip.pixel_count), false);
    match time {
        Some((hour, minute)) if hour < 24 && minute < 60 => {
            let hour = match hour % 12 {
                0 => 12,
                n => n,
            };
            let values = [hour / 10, hour % 10, minute / 10, minute % 10];
            for (index, (digit, value)) in config.strip.digits.iter().zip(values).enumerate() {
                if index == 0 && value == 0 {
                    continue;
                }
                for (segment, ranges) in digit.segments().into_iter().enumerate() {
                    if DIGITS[usize::from(value)] & (1 << segment) != 0 {
                        include(mask, ranges);
                    }
                }
            }
            include(mask, &config.strip.colon);
        }
        Some(_) => return false,
        None => {
            for digit in &config.strip.digits {
                include(mask, &digit.g);
            }
            if fault {
                include(mask, &config.strip.colon);
            }
        }
    }
    true
}

fn moving_color(pixel: usize, tick: u64) -> Color {
    let hue = ((pixel as u64 * 17 + tick % 1536) % 1536) as u16;
    let x = (hue % 256) as u8;
    match hue / 256 {
        0 => Color::new(255, x, 0),
        1 => Color::new(255 - x, 255, 0),
        2 => Color::new(0, 255, x),
        3 => Color::new(0, 255 - x, 255),
        4 => Color::new(x, 0, 255),
        _ => Color::new(255, 0, 255 - x),
    }
}

fn gamma_channel(value: u8, gamma_tenths: u8) -> u8 {
    if gamma_tenths <= 10 || value == 0 || value == 255 {
        return value;
    }
    let normalized = f64::from(value) / 255.0;
    let corrected = normalized.powf(f64::from(gamma_tenths) / 10.0) * 255.0;
    corrected.round().clamp(0.0, 255.0) as u8
}

fn build_gamma_lut(gamma_tenths: u8) -> [u8; 256] {
    let mut lut = [0u8; 256];
    for (i, entry) in lut.iter_mut().enumerate() {
        *entry = gamma_channel(i as u8, gamma_tenths);
    }
    lut
}

fn apply_gamma_lut(color: Color, lut: &[u8; 256]) -> Color {
    Color::new(
        lut[usize::from(color.r)],
        lut[usize::from(color.g)],
        lut[usize::from(color.b)],
    )
}

const fn scale(color: Color, brightness: u8) -> Color {
    let b = brightness as u16;
    Color::new(
        ((color.r as u16 * b) / 255) as u8,
        ((color.g as u16 * b) / 255) as u8,
        ((color.b as u16 * b) / 255) as u8,
    )
}

const _: () = {
    assert!(scale(FAULT_ORANGE, MIN_BRIGHTNESS).g > 0);
    assert!(scale(FAULT_ORANGE, MIN_BRIGHTNESS - 1).g == 0);
};

/// Invalid inputs fail off. A requested brightness above the ceiling is clamped.
/// Unknown time always uses startup brightness and the moving startup animation.
pub fn render(
    config: &Config,
    time: Option<(u8, u8)>,
    brightness: u8,
    animation: &Animation,
    tick: u64,
    fault: bool,
) -> Vec<Color> {
    let mut frame = vec![OFF; usize::from(config.strip.pixel_count)];
    let Ok(validated) = ValidatedConfig::try_new(config.clone()) else {
        return frame;
    };
    let mut mask = Vec::new();
    let mut colon = Vec::new();
    let lut = build_gamma_lut(validated.strip.color_gamma_tenths);
    render_with_buffers(
        &validated, time, brightness, animation, tick, fault, &lut, &mut mask, &mut colon,
        &mut frame,
    );
    frame
}

#[allow(clippy::too_many_arguments)]
fn render_with_buffers(
    config: &ValidatedConfig,
    time: Option<(u8, u8)>,
    brightness: u8,
    animation: &Animation,
    tick: u64,
    fault: bool,
    gamma_lut: &[u8; 256],
    mask: &mut Vec<bool>,
    colon: &mut Vec<bool>,
    frame: &mut Vec<Color>,
) {
    let config = config.config();
    frame.clear();
    frame.resize(usize::from(config.strip.pixel_count), OFF);
    if !fill_display_mask(config, time, fault, mask) {
        return;
    }
    let brightness = if time.is_none() {
        config.startup_brightness
    } else {
        if brightness < config.minimum_brightness || animation.validate().is_err() {
            return;
        }
        brightness.min(config.calibrated_ceiling)
    };
    if fault {
        colon.clear();
        colon.resize(frame.len(), false);
        include(colon, &config.strip.colon);
    }
    let solid_color = match animation {
        Animation::Solid { color } => apply_gamma_lut(*color, gamma_lut),
    };
    for (index, pixel) in frame.iter_mut().enumerate() {
        if mask[index] {
            let color = if fault && colon[index] {
                FAULT_ORANGE
            } else if time.is_none() {
                apply_gamma_lut(moving_color(index, tick), gamma_lut)
            } else {
                solid_color
            };
            *pixel = scale(color, brightness);
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct FrameKey {
    config_epoch: u64,
    time: (u8, u8),
    selection: Option<Selection>,
    fault: bool,
}

#[derive(Default)]
pub struct DisplayRenderer {
    current: Vec<Color>,
    mask: Vec<bool>,
    colon: Vec<bool>,
    gamma_cache: Option<(u8, [u8; 256])>,
    last_sent: Option<Vec<Color>>,
    last_static_key: Option<FrameKey>,
}

impl DisplayRenderer {
    pub fn reset(&mut self) {
        self.last_sent = None;
        self.last_static_key = None;
    }

    pub fn next_frame(
        &mut self,
        config: &ValidatedConfig,
        config_epoch: u64,
        time: Option<(u8, u8)>,
        selection: Option<&Selection>,
        tick: u64,
        fault: bool,
    ) -> Option<&[Color]> {
        if let Some(local) = time {
            if self.last_static_key.as_ref().is_some_and(|key| {
                key.config_epoch == config_epoch
                    && key.time == local
                    && key.fault == fault
                    && key.selection.as_ref() == selection
            }) {
                return None;
            }
        }
        let gamma_tenths = config.strip.color_gamma_tenths;
        let lut = match &self.gamma_cache {
            Some((cached, lut)) if *cached == gamma_tenths => *lut,
            _ => {
                let lut = build_gamma_lut(gamma_tenths);
                self.gamma_cache = Some((gamma_tenths, lut));
                lut
            }
        };
        let brightness = selection.map_or(config.startup_brightness, |s| s.brightness);
        let animation = selection.map_or(&config.default_animation, |s| &s.animation);
        render_with_buffers(
            config,
            time,
            brightness,
            animation,
            tick,
            fault,
            &lut,
            &mut self.mask,
            &mut self.colon,
            &mut self.current,
        );
        if self.last_sent.as_ref() == Some(&self.current) {
            return None;
        }
        Some(&self.current)
    }

    pub fn commit(
        &mut self,
        config_epoch: u64,
        time: Option<(u8, u8)>,
        selection: Option<&Selection>,
        fault: bool,
    ) {
        match &mut self.last_sent {
            Some(previous) => previous.clone_from(&self.current),
            None => self.last_sent = Some(self.current.clone()),
        }
        self.last_static_key = time.map(|local| FrameKey {
            config_epoch,
            time: local,
            selection: selection.cloned(),
            fault,
        });
    }
}
