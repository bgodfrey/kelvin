use kelvin_engine::core::Call;
use kelvin_engine::pcb::dimension::DimUnits;
use kelvin_engine::pcb::layer::F_CU;
use kelvin_engine::pcb::track::BoardTrack;
use serde_json::json;

use super::*;

const BOARD: &str = "pic_programmer.kicad_pcb";
const ORIGIN: &str = "(grid_origin 1.234567 -7.654321)";

fn open_copy(name: &str) -> (ApiServer, PathBuf) {
    let directory = pic_programmer_copy(name);
    let server = ApiServer::new(Engine::open(&directory.join(BOARD)).expect("the board opens"));
    (server, directory)
}

fn header() -> Option<ct::ItemHeader> {
    Some(item_header(board_document(BOARD)))
}

fn kiid(value: impl ToString) -> ct::Kiid {
    ct::Kiid { value: value.to_string() }
}

fn assert_ok(response: &ApiResponse) {
    assert_eq!(status_of(response), ApiStatusCode::AsOk as i32, "{:?}", response.status);
}

fn answer<M: prost::Name + Default>(response: &ApiResponse) -> M {
    assert_ok(response);
    unpack_any(response.message.as_ref().expect("a message")).expect("the response unpacks")
}

fn apply(server: &mut ApiServer, command: &str, args: serde_json::Value) {
    server.engine.apply_batch(&[Call { command: command.to_string(), args }]).expect("the engine command applies");
}

fn move_the_grid_origin(server: &mut ApiServer) {
    let origin = ct::Vector2 { x_nm: 1_234_567, y_nm: -7_654_321 };
    let set = bc::SetBoardOrigin { board: Some(board_document(BOARD)), r#type: bc::BoardOriginType::BotGrid as i32, origin: Some(origin) };
    assert_ok(&send(server, &set));
}

fn checked_save(server: &mut ApiServer, file: &str) -> ApiResponse {
    send(server, &bc::KelvinCheckedSave { document: Some(board_document(file)), ..Default::default() })
}

fn holds_unsaved_work(engine: &mut Engine, _: Option<serde_json::Value>) -> Result<(), String> {
    if engine.modified().is_empty() { Ok(()) } else { Err("new_error: shorting_items".to_string()) }
}

fn passes(_: &mut Engine, _: Option<serde_json::Value>) -> Result<(), String> {
    Ok(())
}

#[test]
fn a_held_checked_save_names_the_reason_and_writes_nothing_while_save_document_still_writes() {
    let (mut server, directory) = open_copy("checked-save-held");
    let file = directory.join(BOARD);
    let before = fs::read(&file).expect("the board file is read");
    move_the_grid_origin(&mut server);
    server.set_save_gate(holds_unsaved_work);
    let held = checked_save(&mut server, BOARD);
    assert_eq!(status_of(&held), ApiStatusCode::AsBadRequest as i32);
    assert_eq!(held.status.expect("a status").error_message, "nothing was written: new_error: shorting_items");
    assert_eq!(fs::read(&file).expect("the board file is read"), before);
    assert_ok(&send(&mut server, &cmd::SaveDocument { document: Some(board_document(BOARD)) }));
    assert!(fs::read_to_string(&file).expect("the board file is read").contains(ORIGIN));
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn a_checked_save_inside_the_callers_open_commit_cannot_report_a_partial_write_as_complete() {
    let (mut server, directory) = open_copy("checked-pending");
    let file = directory.join(BOARD);
    let before = fs::read(&file).unwrap();
    server.set_save_gate(passes);
    move_the_grid_origin(&mut server);
    let header = Some(ct::ItemHeader { document: Some(board_document(BOARD)), ..Default::default() });
    let begin = send(&mut server, &cmd::BeginCommit { header: header.clone() });
    assert_ok(&begin);
    let id = unpack_any::<cmd::BeginCommitResponse>(begin.message.as_ref().unwrap()).unwrap().id;
    let held = checked_save(&mut server, BOARD);
    assert_eq!(status_of(&held), ApiStatusCode::AsBadRequest as i32);
    assert!(held.status.unwrap().error_message.contains("EndCommit"));
    assert!(fs::read(&file).unwrap() == before);
    let end = cmd::EndCommit { header, id, action: cmd::CommitAction::CmaDrop as i32, message: String::new() };
    assert_ok(&send(&mut server, &end));
    assert_ok(&checked_save(&mut server, BOARD));
    assert!(fs::read_to_string(file).unwrap().contains(ORIGIN));
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn a_checked_save_without_a_gate_is_refused_and_writes_nothing() {
    let (mut server, directory) = open_copy("checked-save-no-gate");
    let file = directory.join(BOARD);
    let before = fs::read(&file).expect("the board file is read");
    move_the_grid_origin(&mut server);
    assert_eq!(status_of(&checked_save(&mut server, BOARD)), ApiStatusCode::AsUnimplemented as i32);
    assert_eq!(fs::read(&file).expect("the board file is read"), before);
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn a_passed_checked_save_writes_the_open_board_and_no_save_happens_for_another_document() {
    let (mut server, directory) = open_copy("checked-save-passed");
    let file = directory.join(BOARD);
    let before = fs::read(&file).expect("the board file is read");
    move_the_grid_origin(&mut server);
    server.set_save_gate(passes);
    assert_eq!(status_of(&checked_save(&mut server, "other.kicad_pcb")), ApiStatusCode::AsBadRequest as i32);
    assert_eq!(fs::read(&file).expect("the board file is read"), before);
    assert_ok(&checked_save(&mut server, BOARD));
    assert!(fs::read_to_string(&file).expect("the board file is read").contains(ORIGIN));
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn kelvin_export_specctra_dsn_answers_the_engine_text_for_the_given_path() {
    let (mut server, directory) = open_copy("extension-dsn");
    let path = "out/routed.dsn";
    let expected = server.engine.query("board.export_specctra_dsn", &json!({ "path": path })).expect("the query runs");
    let response: bc::KelvinSpecctraDsnResponse = answer(&send(&mut server, &bc::KelvinExportSpecctraDsn { header: header(), path: path.to_string() }));
    assert!(response.text.starts_with("(pcb out/routed.dsn\n"));
    assert_eq!(Some(response.text.as_str()), expected["text"].as_str());
    assert_eq!(response.header, header());
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn kelvin_import_specctra_session_changes_the_board_as_the_engine_command_does() {
    const SESSION: &str = r#"(session "b.ses"
  (base_design "b.dsn")
  (placement
    (resolution um 10)
    (component "C"
      (place "C2" 200000 -100000 front 90)
    )
  )
  (routes
    (resolution um 10)
    (library_out)
    (network_out
      (net "GND"
        (wire (path "top_layer" 2500 0 0 100000 0))
      )
    )
  )
)
"#;
    let (mut server, directory) = open_copy("extension-session");
    let state = |server: &ApiServer| {
        let board = server.engine.design().pcb();
        let footprints: Vec<_> = board.footprints.iter().map(|footprint| (footprint.uuid, footprint.pos, footprint.orient.0, footprint.layer)).collect();
        let tracks: Vec<_> = board
            .tracks
            .iter()
            .map(|track| match track {
                BoardTrack::Track(track) => (track.start, track.end, track.width, track.layer, track.net),
                BoardTrack::Via(_) => panic!("the session has no via"),
            })
            .collect();
        (footprints, tracks)
    };
    let moved = server.engine.design().pcb().footprints.iter().find(|footprint| footprint.reference() == "C2").expect("pic_programmer has C2").uuid;
    apply(&mut server, "board.import_specctra_session", json!({ "text": SESSION }));
    let expected = state(&server);
    server.engine.undo().expect("the import is undone");
    assert_ok(&send(&mut server, &bc::KelvinImportSpecctraSession { header: header(), text: SESSION.to_string() }));
    let (footprints, tracks) = state(&server);
    assert!(footprints.iter().any(|&(uuid, pos, angle, _)| uuid == moved && pos == V2::new(20_000_000, 10_000_000) && angle == 90.0));
    assert_eq!(tracks.iter().map(|&(start, end, width, layer, _)| (start, end, width, layer)).collect::<Vec<_>>(), [(V2::new(0, 0), V2::new(10_000_000, 0), 250_000, F_CU)]);
    assert_eq!((footprints, tracks), expected);
    let refused = send(&mut server, &bc::KelvinImportSpecctraSession { header: header(), text: "(session)".to_string() });
    assert_eq!(status_of(&refused), ApiStatusCode::AsBadRequest as i32);
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn kelvin_fill_zones_fills_the_named_zone_as_the_engine_command_does() {
    let (mut server, directory) = open_copy("extension-fill");
    let zone = server.engine.design().pcb().zones[0].uuid;
    apply(&mut server, "zone.unfill", json!({}));
    apply(&mut server, "zone.fill_selected", json!({ "zones": [zone.to_string()] }));
    let expected = server.engine.design().pcb().zones.to_vec();
    server.engine.undo().expect("the fill is undone");
    assert!(!server.engine.design().pcb().zones[0].is_filled);
    assert_ok(&send(&mut server, &bc::KelvinFillZones { header: header(), zones: vec![kiid(zone)] }));
    let zones = server.engine.design().pcb().zones.to_vec();
    assert!(zones[0].is_filled && zones[0].fills.values().any(|fill| !fill.outlines.is_empty()));
    assert_eq!(zones, expected);
    let refused = send(&mut server, &bc::KelvinFillZones { header: header(), zones: Vec::new() });
    assert_eq!(status_of(&refused), ApiStatusCode::AsBadRequest as i32);
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn kelvin_merge_primitives_answers_the_outline_of_a_custom_pad_in_pad_coordinates() {
    use ct::poly_line_node::Geometry;
    let (mut server, directory) = open_copy("extension-merge");
    let request = |pad: &str| bc::KelvinMergePrimitives { header: header(), pad: Some(kiid(pad)), layer: bt::BoardLayer::BlBCu as i32, error_outside: false };
    let response: bc::KelvinMergePrimitivesResponse = answer(&send(&mut server, &request("3acb5a29-7227-4ce2-8aa0-d92094ccdfdc")));
    let merged = response.merged.expect("a polygon set");
    assert_eq!(merged.polygons.len(), 1);
    assert!(merged.polygons[0].holes.is_empty());
    let mut corners: Vec<(i64, i64)> = merged.polygons[0]
        .outline
        .as_ref()
        .expect("an outline")
        .nodes
        .iter()
        .map(|node| match &node.geometry {
            Some(Geometry::Point(point)) => (point.x_nm, point.y_nm),
            other => panic!("not a corner: {other:?}"),
        })
        .collect();
    corners.sort_unstable();
    assert_eq!(corners, [(-500_000, -750_000), (-500_000, 750_000), (500_000, -750_000), (500_000, 750_000), (1_000_000, 0)]);
    let refused = send(&mut server, &request("00000000-0000-0000-0000-00005b22134f"));
    assert_eq!(status_of(&refused), ApiStatusCode::AsBadRequest as i32);
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn kelvin_set_item_settings_reaches_the_next_text_box_and_dimension_that_name_the_id() {
    const TEXT_BOX: &str = "11111111-2222-4333-8444-555555555555";
    const DIMENSION: &str = "66666666-7777-4888-8999-aaaaaaaaaaaa";
    let (mut server, directory) = open_copy("extension-settings");
    let distance = |value_nm| Some(ct::Distance { value_nm });
    let point = |x_nm, y_nm| Some(ct::Vector2 { x_nm, y_nm });
    let box_settings = bc::KelvinTextBoxSettings {
        border_enabled: true,
        border_width: distance(123_000),
        margin_left: distance(11_000),
        margin_top: distance(22_000),
        margin_right: distance(33_000),
        margin_bottom: distance(44_000),
    };
    assert_ok(&send(&mut server, &bc::KelvinSetItemSettings { header: header(), item: Some(kiid(TEXT_BOX)), text_box: Some(box_settings), dimension_units: 0 }));
    let units = bt::DimensionUnit::DuMils as i32;
    assert_ok(&send(&mut server, &bc::KelvinSetItemSettings { header: header(), item: Some(kiid(DIMENSION)), text_box: None, dimension_units: units }));
    let text_box = bt::BoardTextBox {
        id: Some(kiid(TEXT_BOX)),
        textbox: Some(ct::TextBox { top_left: point(100_000_000, 100_000_000), bottom_right: point(120_000_000, 110_000_000), text: "note".to_string(), ..Default::default() }),
        layer: bt::BoardLayer::BlDwgsUser as i32,
        ..Default::default()
    };
    let aligned = bt::AlignedDimensionAttributes { start: point(100_000_000, 120_000_000), end: point(125_400_000, 120_000_000), height: distance(2_000_000), ..Default::default() };
    let dimension = bt::Dimension {
        id: Some(kiid(DIMENSION)),
        layer: bt::BoardLayer::BlDwgsUser as i32,
        unit: bt::DimensionUnit::DuAutomatic as i32,
        dimension_style: Some(bt::dimension::DimensionStyle::Aligned(aligned)),
        ..Default::default()
    };
    let create = cmd::CreateItems { header: header(), items: vec![pack_any(&text_box), pack_any(&dimension)], container: None };
    let created: cmd::CreateItemsResponse = answer(&send(&mut server, &create));
    for result in &created.created_items {
        let status = result.status.as_ref().expect("a status");
        assert_eq!(status.code, cmd::ItemStatusCode::IscOk as i32, "{}", status.error_message);
    }
    let drawings = &server.engine.design().pcb().drawings;
    let found = |id: &str| drawings.iter().find(|drawing| drawing.uuid().to_string() == id).expect("the item was created");
    let Drawing::TextBox(made) = found(TEXT_BOX) else { panic!("not a text box") };
    assert_eq!(
        (made.border_enabled, made.shape.stroke.width, made.margin_left, made.margin_top, made.margin_right, made.margin_bottom),
        (true, 123_000, 11_000, 22_000, 33_000, 44_000)
    );
    let Drawing::Dimension(made) = found(DIMENSION) else { panic!("not a dimension") };
    assert_eq!((made.auto_units, made.units), (true, DimUnits::Mils));
    let refused = send(&mut server, &bc::KelvinSetItemSettings { header: header(), item: Some(kiid("no-uuid")), text_box: None, dimension_units: 0 });
    assert_eq!(status_of(&refused), ApiStatusCode::AsBadRequest as i32);
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn kelvin_optimize_tracks_shortens_the_named_net_and_names_the_tracks_that_it_took_and_made() {
    let directory = scratch("extension-optimize");
    let file = directory.join("z.kicad_pcb");
    let corners = [(0, 0), (6, 0), (6, 6), (12, 6)];
    let tracks: String = corners
        .windows(2)
        .enumerate()
        .map(|(n, pair)| format!("(segment (start {} {}) (end {} {}) (width 0.25) (layer \"F.Cu\") (net \"N1\") (uuid \"dddddddd-0000-4000-8000-{:012}\")) ", pair[0].0, pair[0].1, pair[1].0, pair[1].1, n + 1))
        .collect();
    let text = format!("(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) {tracks})");
    fs::write(&file, text).unwrap();
    let mut server = ApiServer::new(Engine::open(&file).expect("the board opens"));
    let header = Some(item_header(board_document("z.kicad_pcb")));
    let before = server.engine.design().pcb().tracks.to_vec();

    let response: bc::KelvinOptimizeTracksResponse = answer(&send(&mut server, &bc::KelvinOptimizeTracks { header: header.clone(), nets: vec!["N1".to_string()], ..Default::default() }));

    assert_eq!((response.considered, response.optimized, response.removed.len()), (1, 1, 3));
    assert!(response.changed.len() < 3 && response.length_saved > 0, "{response:?}");
    let after = server.engine.design().pcb().tracks.to_vec();
    assert_eq!(after.len(), response.changed.len());
    assert!(after.iter().all(|track| response.changed.iter().any(|id| id.value == track.uuid().to_string())));
    server.engine.step_in_order(false).expect("the optimization is undone");
    assert_eq!(server.engine.design().pcb().tracks.to_vec(), before);
    let refused = send(&mut server, &bc::KelvinOptimizeTracks { header, nets: vec!["N1".to_string()], items: vec![kiid("dddddddd-0000-4000-8000-000000000001")], ..Default::default() });
    assert_eq!(status_of(&refused), ApiStatusCode::AsBadRequest as i32);
    let _ = fs::remove_dir_all(&directory);
}
