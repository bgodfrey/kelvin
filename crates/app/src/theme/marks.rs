use rune::{Color, oklch};

pub fn preview_halo(ground: Color) -> Color {
    ground.alpha(0.7)
}

pub fn agent_mark(index: usize) -> Color {
    match index % 6 {
        0 => oklch(0.62, 0.21, 27.0),
        1 => oklch(0.72, 0.17, 55.0),
        2 => oklch(0.85, 0.16, 95.0),
        3 => oklch(0.68, 0.17, 150.0),
        4 => oklch(0.72, 0.12, 220.0),
        _ => oklch(0.6, 0.22, 330.0),
    }
}

pub fn claude_mark() -> Color {
    oklch(0.67, 0.13, 39.0)
}

pub fn agent_mark_halo() -> Color {
    oklch(0.1, 0.0, 0.0).alpha(0.55)
}

pub fn bot(index: usize) -> Color {
    match index {
        0 => oklch(0.55, 0.105, 163.0),
        1 => oklch(0.57, 0.125, 255.0),
        2 => oklch(0.66, 0.125, 78.0),
        3 => oklch(0.63, 0.15, 44.0),
        4 => oklch(0.55, 0.123, 302.0),
        5 => oklch(0.57, 0.1, 206.0),
        _ => oklch(0.46, 0.048, 262.0),
    }
}

pub fn silkscreen() -> Color {
    Color::WHITE
}

pub fn copper() -> Color {
    oklch(0.64, 0.12, 50.0)
}

pub fn assembly_wire(index: usize) -> Color {
    let (l, c, h) =
        [(0.2, 0., 0.), (0.58, 0.21, 26.), (0.55, 0.18, 252.), (0.84, 0.17, 92.), (0.58, 0.16, 148.), (0.97, 0., 0.), (0.7, 0.19, 51.), (0.54, 0.19, 302.)]
            [index];
    oklch(l, c, h)
}
