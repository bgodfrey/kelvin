// Port of KiCad 10.0.8 qa/tests/eeschema/sch_io/cadstar/test_issue14447_arc_connection.cpp.

use std::path::Path;

use super::archive::{decode_windows_1252, load_archive_file};
use super::archive_parser::{ParserContext, VertexType};
use super::sch_schematic::ConnectionSch;

#[test]
fn parse_connection_with_arc() {
    let reference = std::env::var("KELVIN_REF").expect("KELVIN_REF names the reference directory");
    let file = Path::new(&reference).join("kicad/qa/data/eeschema/io/cadstar/issue14447_arc_connection.csa");
    let bytes = std::fs::read(file).expect("the test file reads");
    let root = load_archive_file(&decode_windows_1252(&bytes), "CADSTARSCM").expect("the archive loads");

    let conn_node = root
        .children
        .iter()
        .filter(|schematic| schematic.name == "SCHEMATIC")
        .flat_map(|schematic| schematic.children.iter().filter(|net| net.name == "NET"))
        .find_map(|net| net.children.iter().find(|child| child.name == "CONN"))
        .expect("the file holds a CONN node");

    let mut context = ParserContext::default();
    let mut conn = ConnectionSch::default();
    conn.parse(conn_node, &mut context).expect("the connection parses");

    assert_eq!(conn.path.len(), 4);
    let arc = conn.path[2];
    assert_eq!(arc.type_, VertexType::AnticlockwiseArc);
    assert_eq!((arc.center.x, arc.center.y), (10033000, 8763000));
    assert_eq!((arc.end.x, arc.end.y), (11430000, 8763000));
    assert_eq!((conn.path[3].end.x, conn.path[3].end.y), (11430000, 10160000));
}
