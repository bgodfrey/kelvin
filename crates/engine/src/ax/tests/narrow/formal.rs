use super::*;

const NECK_TRACK: &str = "  (segment (start 112.5474 77.5716) (end 106.1212 77.5716) (width 0.25) (layer \"F.Cu\") (net 1)";
const BESIDE: &str = "ffffffff-0000-4000-8000-000000000199";
const FAR_NET_1: &str = "ffffffff-0000-4000-8000-000000000198";
const FAR_NET_2: &str = "5fd40a5e-8558-46fc-9321-fcda035db40b";

fn with_minimum_connection(path: PathBuf, millimetres: f64) -> PathBuf {
    let pro = path.with_extension("kicad_pro");
    let mut project: Value = serde_json::from_str(&std::fs::read_to_string(&pro).unwrap()).unwrap();
    project["board"]["design_settings"]["rules"]["min_connection"] = json!(millimetres);
    std::fs::write(&pro, serde_json::to_string_pretty(&project).unwrap()).unwrap();
    path
}

fn track(uuid: &str, y: &str, net: u32) -> String {
    format!("  (segment (start 112.5474 {y}) (end 106.1212 {y}) (width 0.25) (layer \"F.Cu\") (net {net}) (tstamp {uuid}))\n")
}

fn board_with_tracks(name: &str, before_neck: &str, after_neck: &str) -> PathBuf {
    let path = qa("connection_width_rules");
    std::fs::remove_file(path.with_extension("kicad_dru")).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let at = text.find(NECK_TRACK).expect("the corpus board has the neck track");
    let end = at + text[at..].find('\n').unwrap() + 1;
    let named = path.with_file_name(format!("{name}.kicad_pcb"));
    std::fs::write(&named, format!("{}{before_neck}{}{after_neck}{}", &text[..at], &text[at..end], &text[end..])).unwrap();
    std::fs::rename(path.with_extension("kicad_pro"), named.with_extension("kicad_pro")).unwrap();
    with_minimum_connection(named, 0.2)
}

fn board_with_a_net_2_track_at(name: &str, y: &str) -> PathBuf {
    board_with_tracks(name, "", &track(BESIDE, y, 2))
}

fn neck_findings_listing_the_net_2_track(path: &PathBuf) -> Vec<bool> {
    let engine = Engine::open(path).unwrap();
    let beside = Kiid::parse(BESIDE).unwrap();
    let base = compared(&Scene::of(engine.ax().scene_input().unwrap(), None));
    base.iter().filter(|found| found.0.0 == "connection_width" && found.0.3.contains(&beside)).map(|found| found.0.3.first() == Some(&beside)).collect()
}

fn follows(about: &str, path: &PathBuf, edit: Value) {
    let dirty = edits_agree(about, path, &[edit]);
    assert!(dirty.iter().all(|boxes| boxes.is_some_and(|boxes| boxes > 0)), "{about} must take the update path: {dirty:?}");
}

#[test]
fn a_narrow_connection_finding_loses_a_deleted_track_of_another_net_in_the_scene() {
    let path = board_with_a_net_2_track_at("scene-neck-delete", "77.8316");
    assert!(neck_findings_listing_the_net_2_track(&path).contains(&false), "a neck finding of net 1 must list the net 2 track beside it after its own item, or the test proves nothing");
    follows("beside track deleted", &path, deleted(Kiid::parse(BESIDE).unwrap()));
}

#[test]
fn a_narrow_connection_finding_loses_a_track_of_another_net_that_moves_away_in_the_scene() {
    let path = board_with_a_net_2_track_at("scene-neck-away", "77.8316");
    assert!(neck_findings_listing_the_net_2_track(&path).contains(&false), "a neck finding of net 1 must list the net 2 track beside it after its own item, or the test proves nothing");
    follows("beside track moved away", &path, moves(BESIDE, "0mm", "5mm"));
}

#[test]
fn a_narrow_connection_finding_gains_a_track_of_another_net_that_moves_beside_it_in_the_scene() {
    let path = board_with_a_net_2_track_at("scene-neck-arrive", "80.8316");
    assert!(neck_findings_listing_the_net_2_track(&path).is_empty(), "the net 2 track starts out of reach of the neck, or the test proves nothing");
    follows("track moved beside the neck", &path, moves(BESIDE, "0mm", "-3mm"));
}

#[test]
fn a_narrow_connection_finding_that_lists_a_track_of_an_edited_net_is_derived_again_when_the_edit_is_far_from_it_in_the_scene() {
    let path = board_with_a_net_2_track_at("scene-neck-far-edit", "77.8316");
    assert!(neck_findings_listing_the_net_2_track(&path).contains(&false), "a neck finding of net 1 must list the net 2 track beside it after its own item, or the test proves nothing");
    follows("a net 2 track far from the neck moved", &path, moves(FAR_NET_2, "0mm", "-0.5mm"));
}

#[test]
fn a_narrow_connection_finding_that_lists_another_nets_track_first_is_derived_once_when_its_own_net_is_edited_far_from_it_in_the_scene() {
    let path = board_with_tracks("scene-neck-listed-first", &track(BESIDE, "77.8316", 2), &track(FAR_NET_1, "84", 1));
    assert!(neck_findings_listing_the_net_2_track(&path).contains(&true), "a neck finding of net 1 must list the net 2 track before its own items, or the test proves nothing");
    follows("a net 1 track far from the neck moved", &path, moves(FAR_NET_1, "0mm", "-0.5mm"));
}
