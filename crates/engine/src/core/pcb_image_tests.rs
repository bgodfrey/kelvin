use serde_json::json;

use crate::pcb::item::Drawing;

use super::pcb_tests::{board, call, footprint};
use super::*;

pub(super) fn png_header(width: u32, height: u32) -> Vec<u8> {
    let image = crate::sch::wx_image::WxImage {
        width: width as usize,
        height: height as usize,
        rgb: vec![200; width as usize * height as usize * 3],
        alpha: Some(vec![255; width as usize * height as usize]),
        mask: None,
        palette: false,
        resolution: Default::default(),
    };
    crate::sch::wx_image::encode_png(&image)
}

#[test]
fn a_reference_image_keeps_the_file_and_refuses_what_is_not_a_png() {
    let mut engine = board("reference-image", &footprint(""));
    let dir = engine.design().dir.clone();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ref.png"), png_header(40, 20)).unwrap();
    std::fs::write(dir.join("ref.txt"), b"not a png").unwrap();
    let before = engine.design().render(DocId::Board);

    engine.apply_batch(&[call("board.add_reference_image", json!({ "layer": "F.SilkS", "at": [1_000_000, 2_000_000], "file": "ref.png" }))]).unwrap();
    let Some(Drawing::ReferenceImage(image)) = engine.design().pcb().drawings.last() else { panic!("no reference image") };
    assert_eq!((image.pos.x, image.pos.y, image.scale, image.locked), (1_000_000, 2_000_000, 1.0, false));
    assert_eq!(crate::sch::items::base64_decode(&image.data), Some(png_header(40, 20)));

    for file in ["ref.txt", "missing.png"] {
        let refused = engine.apply_batch(&[call("board.add_reference_image", json!({ "layer": "F.SilkS", "at": [0, 0], "file": file }))]);
        assert!(format!("{refused:?}").contains("Could not load image"), "{refused:?}");
    }
    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before);
    let _ = std::fs::remove_dir_all(&dir);
}
