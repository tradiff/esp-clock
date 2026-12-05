use crate::animation::{Animation, FrameContext, ParamDef, ParamType, ParamValue, ResolvedParams};
use crate::config::Color;

pub struct Solid;

const PARAMS: &[ParamDef] = &[ParamDef {
    key: "color",
    label: "Color",
    kind: ParamType::Color,
    default: ParamValue::Color(Color::new(255, 0, 0)),
}];

impl Animation for Solid {
    fn id(&self) -> &'static str {
        "solid"
    }

    fn name(&self) -> &'static str {
        "Solid"
    }

    fn params(&self) -> &'static [ParamDef] {
        PARAMS
    }

    fn render(&self, ctx: &FrameContext<'_>, params: &ResolvedParams, out: &mut [Color]) {
        let color = params.color(0);
        for (pixel, &lit) in out.iter_mut().zip(ctx.mask) {
            if lit {
                *pixel = color;
            }
        }
    }
}
