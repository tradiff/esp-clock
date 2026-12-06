use crate::animation::AnimationConfig;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::io;
use std::time::Duration;

pub const SCHEMA_VERSION: u32 = 1;
pub const MAX_JSON_BYTES: usize = 32 * 1024;
pub const MAX_PIXELS: usize = 512;
pub const MAX_PRESETS: usize = 32;
pub const MAX_RULES: usize = 128;
pub const MAX_RANGES_PER_GROUP: usize = 32;
pub const MAX_NAME_BYTES: usize = 64;
pub const MIN_BRIGHTNESS: u8 = 1;
pub const MAX_BRIGHTNESS: u8 = 100;
pub const MIN_RAW_BRIGHTNESS: u8 = 2;
pub const DEFAULT_DATA_PIN: u8 = 17;
pub const DEFAULT_STRIP_TYPE: StripType = StripType::Ws2812;
pub const DEFAULT_COLOR_ORDER: ColorOrder = ColorOrder::Grb;
pub const DEFAULT_TIMEZONE: &str = "MST7MDT,M3.2.0/2,M11.1.0/2";
pub const DEFAULT_LIVE_STATE_DEBOUNCE: Duration = Duration::from_secs(3);

/// Configuration proven valid at a load or mutation seam.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedConfig(Config);

impl ValidatedConfig {
    pub fn try_new(config: Config) -> Result<Self> {
        config.validate()?;
        Ok(Self(config))
    }

    pub fn config(&self) -> &Config {
        &self.0
    }

    pub fn raw_brightness(&self, level: u8) -> u8 {
        let level = level.clamp(MIN_BRIGHTNESS, MAX_BRIGHTNESS);
        let span = u16::from(self.calibrated_ceiling - self.minimum_brightness);
        self.minimum_brightness + ((u16::from(level - MIN_BRIGHTNESS) * span + 49) / 99) as u8
    }
}

impl std::ops::Deref for ValidatedConfig {
    type Target = Config;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Color {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub fn is_normalized(self) -> bool {
        self.r.max(self.g).max(self.b) == 255
    }

    pub fn parse_hex(value: &str) -> Result<Self> {
        if value.len() != 7 || !value.starts_with('#') || !value.is_ascii() {
            return Err("expected #RRGGBB".into());
        }
        let n = u32::from_str_radix(&value[1..], 16).map_err(|e| e.to_string())?;
        Ok(Self::new((n >> 16) as u8, (n >> 8) as u8, n as u8))
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b))
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Self::parse_hex(&value).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "PixelRangeInput")]
pub struct PixelRange {
    pub start: u16,
    pub end: u16,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PixelRangeInput {
    start: u16,
    end: u16,
    #[serde(default)]
    reversed: bool,
}

impl From<PixelRangeInput> for PixelRange {
    fn from(input: PixelRangeInput) -> Self {
        let (start, end) = if input.reversed {
            (input.end, input.start)
        } else {
            (input.start, input.end)
        };
        Self { start, end }
    }
}

impl PixelRange {
    pub fn bounds(self) -> std::ops::RangeInclusive<u16> {
        self.start.min(self.end)..=self.start.max(self.end)
    }

    pub fn pixel_count(self) -> usize {
        usize::from(self.start.abs_diff(self.end)) + 1
    }
}

pub type Colon = [Vec<PixelRange>; 2];

pub(crate) fn split_colon_ranges(mut ranges: Vec<PixelRange>) -> Colon {
    let split = (ranges.len() / 2).max(1).min(ranges.len());
    let lower = ranges.split_off(split);
    [ranges, lower]
}

pub(crate) fn deserialize_colon<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Colon, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Input {
        Segments(Colon),
        Legacy(Vec<PixelRange>),
    }
    Ok(match Input::deserialize(deserializer)? {
        Input::Segments(segments) => segments,
        // Preserve the implicit dot grouping of configurations already saved on Devices.
        Input::Legacy(ranges) => split_colon_ranges(ranges),
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Digit {
    pub a: Vec<PixelRange>,
    pub b: Vec<PixelRange>,
    pub c: Vec<PixelRange>,
    pub d: Vec<PixelRange>,
    pub e: Vec<PixelRange>,
    pub f: Vec<PixelRange>,
    pub g: Vec<PixelRange>,
}

impl Digit {
    pub fn segments(&self) -> [&[PixelRange]; 7] {
        [
            &self.a, &self.b, &self.c, &self.d, &self.e, &self.f, &self.g,
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum ColorOrder {
    Rgb,
    Rbg,
    Grb,
    Gbr,
    Brg,
    Bgr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StripType {
    Ws2812,
}

pub const DEFAULT_COLOR_GAMMA_TENTHS: u8 = 28;
pub const MIN_COLOR_GAMMA_TENTHS: u8 = 10;
pub const MAX_COLOR_GAMMA_TENTHS: u8 = 40;

fn default_color_gamma_tenths() -> u8 {
    DEFAULT_COLOR_GAMMA_TENTHS
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Strip {
    pub pixel_count: u16,
    #[serde(default = "default_pin")]
    pub data_pin: u8,
    #[serde(default = "default_strip_type")]
    pub strip_type: StripType,
    #[serde(default = "default_color_order")]
    pub color_order: ColorOrder,
    /// Perceptual color gamma multiplied by 10 (e.g. 28 = 2.8, matching WLED; 10 = linear 1.0).
    #[serde(default = "default_color_gamma_tenths")]
    pub color_gamma_tenths: u8,
    pub digits: [Digit; 4],
    #[serde(deserialize_with = "deserialize_colon")]
    pub colon: Colon,
}

fn default_pin() -> u8 {
    DEFAULT_DATA_PIN
}
fn default_strip_type() -> StripType {
    DEFAULT_STRIP_TYPE
}
fn default_color_order() -> ColorOrder {
    DEFAULT_COLOR_ORDER
}
fn default_timezone() -> String {
    DEFAULT_TIMEZONE.into()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    pub name: String,
    pub brightness: u8,
    pub animation: AnimationConfig,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduleRule {
    pub start_minute: u16,
    pub preset: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub version: u32,
    pub hostname: String,
    #[serde(default = "default_timezone")]
    pub timezone: String,
    pub strip: Strip,
    /// Set only after measuring a safe worst-case ceiling on the actual Device.
    pub calibration_confirmed: bool,
    pub calibrated_ceiling: u8,
    /// Minimum safe raw Pixel intensity, independent of the 1–100 Brightness scale.
    pub minimum_brightness: u8,
    pub startup_brightness: u8,
    pub default_brightness: u8,
    pub default_animation: AnimationConfig,
    pub default_preset: Option<String>,
    pub presets: Vec<Preset>,
    pub schedule: Vec<ScheduleRule>,
}

pub fn same_name(a: &str, b: &str) -> bool {
    unicase::UniCase::new(a) == unicase::UniCase::new(b)
}

pub fn clean_name(name: &str) -> Result<String> {
    if name.chars().any(char::is_control) {
        return Err("invalid preset name".into());
    }
    let name = name.trim();
    if name.is_empty() || name.len() > MAX_NAME_BYTES {
        return Err("invalid preset name".into());
    }
    Ok(name.into())
}

struct CountWriter {
    count: usize,
    limit: usize,
}

impl io::Write for CountWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.count = self.count.saturating_add(buf.len());
        if self.count > self.limit {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "configuration JSON too large",
            ));
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Config {
    pub fn from_json(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_JSON_BYTES {
            return Err("configuration JSON too large".into());
        }
        let config: Self = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        config.validate()?;
        Ok(config)
    }

    /// This schema contains no credentials or last-live-state record.
    pub fn export_json(&self) -> Result<Vec<u8>> {
        self.validate_fields()?;
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if bytes.len() > MAX_JSON_BYTES {
            return Err("configuration JSON too large".into());
        }
        Ok(bytes)
    }

    pub fn preset(&self, name: &str) -> Option<&Preset> {
        self.presets.iter().find(|p| same_name(&p.name, name))
    }

    pub fn validate_settings(&self, brightness: u8, animation: &AnimationConfig) -> Result<()> {
        if !(MIN_BRIGHTNESS..=MAX_BRIGHTNESS).contains(&brightness) {
            return Err("brightness must be between 1 and 100".into());
        }
        animation.validate()
    }

    pub fn validate(&self) -> Result<()> {
        self.validate_fields()?;
        let mut sink = CountWriter {
            count: 0,
            limit: MAX_JSON_BYTES,
        };
        serde_json::to_writer(&mut sink, self).map_err(|_| "configuration JSON too large")?;
        Ok(())
    }

    fn validate_fields(&self) -> Result<()> {
        if self.version != SCHEMA_VERSION {
            return Err("unsupported configuration version".into());
        }
        if self.hostname.is_empty()
            || self.hostname.len() > 253
            || self
                .hostname
                .chars()
                .any(|c| c.is_control() || c.is_whitespace())
            || self.timezone.is_empty()
            || self.timezone.len() > 128
            || self.timezone.chars().any(char::is_control)
        {
            return Err("invalid identity or timezone".into());
        }
        if !self.calibration_confirmed
            || self.minimum_brightness < MIN_RAW_BRIGHTNESS
            || self.calibrated_ceiling < self.minimum_brightness
        {
            return Err("brightness calibration not confirmed or invalid".into());
        }
        self.validate_settings(self.startup_brightness, &self.default_animation)?;
        self.validate_settings(self.default_brightness, &self.default_animation)?;
        if self.strip.pixel_count == 0
            || usize::from(self.strip.pixel_count) > MAX_PIXELS
            || !matches!(self.strip.data_pin, 0..=5 | 12..=19 | 21..=23 | 25..=27 | 32..=33)
            || matches!(self.strip.data_pin, 1 | 3)
            || !(MIN_COLOR_GAMMA_TENTHS..=MAX_COLOR_GAMMA_TENTHS)
                .contains(&self.strip.color_gamma_tenths)
        {
            return Err("unsupported strip configuration".into());
        }
        let mut occupied = vec![false; usize::from(self.strip.pixel_count)];
        if self.strip.colon.iter().all(Vec::is_empty) {
            return Err("colon needs at least one range".into());
        }
        for group in self.strip.digits.iter().flat_map(Digit::segments).chain(
            self.strip
                .colon
                .iter()
                .filter(|ranges| !ranges.is_empty())
                .map(Vec::as_slice),
        ) {
            if group.is_empty() || group.len() > MAX_RANGES_PER_GROUP {
                return Err("invalid range group".into());
            }
            for range in group {
                if range.start >= self.strip.pixel_count || range.end >= self.strip.pixel_count {
                    return Err("pixel range out of bounds".into());
                }
                for pixel in range.bounds() {
                    if std::mem::replace(&mut occupied[usize::from(pixel)], true) {
                        return Err("overlapping pixel ranges".into());
                    }
                }
            }
        }
        if self.presets.len() > MAX_PRESETS || self.schedule.len() > MAX_RULES {
            return Err("too many presets or schedule rules".into());
        }
        for (i, preset) in self.presets.iter().enumerate() {
            if clean_name(&preset.name)? != preset.name
                || self.presets[..i]
                    .iter()
                    .any(|p| same_name(&p.name, &preset.name))
            {
                return Err("duplicate or untrimmed preset name".into());
            }
            self.validate_settings(preset.brightness, &preset.animation)?;
        }
        if self
            .default_preset
            .as_deref()
            .is_some_and(|name| self.preset(name).is_none())
        {
            return Err("unknown default preset".into());
        }
        let mut minutes = [false; 1440];
        for rule in &self.schedule {
            if rule.start_minute >= 1440 || self.preset(&rule.preset).is_none() {
                return Err("invalid schedule rule".into());
            }
            if std::mem::replace(&mut minutes[usize::from(rule.start_minute)], true) {
                return Err("duplicate schedule minute".into());
            }
        }
        Ok(())
    }

    /// Create or replace a definition only after whole-candidate validation.
    pub fn put_preset(&mut self, mut preset: Preset, overwrite: bool) -> Result<()> {
        preset.name = clean_name(&preset.name)?;
        let mut candidate = self.clone();
        if let Some(index) = candidate
            .presets
            .iter()
            .position(|p| same_name(&p.name, &preset.name))
        {
            if !overwrite {
                return Err("preset already exists".into());
            }
            let existing = &mut candidate.presets[index];
            existing.brightness = preset.brightness;
            existing.animation = preset.animation;
        } else {
            candidate.presets.push(preset);
        }
        candidate.validate()?;
        *self = candidate;
        Ok(())
    }

    pub fn rename_preset(
        &mut self,
        old: &str,
        new: &str,
        active: &mut Option<String>,
        last: &mut Option<LastLiveState>,
    ) -> Result<()> {
        let new = clean_name(new)?;
        let mut candidate = self.clone();
        let index = candidate
            .presets
            .iter()
            .position(|p| same_name(&p.name, old))
            .ok_or("unknown preset")?;
        if candidate
            .presets
            .iter()
            .enumerate()
            .any(|(i, p)| i != index && same_name(&p.name, &new))
        {
            return Err("preset already exists".into());
        }
        candidate.presets[index].name = new.clone();
        for rule in &mut candidate.schedule {
            if same_name(&rule.preset, old) {
                rule.preset.clone_from(&new);
            }
        }
        if candidate
            .default_preset
            .as_deref()
            .is_some_and(|n| same_name(n, old))
        {
            candidate.default_preset = Some(new.clone());
        }
        candidate.validate()?;
        if active.as_deref().is_some_and(|n| same_name(n, old)) {
            *active = Some(new.clone());
        }
        if let Some(state) = last {
            state.rename_preset(old, &new);
        }
        *self = candidate;
        Ok(())
    }

    pub fn delete_preset(&mut self, name: &str) -> Result<()> {
        if self.schedule.iter().any(|r| same_name(&r.preset, name))
            || self
                .default_preset
                .as_deref()
                .is_some_and(|n| same_name(n, name))
        {
            return Err("preset is referenced".into());
        }
        let mut candidate = self.clone();
        let index = candidate
            .presets
            .iter()
            .position(|p| same_name(&p.name, name))
            .ok_or("unknown preset")?;
        candidate.presets.remove(index);
        candidate.validate()?;
        *self = candidate;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum LastLiveState {
    Preset {
        preset: String,
    },
    AdHoc {
        preset: Option<()>,
        brightness: u8,
        animation: AnimationConfig,
    },
}

impl LastLiveState {
    pub fn from_json(bytes: &[u8], config: &Config) -> Result<Self> {
        if bytes.len() > MAX_JSON_BYTES {
            return Err("live state JSON too large".into());
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Record {
            #[serde(deserialize_with = "required_preset")]
            preset: Option<String>,
            #[serde(default, deserialize_with = "present")]
            brightness: Option<Option<u8>>,
            #[serde(default, deserialize_with = "present")]
            animation: Option<Option<AnimationConfig>>,
        }
        fn required_preset<'de, D: Deserializer<'de>>(
            d: D,
        ) -> std::result::Result<Option<String>, D::Error> {
            Option::<String>::deserialize(d)
        }
        fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
            d: D,
        ) -> std::result::Result<Option<Option<T>>, D::Error> {
            Option::<T>::deserialize(d).map(Some)
        }
        let record: Record = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        let state = match (record.preset, record.brightness, record.animation) {
            (Some(preset), None, None) => Self::Preset { preset },
            (None, Some(Some(brightness)), Some(Some(animation))) => Self::AdHoc {
                preset: None,
                brightness,
                animation,
            },
            _ => return Err("invalid live state fields".into()),
        };
        state.validate(config)?;
        Ok(state)
    }

    pub fn validate(&self, config: &Config) -> Result<()> {
        match self {
            Self::Preset { preset } => config
                .preset(preset)
                .map(|_| ())
                .ok_or_else(|| "unknown live preset".into()),
            Self::AdHoc {
                preset: None,
                brightness,
                animation,
            } => config.validate_settings(*brightness, animation),
            Self::AdHoc { .. } => Err("invalid live state".into()),
        }
    }

    pub fn rename_preset(&mut self, old: &str, new: &str) {
        if let Self::Preset { preset } = self {
            if same_name(preset, old) {
                preset.clear();
                preset.push_str(new);
            }
        }
    }
}

/// Flash writes are acknowledged separately so a failed write stays dirty.
pub struct LiveStateWriter {
    written: Option<LastLiveState>,
    desired: Option<LastLiveState>,
    changed_at: Duration,
    debounce: Duration,
}

impl LiveStateWriter {
    pub fn new(written: Option<LastLiveState>, debounce: Duration) -> Self {
        Self {
            desired: written.clone(),
            written,
            changed_at: Duration::ZERO,
            debounce,
        }
    }

    pub fn update(&mut self, state: LastLiveState, now: Duration) {
        if self.desired.as_ref() == Some(&state) {
            return;
        }
        self.desired = Some(state);
        self.changed_at = now;
    }

    pub fn due(&self, now: Duration) -> Option<&LastLiveState> {
        if self.desired != self.written && now.saturating_sub(self.changed_at) >= self.debounce {
            self.desired.as_ref()
        } else {
            None
        }
    }

    pub fn mark_written(&mut self, state: &LastLiveState) {
        self.sync_written(Some(state.clone()));
    }

    pub fn sync_written(&mut self, state: Option<LastLiveState>) {
        self.written = state;
    }
}
