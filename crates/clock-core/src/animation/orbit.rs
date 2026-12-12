use crate::animation::{
    Animation, EnumOption, FrameContext, ParamDef, ParamType, ParamValue, ResolvedParams, RAINBOW,
};
use crate::config::Color;

pub struct Orbit;

impl Animation for Orbit {
    fn id(&self) -> &'static str {
        "orbit"
    }

    fn name(&self) -> &'static str {
        "Orbit"
    }

    fn params(&self) -> &'static [ParamDef] {
        &[
            ParamDef {
                key: "gradient",
                label: "Gradient",
                kind: ParamType::Gradient,
                default: ParamValue::Gradient(RAINBOW),
            },
            ParamDef {
                key: "direction",
                label: "Direction",
                kind: ParamType::Enum {
                    options: &[
                        EnumOption {
                            value: 0,
                            label: "Counterclockwise",
                        },
                        EnumOption {
                            value: 1,
                            label: "Clockwise",
                        },
                    ],
                },
                default: ParamValue::Integer(0),
            },
        ]
    }

    fn render(&self, ctx: &FrameContext<'_>, params: &ResolvedParams, out: &mut [Color]) {
        let gradient = params.gradient(0);
        // At speed 50 the wheel completes a rotation in about 18 seconds.
        let phase = (ctx.phase / 592) % 1536;
        let phase = if params.integer(1) == 1 {
            (1536 - phase) % 1536
        } else {
            phase
        };
        for (i, (pixel, &lit)) in out.iter_mut().zip(ctx.mask).enumerate() {
            if !lit {
                continue;
            }
            let info = ctx.geometry.pixels[i];
            let x = (f64::from(info.x) - 32767.5) * 2.3;
            let y = f64::from(info.y) - 32767.5;
            let angle = (y.atan2(x) / std::f64::consts::TAU).rem_euclid(1.0);
            let position = ((angle * 1536.0) as u64 + phase) % 1536;
            *pixel = gradient.color_at(position as u16);
        }
    }
}
