use crate::animation::{
    Animation, FrameContext, ParamDef, ParamType, ParamValue, ResolvedParams, RAINBOW,
};
use crate::config::Color;

pub struct Ripple;

impl Animation for Ripple {
    fn id(&self) -> &'static str {
        "ripple"
    }

    fn name(&self) -> &'static str {
        "Ripple"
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
        let gradient = params.gradient(0);
        let time = ctx.phase as f64 / 50_000.0;
        for (i, (pixel, &lit)) in out.iter_mut().zip(ctx.mask).enumerate() {
            if !lit {
                continue;
            }
            let info = ctx.geometry.pixels[i];
            let x = f64::from(info.x) / 65535.0;
            let y = f64::from(info.y) / 65535.0;
            let first = ((x - 0.2) * 2.0).hypot(y - 0.25);
            let second = ((x - 0.8) * 2.0).hypot(y - 0.75);
            let wave = (first * 9.0 - time).sin() * (second * 7.0 - time * 0.7).cos();
            let position = ((wave + 1.0) * 0.5 * 1535.0) as u16;
            *pixel = gradient.color_at(position);
        }
    }
}
