use crate::config::{PixelRange, Strip};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Segment {
    A,
    B,
    C,
    D,
    E,
    F,
    G,
}

impl Segment {
    pub const ALL: [Self; 7] = [
        Self::A,
        Self::B,
        Self::C,
        Self::D,
        Self::E,
        Self::F,
        Self::G,
    ];

    pub const fn index(self) -> usize {
        match self {
            Self::A => 0,
            Self::B => 1,
            Self::C => 2,
            Self::D => 3,
            Self::E => 4,
            Self::F => 5,
            Self::G => 6,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DigitGlyph {
    Blank,
    Numeral(u8),
    Hyphen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelLocation {
    Digit {
        digit: u8,
        segment: Segment,
        /// 0..=65535 along canonical segment direction (L->R for A/G/D, T->B for F/B/E/C).
        segment_pos: u16,
    },
    Colon {
        /// 0 = first/upper dot, 1 = second/lower dot.
        dot: u8,
        dot_pos: u16,
    },
    Spare,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelInfo {
    pub index: u16,
    pub location: PixelLocation,
    /// Normalized 0..=65535 left-to-right across the display.
    pub x: u16,
    /// Normalized 0..=65535 top-to-bottom across the display.
    pub y: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayGeometry {
    pub pixels: Vec<PixelInfo>,
}

// Canonical 2D coordinates in display space (matching preview proportions):
// Display span: X in [0, 222], Y in [0, 66]
// Digit width = 36, digit height = 66
// Digit X origins: [0, 50, 136, 186], Colon center X = 111
const DISPLAY_WIDTH: f64 = 222.0;
const DISPLAY_HEIGHT: f64 = 66.0;
const DIGIT_XS: [f64; 4] = [0.0, 50.0, 136.0, 186.0];
const COLON_X: f64 = 111.0;
const COLON_YS: [f64; 2] = [21.0, 45.0];

// Canonical segment endpoints within a 36x66 digit box: ((x0, y0), (x1, y1))
// Horizontal (A, G, D): left -> right; Vertical (F, B, E, C): top -> bottom.
fn segment_endpoints(segment: Segment) -> ((f64, f64), (f64, f64)) {
    match segment {
        Segment::A => ((5.0, 2.0), (31.0, 2.0)),
        Segment::B => ((33.5, 5.0), (33.5, 31.0)),
        Segment::C => ((33.5, 35.0), (33.5, 61.0)),
        Segment::D => ((5.0, 64.0), (31.0, 64.0)),
        Segment::E => ((2.5, 35.0), (2.5, 61.0)),
        Segment::F => ((2.5, 5.0), (2.5, 31.0)),
        Segment::G => ((5.0, 33.0), (31.0, 33.0)),
    }
}

fn norm_u16(value: f64, span: f64) -> u16 {
    ((value / span).clamp(0.0, 1.0) * 65535.0).round() as u16
}

fn lane_fraction(step: usize, count: usize, reversed: bool) -> f64 {
    let raw = if count <= 1 {
        0.5
    } else {
        (step as f64 + 0.5) / (count as f64)
    };
    if reversed {
        1.0 - raw
    } else {
        raw
    }
}

fn populate_range_on_segment(
    pixels: &mut [PixelInfo],
    digit_index: u8,
    segment: Segment,
    range: PixelRange,
) {
    let count = usize::from(range.end - range.start) + 1;
    let ((x0, y0), (x1, y1)) = segment_endpoints(segment);
    let dx = DIGIT_XS[usize::from(digit_index)];
    for (step, pixel) in (range.start..=range.end).enumerate() {
        let t = lane_fraction(step, count, range.reversed);
        let x = dx + x0 + (x1 - x0) * t;
        let y = y0 + (y1 - y0) * t;
        let segment_pos = (t * 65535.0).round().clamp(0.0, 65535.0) as u16;
        pixels[usize::from(pixel)] = PixelInfo {
            index: pixel,
            location: PixelLocation::Digit {
                digit: digit_index,
                segment,
                segment_pos,
            },
            x: norm_u16(x, DISPLAY_WIDTH),
            y: norm_u16(y, DISPLAY_HEIGHT),
        };
    }
}

impl DisplayGeometry {
    pub fn from_strip(strip: &Strip) -> Self {
        let count = usize::from(strip.pixel_count);
        let mut pixels = (0..count)
            .map(|i| PixelInfo {
                index: i as u16,
                location: PixelLocation::Spare,
                x: 0,
                y: 0,
            })
            .collect::<Vec<_>>();

        for (digit_idx, digit) in strip.digits.iter().enumerate() {
            for (segment, ranges) in Segment::ALL.into_iter().zip(digit.segments()) {
                for &range in ranges {
                    populate_range_on_segment(&mut pixels, digit_idx as u8, segment, range);
                }
            }
        }

        let colon_len = strip.colon.len();
        for (group_idx, &range) in strip.colon.iter().enumerate() {
            let dot = if colon_len == 2 {
                group_idx as u8
            } else if colon_len <= 1 {
                0
            } else {
                u8::from(group_idx >= colon_len / 2)
            };
            let cy = COLON_YS[usize::from(dot)];
            let len = usize::from(range.end - range.start) + 1;
            for (step, pixel) in (range.start..=range.end).enumerate() {
                let t = lane_fraction(step, len, range.reversed);
                let dot_pos = (t * 65535.0).round().clamp(0.0, 65535.0) as u16;
                pixels[usize::from(pixel)] = PixelInfo {
                    index: pixel,
                    location: PixelLocation::Colon { dot, dot_pos },
                    x: norm_u16(COLON_X, DISPLAY_WIDTH),
                    y: norm_u16(cy, DISPLAY_HEIGHT),
                };
            }
        }

        Self { pixels }
    }
}
