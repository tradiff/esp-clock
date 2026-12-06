use crate::animation::{
    blend_normalized, Animation, ColorList, FrameContext, ParamDef, ParamType, ParamValue,
    ResolvedParams,
};
use crate::config::Color;

pub struct SignalBloom;

const PULSE_SPAN: u64 = 360_000;
const PULSE_COLORS: ColorList = ColorList {
    colors: [Color::new(255, 80, 0); 7],
    len: 1,
};
const PARAMS: &[ParamDef] = &[
    ParamDef {
        key: "base_color",
        label: "Base color",
        kind: ParamType::Color,
        default: ParamValue::Color(Color::new(128, 0, 255)),
    },
    ParamDef {
        key: "pulse_colors",
        label: "Pulse colors",
        kind: ParamType::ColorList,
        default: ParamValue::ColorList(PULSE_COLORS),
    },
];

impl Animation for SignalBloom {
    fn id(&self) -> &'static str {
        "signal_bloom"
    }

    fn name(&self) -> &'static str {
        "Signal Bloom"
    }

    fn params(&self) -> &'static [ParamDef] {
        PARAMS
    }

    fn render(&self, ctx: &FrameContext<'_>, params: &ResolvedParams, out: &mut [Color]) {
        let base = params.color(0);
        let colors = params.color_list(1);
        let colors = colors.colors();
        let pulse = colors[((ctx.phase / PULSE_SPAN) % colors.len() as u64) as usize];
        let radius = (ctx.phase % PULSE_SPAN) as f64 / PULSE_SPAN as f64 * 1.8;
        for (i, (pixel, &lit)) in out.iter_mut().zip(ctx.mask).enumerate() {
            if !lit {
                continue;
            }
            let info = ctx.geometry.pixels[i];
            let x = (f64::from(info.x) / 65535.0 - 0.5) * 2.2;
            let y = f64::from(info.y) / 65535.0 - 0.5;
            let distance = x.hypot(y);
            let intensity = (-18.0 * (radius - distance).powi(2)).exp();
            *pixel = blend_normalized(base, pulse, (intensity * 65535.0) as u16);
        }
    }
}
