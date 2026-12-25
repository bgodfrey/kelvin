// Port of KiCad 10.0.8 pcbnew/router/pns_kicad_iface.cpp (syncDimension, syncBarcode and syncTextItem for a table), on a board built in the test.

use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::project::project_file::ProjectFile;
use crate::router::pns_item::{BoardItemKind, BoardItemRef};
use crate::router::pns_kicad_iface::{BoardRules, KicadIface};
use crate::router::pns_node::World;
use crate::router::pns_router::Router;
use crate::router::pns_routing_settings::RoutingSettings;

fn copper_drawings_board(layer: &str) -> Board {
    let (dimension, barcode, table) = (Kiid::random(), Kiid::random(), Kiid::random());
    let cell = |n: i32, x: i32| {
        format!(
            "(table_cell \"c{n}\" (start {x} 10) (end {} 14) (margins 1 1 1 1) (span 1 1) (layer \"{layer}\") (uuid \"{}\") (effects (font (size 1.27 1.27)) (justify left)))",
            x + 8,
            Kiid::random()
        )
    };
    let text = format!(
        "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A3\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) (setup (pad_to_mask_clearance 0))
(net 0 \"\")
(dimension (type orthogonal) (layer \"{layer}\") (uuid \"{dimension}\") (pts (xy 93.25 78.75) (xy 119.75 76.25)) (height 3.75) (orientation 0) (format (prefix \"\") (suffix \"\") (units 3) (units_format 1) (precision 4)) (style (thickness 0.2) (arrow_length 1.27) (text_position_mode 0) (arrow_direction outward) (extension_height 0.58642) (extension_offset 0.5) (keep_text_aligned yes)) (gr_text \"26.5000 mm\" (at 106.5 80.7 0) (layer \"{layer}\") (uuid \"{}\") (effects (font (size 1.5 1.5) (thickness 0.3)))))
(barcode (at 40 60 0) (layer \"{layer}\") (size 10 10) (text \"acode\") (text_height 1) (type qr) (ecc_level M) (hide no) (knockout no) (uuid \"{barcode}\"))
(table (column_count 2) (uuid \"{table}\") (layer \"{layer}\") (border (external yes) (header yes) (stroke (width 0.15) (type solid))) (separators (rows no) (cols yes) (stroke (width 0.1) (type solid))) (column_widths 8 8) (row_heights 4) (cells {} {}))
)
",
        Kiid::random(),
        cell(1, 20),
        cell(2, 28)
    );
    crate::pcb::parse_board(&text).expect("the board parses")
}

fn solids_of(router: &Router<'_>, uuid: Kiid) -> usize {
    let parent = BoardItemRef { uuid, kind: BoardItemKind::Other, layer: 0, net: None, has_solder_mask: false, local_solder_mask_margin: None };
    router.get_world().find_items_by_parent(World::ROOT, Some(&parent)).len()
}

fn world_solids(layer: &str) -> [usize; 3] {
    let board = copper_drawings_board(layer);
    let uuids: [Kiid; 3] = board.drawings.iter().map(|drawing| drawing.uuid()).collect::<Vec<_>>().try_into().expect("three drawings");
    let project = ProjectFile::parse(r#"{"net_settings": {"classes": [{"name": "Default"}]}}"#).unwrap();
    let rules = BoardRules::new(&board, Some(&project), None);
    let iface = KicadIface::new(&board, &rules, Some(&project), true).expect("the adapter accepts the board");
    let mut router = Router::new(&iface);
    router.load_settings(RoutingSettings::default());
    router.sync_world();
    uuids.map(|uuid| solids_of(&router, uuid))
}

#[test]
fn sync_copper_drawing_cases() {
    let cases: [(&str, fn()); 2] = [
        ("a_dimension_a_barcode_and_a_table_on_copper_become_unroutable_solids", || {
            let [dimension, barcode, table] = world_solids("F.Cu");
            assert!(dimension >= 2, "dimension lines and text: {dimension}");
            assert_eq!(barcode, 2, "the symbol hull and the text hull");
            assert_eq!(table, 1, "the first outline of the cell union");
        }),
        ("a_dimension_a_barcode_and_a_table_off_copper_are_not_in_the_world", || {
            assert_eq!(world_solids("Dwgs.User"), [0, 0, 0]);
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

