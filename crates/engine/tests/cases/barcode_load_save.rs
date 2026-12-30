// Port of KiCad 10.0.8 qa/tests/pcbnew/test_barcode_load_save.cpp, and oracle vectors: the polygons that `kicad-cli pcb export gerbers`
// writes for one board per barcode kind (the boards and expected vertices are in tests/data/barcode).
use kelvin_engine::geom::corner_strategy::CornerStrategy;
use kelvin_engine::geom::eda_angle::EdaAngle as GeomAngle;
use kelvin_engine::geom::shape::ARC_LOW_DEF;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::barcode::{Barcode, BarcodeEcc, BarcodeKind};
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::layer::F_SILKS;
use kelvin_engine::pcb::trigo::EdaAngle;
use kelvin_engine::pcb::units::mm_to_iu;
use kelvin_engine::pcb::{parse_board, parse_footprint, write_board, write_footprint};

fn qr_barcode(text: &str, position: V2, size: i32) -> Barcode {
    Barcode {
        text: text.to_string(),
        layer: F_SILKS,
        pos: position,
        width: size,
        height: size,
        text_size: mm_to_iu(1.5),
        kind: BarcodeKind::QrCode,
        error_correction: BarcodeEcc::M,
        ..Barcode::default()
    }
}

fn barcode_of(drawings: &[Drawing]) -> &Barcode {
    drawings
        .iter()
        .find_map(|drawing| if let Drawing::Barcode(barcode) = drawing { Some(barcode) } else { None })
        .expect("the file holds a barcode")
}

fn check_same(loaded: &Barcode, saved: &Barcode, board: &Board, loaded_board: &Board) {
    assert_eq!(loaded.text, saved.text);
    assert_eq!(loaded.kind, saved.kind);
    assert_eq!(loaded.error_correction, saved.error_correction);
    assert_eq!(loaded.width, saved.width);
    assert_eq!(loaded.height, saved.height);
    assert_eq!(loaded.text_size, saved.text_size);
    let (a, b) = (loaded.assemble(loaded_board, None), saved.assemble(board, None));
    assert_eq!(a.poly.bbox(0).centre(), b.poly.bbox(0).centre());
}

#[test]
fn barcode_roundtrip_cases() {
    let cases: [(&str, fn()); 2] = [
        ("barcode_write_read", || {
            let mut board = Board::default();
            let barcode = qr_barcode("12345", V2::new(mm_to_iu(1.0), mm_to_iu(2.0)), mm_to_iu(3.0));
            board.drawings.push(Drawing::Barcode(barcode.clone()));
            let text = write_board(&board);
            let loaded_board = parse_board(&text).expect("the saved board parses");
            check_same(barcode_of(&loaded_board.drawings), &barcode, &board, &loaded_board);
            assert_eq!(barcode_of(&loaded_board.drawings).uuid, barcode.uuid);
        }),
        ("barcode_footprint_write_read", || {
            let mut footprint = Footprint::new();
            let barcode = qr_barcode("12345", V2::new(1_000_000, 2_000_000), 3_000_000);
            footprint.drawings.push(Drawing::Barcode(barcode.clone()));
            let text = write_footprint(&footprint);
            let loaded = parse_footprint(&text).expect("the saved footprint parses");
            let loaded_barcode = barcode_of(&loaded.drawings);
            let board = Board::default();
            check_same(loaded_barcode, &barcode, &board, &board);
            assert_eq!(loaded_barcode.uuid, barcode.uuid);
        }),
    ];
    for (label, case) in cases {
        if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(case)) {
            let message = payload.downcast_ref::<&str>().map(|text| (*text).to_owned()).or_else(|| payload.downcast_ref::<String>().cloned()).unwrap_or_default();
            panic!("{label}: {message}");
        }
    }
}

struct PositionCase {
    kind: BarcodeKind,
    position: V2,
    width: i32,
    height: i32,
    with_text: bool,
    knockout: bool,
    angle: f64,
    text: &'static str,
}

#[test]
fn barcode_positioning_alignment() {
    let case = |kind, x, y, width, height, with_text, knockout, angle, text| PositionCase {
        kind,
        position: V2::new(x, y),
        width,
        height,
        with_text,
        knockout,
        angle,
        text,
    };
    use BarcodeKind::*;
    let cases = [
        case(QrCode, 0, 0, 2_000_000, 2_000_000, false, false, 0.0, "TEST1"),
        case(QrCode, 5_000_000, 3_000_000, 3_000_000, 3_000_000, false, false, 0.0, "TEST2"),
        case(QrCode, -2_000_000, -1_000_000, 1_500_000, 1_500_000, false, false, 0.0, "TEST3"),
        case(QrCode, 1_000_000, 2_000_000, 2_500_000, 2_500_000, true, false, 0.0, "WITHTEXT"),
        case(QrCode, 2_000_000, 1_000_000, 2_000_000, 2_000_000, false, true, 0.0, "KNOCKOUT"),
        case(QrCode, 3_000_000, 2_000_000, 2_000_000, 2_000_000, false, false, 45.0, "ROTATED"),
        case(Code39, 4_000_000, 1_000_000, 3_000_000, 800_000, false, false, 0.0, "CODE39TEST"),
        case(Code128, 1_000_000, 4_000_000, 3_500_000, 1_000_000, false, false, 0.0, "CODE128"),
        case(DataMatrix, 3_000_000, 3_000_000, 1_800_000, 1_800_000, false, false, 0.0, "DATAMATRIX"),
        case(MicroQrCode, 2_000_000, 4_000_000, 1_200_000, 1_200_000, false, false, 0.0, "microQR"),
        case(QrCode, 1_500_000, 1_500_000, 2_200_000, 2_200_000, true, true, 90.0, "COMPLEX"),
    ];
    let board = Board::default();
    for (index, case) in cases.iter().enumerate() {
        let mut barcode = Barcode {
            text: case.text.to_string(),
            show_text: false,
            layer: F_SILKS,
            width: case.width,
            height: case.height,
            kind: case.kind,
            error_correction: BarcodeEcc::M,
            ..Barcode::default()
        };
        let mut canonical = barcode.assemble(&board, None).poly;
        barcode.pos = case.position;
        if case.angle != 0.0 {
            barcode.rotate(case.position, EdaAngle(case.angle));
        }
        barcode.show_text = case.with_text;
        barcode.knockout = case.knockout;
        let mut barcode_poly = barcode.assemble(&board, None).poly;

        canonical.rotate(GeomAngle::degrees(barcode.angle.0), V2::new(0, 0));
        canonical.move_by(barcode.pos);
        let mut no_holes = ShapePolySet::new();
        barcode_poly.unfracture();
        for outline in 0..barcode_poly.outline_count() {
            no_holes.add_outline(barcode_poly.coutline(outline));
        }
        if case.angle != 0.0 {
            no_holes.inflate(1, CornerStrategy::RoundAllCorners, ARC_LOW_DEF, false);
        }
        canonical.boolean_subtract(&no_holes);
        assert!(canonical.is_empty(), "test case {index} ({}): barcode poly isn't aligned with canonical shape", case.text);
    }
}

fn board_with(text: &str, kind: BarcodeKind, size: (i32, i32)) -> (Board, Barcode) {
    let mut board = Board::default();
    board.properties.insert("PART_NUMBER".into(), "PN12345".into());
    board.properties.insert("VERSION".into(), "1.0".into());
    let barcode = Barcode {
        text: text.to_string(),
        layer: F_SILKS,
        pos: V2::new(mm_to_iu(50.0), mm_to_iu(50.0)),
        width: size.0,
        height: size.1,
        kind,
        error_correction: BarcodeEcc::M,
        ..Barcode::default()
    };
    board.drawings.push(Drawing::Barcode(barcode.clone()));
    (board, barcode)
}

#[test]
fn barcode_text_variable_expansion() {
    let ten = mm_to_iu(10.0);
    let (board, barcode) = board_with("${PART_NUMBER}_${VERSION}", BarcodeKind::QrCode, (ten, ten));
    assert_eq!(barcode.text, "${PART_NUMBER}_${VERSION}");
    assert_eq!(barcode.shown_text(&board, None), "PN12345_1.0");
    let (_, reference) = board_with("PN12345_1.0", BarcodeKind::QrCode, (ten, ten));
    let shape = barcode.assemble(&board, None);
    let reference_shape = reference.assemble(&board, None);
    assert_eq!(shape.symbol_poly.outline_count(), reference_shape.symbol_poly.outline_count());
    let (a, b) = (shape.symbol_poly.bbox(0), reference_shape.symbol_poly.bbox(0));
    assert_eq!((a.width(), a.height()), (b.width(), b.height()));
}

fn expected_regions(text: &str) -> Vec<Vec<(i32, i32)>> {
    text.lines()
        .map(|line| {
            line.trim_matches(|c| c == '[' || c == ']')
                .split("), (")
                .map(|pair| {
                    let (x, y) = pair.trim_matches(|c| c == '(' || c == ')').split_once(", ").expect("a pair");
                    (x.parse().expect("x"), y.parse().expect("y"))
                })
                .collect()
        })
        .collect()
}

fn check_oracle(board_text: &str, expected: &str) {
    let board = parse_board(board_text).expect("the oracle board parses");
    let shape = barcode_of(&board.drawings).assemble(&board, None);
    let mut plotted = shape.poly.clone_drop_triangulation();
    plotted.fracture(true);
    let actual: Vec<Vec<(i32, i32)>> = (0..plotted.outline_count())
        .map(|i| {
            let outline = plotted.coutline(i);
            (0..outline.point_count()).map(|k| (outline.cpoint(k).x, outline.cpoint(k).y)).collect()
        })
        .collect();
    assert_eq!(actual, expected_regions(expected));
}

macro_rules! oracle_vector {
    ($name:ident, $case:literal) => {
        #[test]
        fn $name() {
            check_oracle(
                include_str!(concat!("../data/barcode/", $case, ".kicad_pcb")),
                include_str!(concat!("../data/barcode/", $case, ".expected")),
            );
        }
    };
}

oracle_vector!(oracle_code39, "code39-none-digits-plain-notext");
oracle_vector!(oracle_code128, "code128-none-digits-plain-notext");
oracle_vector!(oracle_data_matrix, "datamatrix-none-digits-plain-notext");
oracle_vector!(oracle_qr_code, "qr-L-mixed-plain-text");
oracle_vector!(oracle_micro_qr_code, "microqr-L-digits-plain-text");
