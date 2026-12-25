use super::{Emphasis, Rgb};

pub(crate) const DIM_STRENGTH: f32 = 0.55;

pub(super) fn decode_emphasis(code: u32) -> Emphasis {
    match code {
        1 => Emphasis::Highlight,
        2 => Emphasis::Dim,
        3 => Emphasis::Keep,
        4 => Emphasis::Hidden,
        _ => Emphasis::Normal,
    }
}

pub(super) fn emphasis_code(emphasis: Emphasis) -> u32 {
    match emphasis {
        Emphasis::Normal => 0,
        Emphasis::Highlight => 1,
        Emphasis::Dim => 2,
        Emphasis::Keep => 3,
        Emphasis::Hidden => 4,
    }
}

fn lightness([color_r, color_g, color_b]: Rgb) -> f32 {
    let linear = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let (r, g, b) = (linear(color_r), linear(color_g), linear(color_b));
    let l = (0.4122 * r + 0.5363 * g + 0.0514 * b).max(0.0).cbrt();
    let m = (0.2119 * r + 0.6807 * g + 0.1074 * b).max(0.0).cbrt();
    let s = (0.0883 * r + 0.2817 * g + 0.6290 * b).max(0.0).cbrt();
    0.2105 * l + 0.7936 * m - 0.0041 * s
}

pub(crate) fn dim(color: Rgb, ground: Rgb, selected: bool) -> Rgb {
    if selected {
        return color;
    }
    let mixed = std::array::from_fn(|i| ground[i] + (color[i] - ground[i]) * DIM_STRENGTH);
    let base = lightness(ground);
    let visible = |rgb| (lightness(rgb) - base).abs() >= 0.12;
    if visible(mixed) {
        return mixed;
    }
    let pole = if base > 0.5 { 0.0 } else { 1.0 };
    let toward = |t: f32| mixed.map(|v| v + (pole - v) * t);
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..12 {
        let mid = (lo + hi) * 0.5;
        if visible(toward(mid)) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    toward(hi)
}

pub(crate) fn dim_ink(color: Rgb, ground: Rgb) -> Rgb {
    let mixed = dim(color, ground, false);
    std::array::from_fn(|i| ground[i] + (mixed[i] - ground[i]) / DIM_STRENGTH)
}

pub(super) fn tint_pair(rgba: [f32; 4], ground: Rgb) -> [[f32; 4]; 2] {
    let [r, g, b, a] = rgba;
    if a == 0.0 {
        return [rgba, rgba];
    }
    let [r, g, b] = dim_ink([r / a, g / a, b / a], ground);
    [rgba, [r * a, g * a, b * a, a]]
}
