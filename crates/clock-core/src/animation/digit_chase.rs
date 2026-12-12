use crate::animation::{
    blend_normalized, Animation, FrameContext, ParamDef, ParamType, ParamValue, ResolvedParams,
};
use crate::config::Color;
use crate::geometry::{DigitGlyph, PixelLocation, Segment};

pub struct DigitChase;

const PARAMS: &[ParamDef] = &[
    ParamDef {
        key: "base_color",
        label: "Base color",
        kind: ParamType::Color,
        default: ParamValue::Color(Color::new(0, 68, 255)),
    },
    ParamDef {
        key: "chase_color",
        label: "Chase color",
        kind: ParamType::Color,
        default: ParamValue::Color(Color::new(255, 0, 0)),
    },
    ParamDef {
        key: "tail",
        label: "Tail length",
        kind: ParamType::Integer { min: 10, max: 90 },
        default: ParamValue::Integer(30),
    },
];

// Each step in a numeral path is (segment, reversed):
// reversed = false traverses segment_pos 0 -> 65535 (A/G/D: L->R, F/B/E/C: T->B)
// reversed = true traverses segment_pos 65535 -> 0 (A/G/D: R->L, F/B/E/C: B->T)
type Step = (Segment, bool);

// Ordered segment traversal paths per numeral 0..=9:
// - 0: clockwise around perimeter starting at top-left (A -> B -> C -> D rev -> E rev -> F rev)
// - 9: starts at bottom and climbs around the loop (D -> C rev -> B rev -> A rev -> F -> G)
fn glyph_path(glyph: DigitGlyph) -> &'static [Step] {
    match glyph {
        DigitGlyph::Blank => &[],
        DigitGlyph::Hyphen => &[(Segment::G, false)],
        DigitGlyph::Numeral(0) => &[
            (Segment::A, false),
            (Segment::B, false),
            (Segment::C, false),
            (Segment::D, true),
            (Segment::E, true),
            (Segment::F, true),
        ],
        DigitGlyph::Numeral(1) => &[(Segment::B, false), (Segment::C, false)],
        DigitGlyph::Numeral(2) => &[
            (Segment::A, false),
            (Segment::B, false),
            (Segment::G, true),
            (Segment::E, false),
            (Segment::D, false),
        ],
        DigitGlyph::Numeral(3) => &[
            (Segment::A, false),
            (Segment::B, false),
            (Segment::G, true),
            (Segment::C, false),
            (Segment::D, true),
        ],
        DigitGlyph::Numeral(4) => &[
            (Segment::F, false),
            (Segment::G, false),
            (Segment::B, false),
            (Segment::C, false),
        ],
        DigitGlyph::Numeral(5) => &[
            (Segment::A, true),
            (Segment::F, false),
            (Segment::G, false),
            (Segment::C, false),
            (Segment::D, true),
        ],
        DigitGlyph::Numeral(6) => &[
            (Segment::A, true),
            (Segment::F, false),
            (Segment::E, false),
            (Segment::D, false),
            (Segment::C, true),
            (Segment::G, true),
        ],
        DigitGlyph::Numeral(7) => &[
            (Segment::A, false),
            (Segment::B, false),
            (Segment::C, false),
        ],
        DigitGlyph::Numeral(8) => &[
            (Segment::A, false),
            (Segment::B, false),
            (Segment::G, true),
            (Segment::E, false),
            (Segment::D, false),
            (Segment::C, true),
            (Segment::G, true),
            (Segment::F, true),
        ],
        DigitGlyph::Numeral(9) => &[
            (Segment::D, false),
            (Segment::C, true),
            (Segment::B, true),
            (Segment::A, true),
            (Segment::F, false),
            (Segment::G, false),
        ],
        DigitGlyph::Numeral(_) => &[],
    }
}

// Phase units spent traversing one segment. At speed = 50 (50_000/s), ~0.36s per segment.
const STEP_SPAN: u64 = 18_000;
const SEG_UNITS: u64 = 65_536;

fn chase_intensity(pos: u64, head: u64, total_span: u64, tail_span: u64) -> u16 {
    let behind = (head + total_span - pos) % total_span;
    if behind >= tail_span {
        return 0;
    }
    (((tail_span - behind) * 65_535) / tail_span) as u16
}

impl Animation for DigitChase {
    fn id(&self) -> &'static str {
        "digit_chase"
    }

    fn name(&self) -> &'static str {
        "Digit chase"
    }

    fn params(&self) -> &'static [ParamDef] {
        PARAMS
    }

    fn render(&self, ctx: &FrameContext<'_>, params: &ResolvedParams, out: &mut [Color]) {
        let base_color = params.color(0);
        let chase_color = params.color(1);
        let tail_pct = params.integer(2) as u64;

        // Trace the colon between the hour and minute digits.
        let colon_steps = if ctx.colon_lit {
            if ctx
                .geometry
                .pixels
                .iter()
                .any(|pixel| matches!(pixel.location, PixelLocation::Colon { dot: 1, .. }))
            {
                2
            } else {
                1
            }
        } else {
            0
        };
        let mut digit_offsets = [0u64; 4];
        let mut total_steps = 0u64;
        let mut colon_offset = 0;
        for (digit_idx, &glyph) in ctx.digits.iter().enumerate() {
            if digit_idx == 2 {
                colon_offset = total_steps;
                total_steps += colon_steps;
            }
            digit_offsets[digit_idx] = total_steps;
            total_steps += glyph_path(glyph).len() as u64;
        }
        if total_steps == 0 {
            return;
        }

        let total_span = total_steps * SEG_UNITS;
        let loop_span = total_steps * STEP_SPAN;
        let head = ((ctx.phase % loop_span) * SEG_UNITS) / STEP_SPAN;
        // The tail may overlap the preceding digit or colon.
        let tail_span = ((tail_pct * SEG_UNITS * 5) / 100)
            .max(1)
            .min(total_span.saturating_sub(1).max(1));

        for (i, (pixel, &lit)) in out.iter_mut().zip(ctx.mask).enumerate() {
            if !lit {
                continue;
            }
            match ctx.geometry.pixels[i].location {
                PixelLocation::Digit {
                    digit,
                    segment,
                    segment_pos,
                } => {
                    let digit_idx = usize::from(digit);
                    let path = glyph_path(ctx.digits[digit_idx]);
                    let mut intensity = 0;
                    for (step_idx, &(seg, reversed)) in path.iter().enumerate() {
                        if seg != segment {
                            continue;
                        }
                        let local_pos = if reversed {
                            65_535 - u64::from(segment_pos)
                        } else {
                            u64::from(segment_pos)
                        };
                        let track_pos =
                            (digit_offsets[digit_idx] + step_idx as u64) * SEG_UNITS + local_pos;
                        intensity =
                            intensity.max(chase_intensity(track_pos, head, total_span, tail_span));
                    }
                    *pixel = blend_normalized(base_color, chase_color, intensity);
                }
                PixelLocation::Colon { dot, .. } => {
                    let track_pos = (colon_offset + u64::from(dot)) * SEG_UNITS + SEG_UNITS / 2;
                    let intensity = chase_intensity(track_pos, head, total_span, tail_span);
                    *pixel = blend_normalized(base_color, chase_color, intensity);
                }
                PixelLocation::Spare => {}
            }
        }
    }
}
