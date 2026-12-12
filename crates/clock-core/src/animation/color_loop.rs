use crate::animation::{
    Animation, FrameContext, ParamDef, ParamType, ParamValue, ResolvedParams, RAINBOW,
};
use crate::config::Color;

pub struct ColorLoop;

impl Animation for ColorLoop {
    fn id(&self) -> &'static str {
        "color_loop"
    }

    fn name(&self) -> &'static str {
        "Color Loop"
    }

    fn params(&self) -> &'static [ParamDef] {
        &[ParamDef {
            key: "gradient",
            label: "Gradient",
            kind: ParamType::Gradient,
            default: ParamValue::Gradient(RAINBOW),
        }]
    }

    fn render(&self, ctx: &FrameContext<'_>, params: &ResolvedParams, out: &mut [Color]) {
        let color = params
            .gradient(0)
            .color_at(((ctx.phase / 250) % 1536) as u16);
        for (pixel, &lit) in out.iter_mut().zip(ctx.mask) {
            if lit {
                *pixel = color;
            }
        }
    }
}
