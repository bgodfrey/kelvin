use super::idf_board::read_board;
use super::PluginManager;

const EXAMPLE: &str = include_str!("../../../../../xtask/fixtures/render3d/idfboard/idf_example.emn");
const EXAMPLE_LIBRARY: &str = include_str!("../../../../../xtask/fixtures/render3d/idfboard/idf_example.emp");
const KICAD: &str = include_str!("../../../../../xtask/fixtures/render3d/idfboard/test_idf2.emn");
const KICAD_LIBRARY: &str = include_str!("../../../../../xtask/fixtures/render3d/idfboard/test_idf2.emp");

fn fixtures() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../xtask/fixtures/render3d/idfboard")
}

#[test]
fn the_sample_board_gives_its_thickness_outlines_drills_and_placed_components() {
    let board = read_board(EXAMPLE, Some(EXAMPLE_LIBRARY)).expect("the sample board reads");
    assert!((board.thickness - 62.0 * 0.0254).abs() < 1e-9);
    assert_eq!(board.outline.len(), 2);
    assert_eq!(board.drills.len(), 11);
    assert_eq!(board.components["J1"].drills.len(), 26);
    assert_eq!(board.components["J2"].drills.len(), 26);
    assert_eq!(board.components.len(), 11);
    let c3 = &board.components["C3"];
    let position = c3.position.expect("C3 is placed");
    assert!(position.bottom);
    assert!((position.x - 3200.0 * 0.0254).abs() < 1e-9 && (position.y - 1800.0 * 0.0254).abs() < 1e-9);
    assert_eq!(c3.outlines.len(), 1);
    assert_eq!((c3.outlines[0].x, c3.outlines[0].y, c3.outlines[0].angle), (0.0, 0.0, 0.0));
    assert_eq!(c3.outlines[0].uid, "cc1210_pn-cc1210");
    assert!((board.components["C1"].outlines[0].z - 100.0 * 0.0254).abs() < 1e-9);
    assert!(board.library.contains_key("cc1210_pn-cc1210"));
}

#[test]
fn a_millimetre_board_from_kicad_keeps_its_units_and_lists_the_holes_of_the_board() {
    let board = read_board(KICAD, Some(KICAD_LIBRARY)).expect("the KiCad board reads");
    assert_eq!(board.thickness, 1.6);
    assert_eq!(board.outline.len(), 1);
    assert!(board.components.contains_key("NOREFDES_0"));
    assert!(board.components.len() >= 6);
    assert!(board.drills.len() >= 3 && (board.drills[0].diameter - 0.8).abs() < 1e-9);
}

#[test]
fn the_plugin_loads_a_board_with_its_library_as_a_scene_with_the_board_the_components_and_the_holes() {
    let mut manager = PluginManager::default();
    let scene = manager.load_3d_model(&fixtures().join("idf_example.emn")).expect("the board loads");
    assert!(scene.transforms[0].transforms.len() > 10);
    let model = scene.get_model().expect("the scene has meshes");
    let top = model.meshes.iter().flat_map(|mesh| &mesh.positions).map(|p| p[2]).fold(f32::MIN, f32::max);
    assert!(top > 1.5, "{top}");
}
