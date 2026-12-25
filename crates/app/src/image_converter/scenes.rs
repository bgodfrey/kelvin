use kelvin_engine::bitmap2component::image::SourceImage;

use crate::shell::{State, View};

pub(super) fn logo() -> SourceImage {
    let (w, h) = (192_i32, 144_i32);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = (f64::from(x) - 96.0, f64::from(y) - 72.0);
            let distance = (dx * dx + dy * dy).sqrt();
            let ring = (46.0..60.0).contains(&distance);
            let bar = (30..42).contains(&(x - y / 3).rem_euclid(192)) && distance < 46.0;
            let dot = (dx - 18.0).powi(2) + (dy + 14.0).powi(2) < 49.0;
            let level: u8 = if ring || bar || dot { 24 } else { (200 + x * 50 / w) as u8 };
            rgba.extend_from_slice(&[level, level, level, 255]);
        }
    }
    SourceImage::from_rgba(w, h, 300, 300, rgba, false)
}

pub fn open(s: &mut State) {
    s.set_view(View::Board);
    s.open_image_converter();
}

pub fn loaded(s: &mut State) {
    open(s);
    s.image_converter_history = ["C:/boards/logo.png", "C:/boards/badge-front.jpg", "C:/boards/silk-art.bmp"].map(String::from).into();
    s.image_converter_load_image(std::path::Path::new("logo.png"), logo());
}

pub fn footprint(s: &mut State) {
    loaded(s);
    s.image_converter_format(super::Format::Footprint);
    s.image_converter_unit(1);
    s.image_converter_threshold(62);
}

pub fn greyscale(s: &mut State) {
    loaded(s);
    s.image_converter_tab(super::Tab::Greyscale);
    s.image_converter_negative();
}
