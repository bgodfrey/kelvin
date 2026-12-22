use rune::{Color, oklch};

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
