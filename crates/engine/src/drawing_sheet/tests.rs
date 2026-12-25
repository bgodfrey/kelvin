use crate::project::drawing_sheet::DrawingSheet;

fn sheet_with(items: &str) -> DrawingSheet {
    let text = format!("(kicad_wks (version 20231118) (generator \"pl_editor\") (generator_version \"10.0\")\n(setup (textsize 1.5 1.5)(linewidth 0.15)(textlinewidth 0.15)\n(left_margin 10)(right_margin 10)(top_margin 10)(bottom_margin 10))\n{items})\n");
    DrawingSheet::parse(&text).expect("test drawing sheet parses")
}

#[test]
fn a_legacy_pngdata_bitmap_reads_its_hex_bytes_and_writes_them_as_base64_data() {
    let png: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    let hex: Vec<String> = png.iter().map(|byte| format!("{byte:02X}")).collect();
    let items = format!("(bitmap (name \"logo\") (pos 5 5 ltcorner) (scale 2) (pngdata (data \"{} \") (data \"{} \")))", hex[..4].join(" "), hex[4..].join(" "));
    let sheet = sheet_with(&items);
    let crate::project::drawing_sheet::DsItemKind::Bitmap(bitmap) = &sheet.items.last().expect("the bitmap is in the sheet").kind else { panic!("the item is a bitmap") };
    assert_eq!((bitmap.image.as_slice(), bitmap.scale), (png.as_slice(), 2.0));
    let written = sheet.write();
    assert!(written.contains("(data ") && !written.contains("pngdata"), "the writer uses the data form: {written}");
    let again = DrawingSheet::parse(&written).expect("the written sheet parses");
    let crate::project::drawing_sheet::DsItemKind::Bitmap(again) = &again.items.last().unwrap().kind else { panic!("the item is a bitmap") };
    assert_eq!(again.image.as_slice(), png.as_slice());
}

#[test]
fn a_keyword_without_its_opening_parenthesis_reads_as_the_parenthesised_item_as_kicads_parser_does() {
    let bare = sheet_with("(line (name \"a\") (start 20 20) end 100 20) (linewidth 0.5))\n");
    let plain = sheet_with("(line (name \"a\") (start 20 20) (end 100 20) (linewidth 0.5))\n");
    assert_eq!(bare.write(), plain.write());
    let text = "(kicad_wks (version 20231118) (setup (textsize 1.5 1.5)(linewidth 0.15)(textlinewidth 0.15)(left_margin 10)(right_margin 10)(top_margin 10)(bottom_margin 10))\n(line (name \"a\") (start 20 20) end 100 20 (linewidth 0.5)))\n";
    assert!(DrawingSheet::parse(text).is_err(), "a coordinate that is followed by a list is an error in KiCad too");
}
