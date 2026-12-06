use crate::animation::{
    Animation, FrameContext, ParamDef, ParamType, ParamValue, ResolvedParams, DIRECTIONS, RAINBOW,
};
use crate::config::Color;

pub struct ColorLoop;

const PARAMS: &[ParamDef] = &[
    ParamDef {
        key: "spread",
        label: "Spread",
        kind: ParamType::Integer { min: 0, max: 100 },
        default: ParamValue::Integer(0),
    },
    ParamDef {
        key: "direction",
        label: "Direction",
        kind: ParamType::Enum {
            options: DIRECTIONS,
        },
        default: ParamValue::Integer(0),
    },
    ParamDef {
        key: "colors",
        label: "Colors",
        kind: ParamType::Gradient,
        default: ParamValue::Gradient(RAINBOW),
    },
];

impl Animation for ColorLoop {
    fn id(&self) -> &'static str {
        "color_loop"
    }

    fn name(&self) -> &'static str {
        "Color loop"
    }

    fn params(&self) -> &'static [ParamDef] {
        PARAMS
    }

    fn render(&self, ctx: &FrameContext<'_>, params: &ResolvedParams, out: &mut [Color]) {
        // At speed = 50, phase advances 50_000/s. Dividing by 250 gives 200 hue steps/s (~7.7s full loop).
        let base_hue = (ctx.phase / 250) % 1536;
        let spread = params.integer(0) as u64;
        let direction = params.integer(1);
        let gradient = params.gradient(2);
        for (i, (pixel, &lit)) in out.iter_mut().zip(ctx.mask).enumerate() {
            if !lit {
                continue;
            }
            let info = ctx.geometry.pixels[i];
            let axis = match direction {
                0 => u64::from(info.x),         // left -> right
                1 => 65535 - u64::from(info.x), // right -> left
                2 => 65535 - u64::from(info.y), // bottom -> top
                _ => u64::from(info.y),         // top -> bottom
            };
            // spread = 100 maps full display span across one complete 1536-step hue cycle.
            // Subtracting spatial_offset moves a given hue forward along `axis` as `base_hue` increases.
            let spatial_offset = ((axis * spread * 1536) / (65535 * 100)) % 1536;
            let hue = ((base_hue + 1536 - spatial_offset) % 1536) as u16;
            *pixel = gradient.color_at(hue);
        }
    }
}
