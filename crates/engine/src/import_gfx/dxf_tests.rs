use super::dxf::DxfImportUnits;
use super::import_dxf;
use super::pcb::PcbImporter;
use crate::pcb::item::Drawing;
use crate::pcb::layer::DWGS_USER;
use crate::pcb::text::{HAlign, VAlign};
use crate::pcb::shape::ShapeType;

fn import(text: &str, unit: DxfImportUnits) -> PcbImporter {
    let mut importer = PcbImporter::new(DWGS_USER);
    importer.line_width_mm = 0.2;
    import_dxf(text.as_bytes(), 1.0, &mut importer, unit);
    importer
}

const MM: &str = "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n";
const END: &str = "0\nENDSEC\n0\nEOF\n";

fn file(entities: &str) -> String {
    format!("{MM}{entities}{END}")
}

#[test]
fn a_line_is_flipped_in_y_and_takes_the_default_width() {
    let importer = import(&file("0\nLINE\n8\n0\n10\n1.0\n20\n2.0\n11\n4.0\n21\n6.0\n"), DxfImportUnits::Inch);
    assert_eq!(importer.items.len(), 1);
    let line = importer.shapes()[0];
    assert_eq!(line.base.shape, ShapeType::Segment);
    assert_eq!((line.base.start.x, line.base.start.y, line.base.end.x, line.base.end.y), (1_000_000, -2_000_000, 4_000_000, -6_000_000));
    assert_eq!(line.base.stroke.width, 200_000);
}

#[test]
fn dxf_units() {
    let cases: &[(&str, fn())] = &[
        ("the_units_of_the_header_win_over_the_units_asked_for", || {
    let inch = "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n1\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nCIRCLE\n8\n0\n10\n0\n20\n0\n40\n1.0\n";
    let importer = import(&format!("{inch}{END}"), DxfImportUnits::Mm);
    assert_eq!(importer.items.len(), 1);
    assert_eq!(importer.shapes()[0].base.shape, ShapeType::Circle);
    assert_eq!(importer.shapes()[0].base.end.x - importer.shapes()[0].base.start.x, 25_400_000);
}),
        ("a_file_without_units_uses_the_chosen_unit", || {
    let text = format!("0\nSECTION\n2\nENTITIES\n0\nCIRCLE\n8\n0\n10\n0\n20\n0\n40\n1.0\n{END}");
    let importer = import(&text, DxfImportUnits::Cm);
    assert_eq!(importer.shapes()[0].base.end.x - importer.shapes()[0].base.start.x, 10_000_000);
}),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn a_closed_light_weight_polyline_becomes_one_segment_for_each_side() {
    let importer = import(&file("0\nLWPOLYLINE\n8\n0\n90\n4\n70\n1\n10\n0\n20\n0\n10\n10\n20\n0\n10\n10\n20\n10\n10\n0\n20\n10\n"), DxfImportUnits::Mm);
    assert_eq!(importer.items.len(), 4);
    assert!(importer.shapes().iter().all(|item| item.base.shape == ShapeType::Segment));
}

#[test]
fn a_bulge_makes_an_arc() {
    let importer = import(&file("0\nLWPOLYLINE\n8\n0\n90\n2\n70\n0\n10\n0\n20\n0\n42\n1.0\n10\n10\n20\n0\n"), DxfImportUnits::Mm);
    assert_eq!(importer.items.len(), 1);
    assert_eq!(importer.shapes()[0].base.shape, ShapeType::Arc);
}

#[test]
fn an_insert_places_a_copy_of_its_block_and_the_block_alone_places_nothing() {
    let block = "0\nBLOCK\n2\nB\n70\n0\n10\n0\n20\n0\n30\n0\n0\nLINE\n8\n0\n10\n0\n20\n0\n11\n1\n21\n0\n0\nENDBLK\n";
    let alone = import(&file(block), DxfImportUnits::Mm);
    assert!(alone.items.is_empty());
    let inserted = import(&file(&format!("{block}0\nINSERT\n8\n0\n2\nB\n10\n10\n20\n5\n")), DxfImportUnits::Mm);
    assert_eq!(inserted.items.len(), 1);
    let line = &inserted.shapes()[0].base;
    assert_eq!((line.start.x, line.start.y, line.end.x, line.end.y), (10_000_000, -5_000_000, 11_000_000, -5_000_000));
}

#[test]
fn a_point_is_a_small_filled_circle() {
    let importer = import(&file("0\nPOINT\n8\n0\n10\n3\n20\n4\n"), DxfImportUnits::Mm);
    assert_eq!(importer.items.len(), 1);
    assert_eq!(importer.shapes()[0].base.shape, ShapeType::Circle);
    assert_eq!(importer.shapes()[0].base.end.x - importer.shapes()[0].base.start.x, 10_000);
}

#[test]
fn a_full_ellipse_makes_beziers_and_a_round_one_makes_a_circle() {
    let ellipse = import(&file("0\nELLIPSE\n8\n0\n10\n0\n20\n0\n11\n10\n21\n0\n40\n0.5\n41\n0\n42\n6.283185307179586\n"), DxfImportUnits::Mm);
    assert_eq!(ellipse.items.len(), 4);
    assert!(ellipse.shapes().iter().all(|item| item.base.shape == ShapeType::Bezier));
    let round = import(&file("0\nELLIPSE\n8\n0\n10\n0\n20\n0\n11\n10\n21\n0\n40\n1.0\n41\n0\n42\n0\n"), DxfImportUnits::Mm);
    assert_eq!(round.items.len(), 1);
    assert_eq!(round.shapes()[0].base.shape, ShapeType::Circle);
}

fn spline(degree: u32, knots: &[f64], points: &[(f64, f64)]) -> String {
    let mut text = format!("0\nSPLINE\n8\n0\n70\n8\n71\n{degree}\n72\n{}\n73\n{}\n74\n0\n", knots.len(), points.len());
    for knot in knots {
        text.push_str(&format!("40\n{knot}\n"));
    }
    for (x, y) in points {
        text.push_str(&format!("10\n{x}\n20\n{y}\n30\n0\n"));
    }
    text
}

fn near(a: i32, b: i32) -> bool {
    (a - b).abs() <= 2
}

#[test]
fn dxf_splines() {
    let cases: &[(&str, fn())] = &[
        ("a_cubic_spline_with_clamped_knots_is_one_bezier", || {
    let importer = import(&file(&spline(3, &[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0], &[(0.0, 0.0), (1.0, 2.0), (3.0, 2.0), (4.0, 0.0)])), DxfImportUnits::Mm);
    assert_eq!(importer.items.len(), 1);
    let curve = &importer.shapes()[0].base;
    assert_eq!(curve.shape, ShapeType::Bezier);
    assert_eq!((curve.start.x, curve.start.y, curve.end.x, curve.end.y), (0, 0, 4_000_000, 0));
    assert_eq!((curve.bezier_c1.x, curve.bezier_c1.y, curve.bezier_c2.x, curve.bezier_c2.y), (1_000_000, -2_000_000, 3_000_000, -2_000_000));
}),
        ("a_quadratic_spline_is_raised_to_a_cubic_bezier", || {
    let importer = import(&file(&spline(2, &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0], &[(0.0, 0.0), (2.0, 4.0), (4.0, 0.0)])), DxfImportUnits::Mm);
    assert_eq!(importer.items.len(), 1);
    let curve = &importer.shapes()[0].base;
    assert!(near(curve.bezier_c1.x, 1_333_333) && near(curve.bezier_c1.y, -2_666_667), "{curve:?}");
    assert!(near(curve.bezier_c2.x, 2_666_667) && near(curve.bezier_c2.y, -2_666_667), "{curve:?}");
}),
        ("a_spline_with_two_interior_knots_splits_into_beziers", || {
    let importer = import(&file(&spline(3, &[0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0], &[(0.0, 0.0), (1.0, 3.0), (3.0, 3.0), (5.0, 0.0), (6.0, 2.0)])), DxfImportUnits::Mm);
    assert_eq!(importer.items.len(), 2);
    assert!(importer.shapes().iter().all(|item| item.base.shape == ShapeType::Bezier));
    assert_eq!(importer.shapes()[0].base.end, importer.shapes()[1].base.start);
}),
        ("a_spline_with_a_wrong_knot_count_is_reported_and_dropped", || {
    let importer = import(&file(&spline(3, &[0.0, 0.0, 1.0, 1.0], &[(0.0, 0.0), (1.0, 2.0), (3.0, 2.0), (4.0, 0.0)])), DxfImportUnits::Mm);
    assert!(importer.items.is_empty());
    assert_eq!(importer.messages, vec!["Invalid spline definition encountered".to_string()]);
}),
    ];
    crate::test_ref::run_cases(cases);
}

fn texts(importer: &PcbImporter) -> Vec<&crate::pcb::text::Text> {
    importer.items.iter().filter_map(|item| if let Drawing::Text(text) = item { Some(&**text) } else { None }).collect()
}

#[test]
fn a_text_takes_its_height_width_thickness_and_justification() {
    let importer = import(&file("0\nTEXT\n8\n0\n10\n0\n20\n0\n11\n5\n21\n5\n40\n2.0\n1\nHello %%D\n72\n1\n73\n3\n50\n90\n"), DxfImportUnits::Mm);
    let texts = texts(&importer);
    assert_eq!(texts.len(), 1);
    let text = &texts[0].base;
    assert_eq!(text.text, "Hello \u{B0}");
    assert_eq!((text.pos.x, text.pos.y), (5_000_000, -5_000_000));
    assert_eq!((text.size.x, text.size.y, text.stroke_width), (1_800_000, 2_000_000, 250_000));
    assert_eq!((text.h_align, text.v_align), (HAlign::Center, VAlign::Top));
    assert!((text.angle.0 - 90.0).abs() < 1e-9);
}

#[test]
fn an_mtext_joins_its_chunks_and_turns_its_codes_into_text() {
    let importer = import(&file("0\nMTEXT\n8\n0\n10\n0\n20\n0\n40\n3\n71\n9\n3\nAB\\PC\\S1#2;\n1\n\\Lx\\U+00e9\n"), DxfImportUnits::Mm);
    let texts = texts(&importer);
    assert_eq!(texts.len(), 1);
    assert_eq!(texts[0].base.text, "AB\nC^{1}/_{2}x\u{e9}");
    assert_eq!((texts[0].base.h_align, texts[0].base.v_align), (HAlign::Right, VAlign::Bottom));
}

#[test]
fn a_text_in_a_block_follows_its_insert() {
    let block = "0\nBLOCK\n2\nB\n70\n0\n10\n0\n20\n0\n30\n0\n0\nTEXT\n8\n0\n10\n1\n20\n1\n40\n1\n1\nA\n0\nENDBLK\n";
    let importer = import(&file(&format!("{block}0\nINSERT\n8\n0\n2\nB\n10\n10\n20\n0\n")), DxfImportUnits::Mm);
    let texts = texts(&importer);
    assert_eq!(texts.len(), 1);
    assert_eq!((texts[0].base.pos.x, texts[0].base.pos.y), (11_000_000, -1_000_000));
}
