use std::path::Path;

use kelvin_engine::bitmap2component::image::SizeUnit;

use super::{Axis, Format, Settings, scenes};
use crate::shell::State;

fn opened() -> State {
    let mut s = State::blank();
    s.open_image_converter();
    s.image_converter_load_image(Path::new("logo.png"), scenes::logo());
    s
}

#[test]
fn the_settings_file_of_kicad_maps_to_the_controls_and_back_and_a_value_out_of_range_keeps_the_default() {
    use kelvin_engine::settings::bitmap2cmp_settings::new_bitmap2cmp_settings;
    let mut config = new_bitmap2cmp_settings().values;
    let kept = Settings::from_config(&config);
    assert_eq!((kept.threshold, kept.negative, kept.format, kept.layer, kept.unit), (50, false, Format::Symbol, 0, SizeUnit::Mm));
    config.units = 1;
    config.threshold = 80;
    config.negative = true;
    config.last_format = 2;
    config.last_layer = 7;
    let read = Settings::from_config(&config);
    assert_eq!((read.threshold, read.negative, read.format, read.layer, read.unit), (80, true, Format::Footprint, 7, SizeUnit::Inch));
    let mut written = new_bitmap2cmp_settings().values;
    read.write_to(&mut written);
    assert_eq!((written.units, written.threshold, written.negative, written.last_format, written.last_layer), (1, 80, true, 2, 7));
    config.units = 9;
    config.last_layer = 99;
    config.last_format = 1;
    let out_of_range = Settings::from_config(&config);
    assert_eq!((out_of_range.unit, out_of_range.layer, out_of_range.format), (SizeUnit::Mm, 0, Format::Symbol));
}

#[test]
fn a_size_that_is_not_a_positive_number_blocks_the_export_and_reset_brings_the_loaded_values_back() {
    let mut s = opened();
    let loaded = s.image_converter.as_ref().unwrap().size_x.text.clone();
    for bad in ["abc", "0", "-4"] {
        s.image_converter.as_mut().unwrap().size_x.replace_text(bad);
        s.image_converter_size_edited(Axis::X);
        assert_eq!(s.image_converter.as_ref().unwrap().size_problem().as_deref(), Some("Enter an output width above 0."), "{bad}");
    }
    s.image_converter_threshold(80);
    s.image_converter_negative();
    s.image_converter_reset();
    let panel = s.image_converter.as_ref().unwrap();
    assert_eq!((panel.settings.threshold, panel.settings.negative), (50, false));
    assert_eq!(panel.size_x.text, loaded);
    assert!(panel.size_problem().is_none());
}
