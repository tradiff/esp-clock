use crate::animation::{
    normalize_color, startup_animation, Animation, AnimationConfig, FrameContext, ResolvedParams,
    STARTUP_ANIMATION_ID, STARTUP_SPEED,
};
use crate::config::{
    Color, Config, PixelRange, ValidatedConfig, MAX_BRIGHTNESS, MIN_BRIGHTNESS,
    MIN_RAW_BRIGHTNESS,
};
use crate::geometry::{DigitGlyph, DisplayGeometry};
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
    let mut glyphs = [DigitGlyph::Blank; 4];
    fill_display_mask(config, time, fault, &mut mask, &mut glyphs).then_some(mask)
}

fn fill_display_mask(
    config: &Config,
    time: Option<(u8, u8)>,
    fault: bool,
    mask: &mut Vec<bool>,
    glyphs: &mut [DigitGlyph; 4],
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
                    glyphs[index] = DigitGlyph::Blank;
                    continue;
                }
                glyphs[index] = DigitGlyph::Numeral(value);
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
            for (index, digit) in config.strip.digits.iter().enumerate() {
                glyphs[index] = DigitGlyph::Hyphen;
                include(mask, &digit.g);
            }
            if fault {
                include(mask, &config.strip.colon);
            }
        }
    }
    true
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
    assert!(scale(FAULT_ORANGE, MIN_RAW_BRIGHTNESS).g > 0);
    assert!(scale(FAULT_ORANGE, MIN_RAW_BRIGHTNESS - 1).g == 0);
};

/// Invalid inputs fail off. Brightness above 100 is clamped.
/// Unknown time always uses startup brightness and the startup color_loop animation.
pub fn render(
    config: &Config,
    time: Option<(u8, u8)>,
    brightness: u8,
    animation: &AnimationConfig,
    phase: u64,
    fault: bool,
) -> Vec<Color> {
    let mut frame = vec![OFF; usize::from(config.strip.pixel_count)];
    let Ok(validated) = ValidatedConfig::try_new(config.clone()) else {
        return frame;
    };
    let geometry = DisplayGeometry::from_strip(&validated.strip);
    let mut mask = Vec::new();
    let mut colon = Vec::new();
    let lut = build_gamma_lut(validated.strip.color_gamma_tenths);
    let (active_anim, resolved) = if time.is_none() {
        startup_animation()
    } else {
        let Ok(resolved) = animation.resolve() else {
            return frame;
        };
        resolved
    };
    render_with_buffers(
        &validated,
        &geometry,
        time,
        brightness,
        active_anim,
        &resolved,
        phase,
        fault,
        &lut,
        &mut mask,
        &mut colon,
        &mut frame,
    );
    frame
}

#[allow(clippy::too_many_arguments)]
fn render_with_buffers(
    config: &ValidatedConfig,
    geometry: &DisplayGeometry,
    time: Option<(u8, u8)>,
    brightness: u8,
    animation: &dyn Animation,
    params: &ResolvedParams,
    phase: u64,
    fault: bool,
    gamma_lut: &[u8; 256],
    mask: &mut Vec<bool>,
    colon: &mut Vec<bool>,
    frame: &mut Vec<Color>,
) {
    let config = config.config();
    frame.clear();
    frame.resize(usize::from(config.strip.pixel_count), OFF);
    let mut glyphs = [DigitGlyph::Blank; 4];
    if !fill_display_mask(config, time, fault, mask, &mut glyphs) {
        return;
    }
    let level = if time.is_none() {
        config.startup_brightness
    } else {
        brightness
    };
    if level < MIN_BRIGHTNESS {
        return;
    }
    let level = level.min(MAX_BRIGHTNESS);
    let span = u16::from(config.calibrated_ceiling - config.minimum_brightness);
    let brightness = config.minimum_brightness
        + ((u16::from(level - MIN_BRIGHTNESS) * span + 49) / 99) as u8;
    let colon_lit = time.is_some() || fault;
    let ctx = FrameContext {
        geometry,
        mask,
        digits: glyphs,
        colon_lit,
        phase,
    };
    animation.render(&ctx, params, frame);
    if fault {
        colon.clear();
        colon.resize(frame.len(), false);
        include(colon, &config.strip.colon);
    }
    for (index, pixel) in frame.iter_mut().enumerate() {
        if mask[index] {
            let color = if fault && colon[index] {
                FAULT_ORANGE
            } else {
                // Defense-in-depth: enforce normalized nonblack color before gamma and scaling.
                let normalized = normalize_color(*pixel).unwrap_or(Color::new(255, 255, 255));
                apply_gamma_lut(normalized, gamma_lut)
            };
            *pixel = scale(color, brightness);
        } else {
            *pixel = OFF;
        }
    }
}

#[derive(Default)]
pub struct DisplayRenderer {
    current: Vec<Color>,
    mask: Vec<bool>,
    colon: Vec<bool>,
    gamma_cache: Option<(u8, [u8; 256])>,
    geometry_cache: Option<(u64, DisplayGeometry)>,
    phase: u64,
    active_animation_id: Option<String>,
    last_sent: Option<Vec<Color>>,
}

impl DisplayRenderer {
    pub fn reset(&mut self) {
        self.last_sent = None;
    }

    pub fn next_frame(
        &mut self,
        config: &ValidatedConfig,
        config_epoch: u64,
        time: Option<(u8, u8)>,
        selection: Option<&Selection>,
        dt_ms: u32,
        fault: bool,
    ) -> Option<&[Color]> {
        let (active_anim, resolved, speed, anim_key_id) = if time.is_none() {
            let (anim, params) = startup_animation();
            (anim, params, STARTUP_SPEED, STARTUP_ANIMATION_ID)
        } else {
            let anim_cfg = selection.map_or(&config.default_animation, |s| &s.animation);
            let Ok((anim, params)) = anim_cfg.resolve() else {
                self.current.clear();
                self.current.resize(usize::from(config.strip.pixel_count), OFF);
                return (self.last_sent.as_ref() != Some(&self.current)).then_some(&self.current);
            };
            (anim, params, anim_cfg.speed, anim_cfg.id.as_str())
        };

        if self.active_animation_id.as_deref() != Some(anim_key_id) {
            self.active_animation_id = Some(anim_key_id.into());
            self.phase = 0;
        } else {
            self.phase = self.phase.wrapping_add(u64::from(dt_ms) * u64::from(speed));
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

        let needs_geometry = self
            .geometry_cache
            .as_ref()
            .is_none_or(|(cached_epoch, _)| *cached_epoch != config_epoch);
        if needs_geometry {
            self.geometry_cache = Some((config_epoch, DisplayGeometry::from_strip(&config.strip)));
        }
        let geometry = &self.geometry_cache.as_ref().expect("geometry cached").1;

        let brightness = selection.map_or(config.startup_brightness, |s| s.brightness);
        render_with_buffers(
            config,
            geometry,
            time,
            brightness,
            active_anim,
            &resolved,
            self.phase,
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

    pub fn commit(&mut self) {
        match &mut self.last_sent {
            Some(previous) => previous.clone_from(&self.current),
            None => self.last_sent = Some(self.current.clone()),
        }
    }
}
