mod color_loop;
mod digit_chase;
mod solid;
mod wipe;

use crate::config::{Color, Result};
use crate::geometry::{DigitGlyph, DisplayGeometry};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MAX_ANIMATION_PARAMS: usize = 8;
pub const MIN_SPEED: u8 = 1;
pub const MAX_SPEED: u8 = 100;
pub const DEFAULT_SPEED: u8 = 50;

pub const STARTUP_ANIMATION_ID: &str = "color_loop";
pub const STARTUP_SPEED: u8 = 50;
pub const STARTUP_SPREAD: i32 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamType {
    Color,
    Integer { min: i32, max: i32 },
    Enum { options: &'static [EnumOption] },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct EnumOption {
    pub value: i32,
    pub label: &'static str,
}

const DIRECTIONS: &[EnumOption] = &[
    EnumOption { value: 0, label: "Right" },
    EnumOption { value: 1, label: "Left" },
    EnumOption { value: 2, label: "Up" },
    EnumOption { value: 3, label: "Down" },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ParamValue {
    Color(Color),
    Integer(i32),
}

impl ParamValue {
    pub fn as_color(self) -> Option<Color> {
        match self {
            Self::Color(c) => Some(c),
            Self::Integer(_) => None,
        }
    }

    pub fn as_integer(self) -> Option<i32> {
        match self {
            Self::Integer(n) => Some(n),
            Self::Color(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParamDef {
    pub key: &'static str,
    pub label: &'static str,
    pub kind: ParamType,
    pub default: ParamValue,
}

#[derive(Clone, Copy, Debug)]
pub struct ResolvedParams {
    values: [ParamValue; MAX_ANIMATION_PARAMS],
    len: usize,
}

impl ResolvedParams {
    pub fn from_slice(items: &[ParamValue]) -> Self {
        let mut values = [ParamValue::Integer(0); MAX_ANIMATION_PARAMS];
        let len = items.len().min(MAX_ANIMATION_PARAMS);
        values[..len].copy_from_slice(&items[..len]);
        Self { values, len }
    }

    pub fn color(&self, index: usize) -> Color {
        debug_assert!(index < self.len);
        self.values[index].as_color().expect("expected color param")
    }

    pub fn integer(&self, index: usize) -> i32 {
        debug_assert!(index < self.len);
        self.values[index]
            .as_integer()
            .expect("expected integer param")
    }
}

pub struct FrameContext<'a> {
    pub geometry: &'a DisplayGeometry,
    pub mask: &'a [bool],
    pub digits: [DigitGlyph; 4],
    pub colon_lit: bool,
    /// Monotonic speed-scaled animation phase (wrapping u64).
    /// At speed = 50, advances by 50_000 units per second.
    pub phase: u64,
}

pub trait Animation: Sync {
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn params(&self) -> &'static [ParamDef];

    fn validate_params(&self, _params: &ResolvedParams) -> Result<()> {
        Ok(())
    }

    fn render(&self, ctx: &FrameContext<'_>, params: &ResolvedParams, out: &mut [Color]);
}

pub static ANIMATIONS: &[&dyn Animation] = &[
    &solid::Solid,
    &color_loop::ColorLoop,
    &wipe::Wipe,
    &digit_chase::DigitChase,
];

pub fn find(id: &str) -> Option<&'static dyn Animation> {
    ANIMATIONS.iter().copied().find(|a| a.id() == id)
}

pub fn startup_animation() -> (&'static dyn Animation, ResolvedParams) {
    (
        &color_loop::ColorLoop,
        ResolvedParams::from_slice(&[
            ParamValue::Integer(STARTUP_SPREAD),
            ParamValue::Integer(0),
        ]),
    )
}

fn default_speed() -> u8 {
    DEFAULT_SPEED
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimationConfig {
    pub id: String,
    #[serde(default = "default_speed")]
    pub speed: u8,
    #[serde(default)]
    pub params: BTreeMap<String, ParamValue>,
}

impl AnimationConfig {
    pub fn solid(color: Color) -> Self {
        let mut params = BTreeMap::new();
        params.insert("color".into(), ParamValue::Color(color));
        Self {
            id: "solid".into(),
            speed: DEFAULT_SPEED,
            params,
        }
    }

    pub fn default_for(animation: &dyn Animation) -> Self {
        let mut params = BTreeMap::new();
        for def in animation.params() {
            params.insert(def.key.into(), def.default);
        }
        Self {
            id: animation.id().into(),
            speed: DEFAULT_SPEED,
            params,
        }
    }

    pub fn resolve(&self) -> Result<(&'static dyn Animation, ResolvedParams)> {
        let animation = find(&self.id).ok_or_else(|| format!("unknown animation '{}'", self.id))?;
        if !(MIN_SPEED..=MAX_SPEED).contains(&self.speed) {
            return Err(format!(
                "animation speed must be between {MIN_SPEED} and {MAX_SPEED}"
            ));
        }
        let defs = animation.params();
        if defs.len() > MAX_ANIMATION_PARAMS || self.params.len() > MAX_ANIMATION_PARAMS {
            return Err("too many animation parameters".into());
        }
        if self.params.len() != defs.len() {
            return Err("animation parameters do not match definition".into());
        }
        let mut resolved = [ParamValue::Integer(0); MAX_ANIMATION_PARAMS];
        for (i, def) in defs.iter().enumerate() {
            let Some(&value) = self.params.get(def.key) else {
                return Err(format!("missing animation parameter '{}'", def.key));
            };
            match (def.kind, value) {
                (ParamType::Color, ParamValue::Color(color)) => {
                    if !color.is_normalized() {
                        return Err(format!(
                            "animation color parameter '{}' must have a channel at 255",
                            def.key
                        ));
                    }
                }
                (ParamType::Integer { min, max }, ParamValue::Integer(n)) => {
                    if !(min..=max).contains(&n) {
                        return Err(format!(
                            "animation parameter '{}' must be between {min} and {max}",
                            def.key
                        ));
                    }
                }
                (ParamType::Enum { options }, ParamValue::Integer(n)) => {
                    if !options.iter().any(|option| option.value == n) {
                        return Err(format!("invalid value for animation parameter '{}'", def.key));
                    }
                }
                _ => {
                    return Err(format!(
                        "invalid type for animation parameter '{}'",
                        def.key
                    ));
                }
            }
            resolved[i] = value;
        }
        let params = ResolvedParams {
            values: resolved,
            len: defs.len(),
        };
        animation.validate_params(&params)?;
        Ok((animation, params))
    }

    pub fn validate(&self) -> Result<()> {
        self.resolve().map(|_| ())
    }
}

#[derive(Serialize)]
pub struct ParamMeta {
    pub key: &'static str,
    pub label: &'static str,
    #[serde(rename = "type")]
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<&'static [EnumOption]>,
    pub default: ParamValue,
}

#[derive(Serialize)]
pub struct AnimationMeta {
    pub id: &'static str,
    pub name: &'static str,
    pub params: Vec<ParamMeta>,
}

pub fn catalog() -> Vec<AnimationMeta> {
    ANIMATIONS
        .iter()
        .map(|animation| AnimationMeta {
            id: animation.id(),
            name: animation.name(),
            params: animation
                .params()
                .iter()
                .map(|def| match def.kind {
                    ParamType::Color => ParamMeta {
                        key: def.key,
                        label: def.label,
                        kind: "color",
                        min: None,
                        max: None,
                        options: None,
                        default: def.default,
                    },
                    ParamType::Integer { min, max } => ParamMeta {
                        key: def.key,
                        label: def.label,
                        kind: "integer",
                        min: Some(min),
                        max: Some(max),
                        options: None,
                        default: def.default,
                    },
                    ParamType::Enum { options } => ParamMeta {
                        key: def.key,
                        label: def.label,
                        kind: "enum",
                        min: None,
                        max: None,
                        options: Some(options),
                        default: def.default,
                    },
                })
                .collect(),
        })
        .collect()
}

/// Converts a hue in `0..1536` to a normalized RGB color (max channel is always 255).
pub fn hue_to_rgb(hue: u16) -> Color {
    let hue = hue % 1536;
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

/// Scales a nonblack RGB color so its maximum channel is 255.
pub fn normalize_color(color: Color) -> Option<Color> {
    let max = color.r.max(color.g).max(color.b);
    if max == 0 {
        return None;
    }
    if max == 255 {
        return Some(color);
    }
    let m = u32::from(max);
    let scale = |c: u8| ((u32::from(c) * 255 + m / 2) / m).min(255) as u8;
    Some(Color::new(scale(color.r), scale(color.g), scale(color.b)))
}

/// Linearly blends two normalized RGB colors (`t` in `0..=65535`) and renormalizes
/// so max(r, g, b) == 255 (never dips brightness or quantizes to black).
pub fn blend_normalized(a: Color, b: Color, t: u16) -> Color {
    if t == 0 {
        return normalize_color(a).unwrap_or(Color::new(255, 255, 255));
    }
    if t == u16::MAX {
        return normalize_color(b).unwrap_or(Color::new(255, 255, 255));
    }
    let t32 = u32::from(t);
    let inv = u32::from(u16::MAX) - t32;
    let lerp = |ca: u8, cb: u8| ((u32::from(ca) * inv + u32::from(cb) * t32 + 32767) / 65535) as u8;
    let mixed = Color::new(lerp(a.r, b.r), lerp(a.g, b.g), lerp(a.b, b.b));
    normalize_color(mixed).unwrap_or(Color::new(255, 255, 255))
}
