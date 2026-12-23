#[test]
fn a_length_shows_kicad_decimals_for_its_unit() {
    use crate::shell::model::{Units, field_length, length_text};
    assert_eq!(length_text(110_490_000, Units::Mm), "110.4900 mm");
    assert_eq!(length_text(254_000, Units::Mil), "10.00 mil");
    assert_eq!(length_text(25_400_000, Units::Inch), "1.0000 in");
    assert_eq!([field_length(203_200, Units::Mm), field_length(203_200, Units::Mil), field_length(203_200, Units::Inch)], ["0.2032", "8", "0.008"], "a prefilled edit field shows KiCad's full precision");
}
