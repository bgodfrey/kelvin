// Port of KiCad 10.0.8 qa/tests/pcbnew/pcb_io/easyedapro/test_easyedapro_import.cpp.

use super::sch_sheet::symbol_picture;

fn picture_line(bytes: &[u8]) -> serde_json::Value {
    serde_json::json!(["OBJ", "id", 0, 0.0, 0.0, 20.0, 10.0, 0, 0, format!("data:image/png;base64,{}", crate::sch::items::base64_encode(bytes))])
}

#[test]
fn a_symbol_picture_that_is_not_svg_becomes_polygons_and_one_that_cannot_be_read_gives_none() {
    let image = image::RgbImage::from_fn(2, 1, |x, _| if x == 0 { image::Rgb([255, 0, 0]) } else { image::Rgb([0, 0, 255]) });
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).expect("the PNG is written");
    let mut symbol = crate::sch::lib_symbol::LibSymbol::new("S");
    symbol_picture(&picture_line(&png.into_inner()), &mut symbol).expect("the picture is read");
    assert_eq!(symbol.items.len(), 2);
    let mut empty = crate::sch::lib_symbol::LibSymbol::new("S");
    symbol_picture(&picture_line(b"not a picture"), &mut empty).expect("an unreadable picture is skipped");
    assert!(empty.items.is_empty());
}
