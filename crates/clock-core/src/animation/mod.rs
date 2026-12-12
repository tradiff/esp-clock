mod color_loop;
mod digit_chase;
mod orbit;
mod palettes;
mod ripple;
mod signal_bloom;
mod solid;
mod wipe;

use crate::config::{Color, Result};
use crate::geometry::{DigitGlyph, DisplayGeometry};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub use palettes::{GradientPalette, GRADIENT_PALETTES};

pub const MAX_ANIMATION_PARAMS: usize = 8;
pub const MIN_SPEED: u8 = 1;
pub const MAX_SPEED: u8 = 100;
pub const DEFAULT_SPEED: u8 = 50;

pub const STARTUP_ANIMATION_ID: &str = "wipe";
pub const STARTUP_SPEED: u8 = 50;
pub const STARTUP_SPREAD: i32 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamType {
    Color,
    Gradient,
    ColorList,
    Integer { min: i32, max: i32 },
    Enum { options: &'static [EnumOption] },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct EnumOption {
    pub value: i32,
    pub label: &'static str,
}

const DIRECTIONS: &[EnumOption] = &[
    EnumOption {
        value: 0,
        label: "Right",
    },
    EnumOption {
        value: 1,
        label: "Left",
    },
    EnumOption {
        value: 2,
        label: "Up",
    },
    EnumOption {
        value: 3,
        label: "Down",
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ParamValue {
    Color(Color),
    Gradient(Gradient),
    ColorList(ColorList),
    Integer(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<Color>", into = "Vec<Color>")]
pub struct ColorList {
    colors: [Color; 7],
    len: u8,
}

impl TryFrom<Vec<Color>> for ColorList {
    type Error = &'static str;

    fn try_from(input: Vec<Color>) -> std::result::Result<Self, Self::Error> {
        if !(1..=7).contains(&input.len()) {
            return Err("color list requires 1 to 7 colors");
        }
        if input.iter().any(|color| !color.is_normalized()) {
            return Err("list colors must have a channel at 255");
        }
        let mut colors = [Color::new(255, 255, 255); 7];
        colors[..input.len()].copy_from_slice(&input);
        Ok(Self {
            colors,
            len: input.len() as u8,
        })
    }
}

impl From<ColorList> for Vec<Color> {
    fn from(list: ColorList) -> Self {
        list.colors().to_vec()
    }
}

impl ColorList {
    pub fn colors(&self) -> &[Color] {
        &self.colors[..usize::from(self.len)]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GradientStop {
    pub position: u8,
    pub color: Color,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "GradientInput", into = "GradientInput")]
pub struct Gradient {
    stops: [GradientStop; 7],
    len: u8,
    palette: Option<usize>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum GradientInput {
    Palette { palette: String },
    Stops { stops: Vec<GradientStop> },
}

impl TryFrom<GradientInput> for Gradient {
    type Error = &'static str;

    fn try_from(input: GradientInput) -> std::result::Result<Self, Self::Error> {
        let stops = match input {
            GradientInput::Palette { palette } => {
                let index = GRADIENT_PALETTES
                    .iter()
                    .position(|definition| definition.id == palette)
                    .ok_or("unknown gradient palette")?;
                return Ok(Self {
                    palette: Some(index),
                    ..GRADIENT_PALETTES[index].gradient
                });
            }
            GradientInput::Stops { stops } => stops,
        };
        if !(2..=7).contains(&stops.len()) {
            return Err("gradient requires 2 to 7 stops");
        }
        if stops.iter().any(|s| s.position > 100)
            || (stops.first().is_some_and(|s| s.position == 0)
                && stops.last().is_some_and(|s| s.position == 100))
        {
            return Err(
                "gradient positions must be 0 to 100, with only one stop at the loop boundary",
            );
        }
        if stops.windows(2).any(|s| s[0].position >= s[1].position) {
            return Err("gradient positions must be strictly increasing");
        }
        if stops.iter().any(|s| !s.color.is_normalized()) {
            return Err("gradient colors must have a channel at 255");
        }
        let mut storage = [GradientStop {
            position: 0,
            color: Color::new(255, 0, 0),
        }; 7];
        storage[..stops.len()].copy_from_slice(&stops);
        Ok(Self {
            stops: storage,
            len: stops.len() as u8,
            palette: None,
        })
    }
}

impl From<Gradient> for GradientInput {
    fn from(gradient: Gradient) -> Self {
        match gradient.palette {
            Some(index) => Self::Palette {
                palette: GRADIENT_PALETTES[index].id.into(),
            },
            None => Self::Stops {
                stops: gradient.stops[..gradient.len as usize].to_vec(),
            },
        }
    }
}

pub const RAINBOW: Gradient = {
    const INDEX: usize = 0;
    assert!(
        matches!(GRADIENT_PALETTES[INDEX].id.as_bytes(), b"rainbow"),
        "Rainbow must be first in the palette catalog"
    );
    Gradient {
        palette: Some(INDEX),
        ..GRADIENT_PALETTES[INDEX].gradient
    }
};

impl Gradient {
    const fn from_stops(input: &[(u8, u32)]) -> Self {
        assert!(input.len() >= 2 && input.len() <= 7);
        let mut gradient = Self {
            stops: [GradientStop {
                position: 0,
                color: Color::new(255, 0, 0),
            }; 7],
            len: input.len() as u8,
            palette: None,
        };
        let mut i = 0;
        while i < input.len() {
            let (position, hex) = input[i];
            let color = Color::new((hex >> 16) as u8, (hex >> 8) as u8, hex as u8);
            assert!(position < 100 && (i == 0 || input[i - 1].0 < position));
            assert!(hex <= 0xFFFFFF && (color.r == 255 || color.g == 255 || color.b == 255));
            gradient.stops[i] = GradientStop { position, color };
            i += 1;
        }
        gradient
    }

    pub fn color_at(self, position: u16) -> Color {
        let stops = &self.stops[..self.len as usize];
        let position = u32::from(position % 1536) * 100;
        let next = stops
            .iter()
            .position(|s| u32::from(s.position) * 1536 > position)
            .unwrap_or(0);
        let prev = (next + stops.len() - 1) % stops.len();
        let start = i64::from(stops[prev].position) * 1536;
        let mut end = i64::from(stops[next].position) * 1536;
        let mut at = i64::from(position);
        if next == 0 {
            end += 100 * 1536;
        }
        if at < start {
            at += 100 * 1536;
        }
        let t = ((at - start) * 65535 / (end - start)) as u16;
        blend_normalized(stops[prev].color, stops[next].color, t)
    }
}

impl ParamValue {
    pub fn as_color(self) -> Option<Color> {
        match self {
            Self::Color(c) => Some(c),
            _ => None,
        }
    }

    pub fn as_integer(self) -> Option<i32> {
        match self {
            Self::Integer(n) => Some(n),
            _ => None,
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

    pub fn gradient(&self, index: usize) -> Gradient {
        match self.values[index] {
            ParamValue::Gradient(gradient) => gradient,
            _ => panic!("expected gradient param"),
        }
    }

    pub fn color_list(&self, index: usize) -> ColorList {
        match self.values[index] {
            ParamValue::ColorList(colors) => colors,
            _ => panic!("expected color list param"),
        }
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

    fn render(&self, ctx: &FrameContext<'_>, params: &ResolvedParams, out: &mut [Color]);
}

pub static ANIMATIONS: &[&dyn Animation] = &[
    &solid::Solid,
    &wipe::Wipe,
    &color_loop::ColorLoop,
    &digit_chase::DigitChase,
    &orbit::Orbit,
    &ripple::Ripple,
    &signal_bloom::SignalBloom,
];

pub fn find(id: &str) -> Option<&'static dyn Animation> {
    ANIMATIONS.iter().copied().find(|a| a.id() == id)
}

pub fn startup_animation() -> (&'static dyn Animation, ResolvedParams) {
    let animation = &wipe::Wipe;
    let defs = animation.params();
    let mut values = [ParamValue::Integer(0); MAX_ANIMATION_PARAMS];
    for (value, def) in values.iter_mut().zip(defs) {
        *value = if def.key == "spread" {
            ParamValue::Integer(STARTUP_SPREAD)
        } else {
            def.default
        };
    }
    (
        animation,
        ResolvedParams {
            values,
            len: defs.len(),
        },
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
                (ParamType::Gradient, ParamValue::Gradient(_)) => {}
                (ParamType::ColorList, ParamValue::ColorList(_)) => {}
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
                        return Err(format!(
                            "invalid value for animation parameter '{}'",
                            def.key
                        ));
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
                    ParamType::Gradient => ParamMeta {
                        key: def.key,
                        label: def.label,
                        kind: "gradient",
                        min: None,
                        max: None,
                        options: None,
                        default: def.default,
                    },
                    ParamType::ColorList => ParamMeta {
                        key: def.key,
                        label: def.label,
                        kind: "color_list",
                        min: Some(1),
                        max: Some(7),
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
