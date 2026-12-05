use crate::animation::{
    blend_normalized, Animation, FrameContext, ParamDef, ParamType, ParamValue, ResolvedParams,
    DIRECTIONS,
};
use crate::config::Color;

pub struct Wipe;

const PARAMS: &[ParamDef] = &[
    ParamDef {
        key: "color_a",
        label: "Color A",
        kind: ParamType::Color,
        default: ParamValue::Color(Color::new(0, 255, 0)),
    },
    ParamDef {
        key: "color_b",
        label: "Color B",
        kind: ParamType::Color,
        default: ParamValue::Color(Color::new(0, 0, 255)),
    },
    ParamDef {
        key: "direction",
        label: "Direction",
        kind: ParamType::Enum { options: DIRECTIONS },
        default: ParamValue::Integer(0),
    },
];

// Full two-pass wipe cycle in phase units. At speed = 50 (50_000/s), one full cycle is ~4s.
const CYCLE_SPAN: u64 = 200_000;
const HALF_CYCLE: u64 = CYCLE_SPAN / 2;
const EDGE_WIDTH: i64 = 12_000;

impl Animation for Wipe {
    fn id(&self) -> &'static str {
        "wipe"
    }

    fn name(&self) -> &'static str {
        "Wipe"
    }

    fn params(&self) -> &'static [ParamDef] {
        PARAMS
    }

    fn render(&self, ctx: &FrameContext<'_>, params: &ResolvedParams, out: &mut [Color]) {
        let color_a = params.color(0);
        let color_b = params.color(1);
        let direction = params.integer(2);

        let pos = ctx.phase % CYCLE_SPAN;
        let (from_color, to_color, pass_pos) = if pos < HALF_CYCLE {
            (color_a, color_b, pos)
        } else {
            (color_b, color_a, pos - HALF_CYCLE)
        };

        // Sweep front from -EDGE_WIDTH to 65535 + EDGE_WIDTH so both ends fully settle.
        let travel = 65535 + EDGE_WIDTH * 2;
        let front = -EDGE_WIDTH + ((pass_pos as i64 * travel) / HALF_CYCLE as i64);

        for (i, (pixel, &lit)) in out.iter_mut().zip(ctx.mask).enumerate() {
            if !lit {
                continue;
            }
            let info = ctx.geometry.pixels[i];
            let axis = match direction {
                0 => i64::from(info.x),             // left -> right
                1 => 65535 - i64::from(info.x),     // right -> left
                2 => 65535 - i64::from(info.y),     // bottom -> top
                _ => i64::from(info.y),             // top -> bottom
            };
            // Smooth transition across [front - EDGE_WIDTH/2, front + EDGE_WIDTH/2]
            let delta = front - axis;
            let blend = if delta <= -EDGE_WIDTH / 2 {
                0u16
            } else if delta >= EDGE_WIDTH / 2 {
                u16::MAX
            } else {
                (((delta + EDGE_WIDTH / 2) * 65535) / EDGE_WIDTH) as u16
            };
            *pixel = blend_normalized(from_color, to_color, blend);
        }
    }
}
