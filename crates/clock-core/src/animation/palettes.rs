use super::Gradient;
use serde::Serialize;

#[derive(Serialize)]
pub struct GradientPalette {
    pub id: &'static str,
    pub name: &'static str,
    pub gradient: Gradient,
}

pub const GRADIENT_PALETTES: &[GradientPalette] = &[
    GradientPalette {
        id: "rainbow",
        name: "Rainbow",
        gradient: Gradient::from_stops(&[
            (0, 0xFF0000),
            (17, 0xFFFF00),
            (33, 0x00FF00),
            (50, 0x00FFFF),
            (67, 0x0000FF),
            (83, 0xFF00FF),
        ]),
    },
    GradientPalette {
        id: "sunset",
        name: "Sunset",
        gradient: Gradient::from_stops(&[
            (0, 0x8000FF),
            (20, 0xFF0088),
            (40, 0xFF4400),
            (60, 0xFFBB00),
            (80, 0xFF1E44),
        ]),
    },
    GradientPalette {
        id: "fire",
        name: "Fire",
        gradient: Gradient::from_stops(&[(0, 0xFF0000), (33, 0xFF5500), (67, 0xFFFF00)]),
    },
    GradientPalette {
        id: "candlelight",
        name: "Candlelight",
        gradient: Gradient::from_stops(&[(0, 0xFFE8B0), (33, 0xFFAA33), (67, 0xFF6611)]),
    },
    GradientPalette {
        id: "ocean",
        name: "Ocean",
        gradient: Gradient::from_stops(&[
            (0, 0x0044FF),
            (25, 0x00AAFF),
            (50, 0x00FFFF),
            (75, 0x00FF99),
        ]),
    },
    GradientPalette {
        id: "aurora",
        name: "Aurora",
        gradient: Gradient::from_stops(&[
            (0, 0x00FF88),
            (20, 0x00FFFF),
            (40, 0x4400FF),
            (60, 0xAA00FF),
            (80, 0x0088FF),
        ]),
    },
    GradientPalette {
        id: "forest",
        name: "Forest",
        gradient: Gradient::from_stops(&[(0, 0x00FF44), (33, 0x88FF00), (67, 0x00CCFF)]),
    },
    GradientPalette {
        id: "ice",
        name: "Ice",
        gradient: Gradient::from_stops(&[(0, 0x0088FF), (33, 0x66DDFF), (67, 0xFFFFFF)]),
    },
    GradientPalette {
        id: "synthwave",
        name: "Synthwave",
        gradient: Gradient::from_stops(&[(0, 0xFF0088), (33, 0x7700FF), (67, 0x00EEFF)]),
    },
    GradientPalette {
        id: "candy",
        name: "Candy",
        gradient: Gradient::from_stops(&[(0, 0xFF66CC), (33, 0xAA88FF), (67, 0x66DDFF)]),
    },
];
