
use kelvin_engine::settings::toolbar_settings::ToolbarConfiguration;

use super::toolbar_config::ToolbarEditor;

const VIA: &str = "pcbnew.InteractiveDrawing.via";
const SINGLE_TRACK: &str = "pcbnew.InteractiveRouter.SingleTrack";

#[test]
fn the_toolbar_of_the_app_is_written_in_the_file_of_its_editor_and_read_back_and_a_reset_removes_it() {
    let directory = crate::test_ref::scratch("app-toolbars");
    let mut custom = ToolbarConfiguration::default();
    custom.append_action(VIA).append_spacer(30).append_action(SINGLE_TRACK);
    let mut written = super::toolbar_config::Toolbars::default();
    written.set_stored(ToolbarEditor::Board, Some(custom.clone()));
    written.set_stored(ToolbarEditor::Gerber, Some(custom.clone()));
    written.save_to(&directory, ToolbarEditor::Board);
    written.save_to(&directory, ToolbarEditor::Gerber);
    let text = std::fs::read_to_string(directory.join("pcbnew-toolbars.json")).expect("the board toolbar has its file");
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!((json["toolbars"][0]["name"].as_str(), json["toolbars"][0]["contents"][1]["type"].as_str()), (Some("RIGHT"), Some("SPACER")));
    assert!(directory.join("gerbview-toolbars.json").is_file());
    let mut read = super::toolbar_config::Toolbars::default();
    read.load_stored(&directory);
    assert_eq!(read.stored(ToolbarEditor::Board), Some(&custom));
    assert_eq!(read.stored(ToolbarEditor::Gerber), Some(&custom));
    assert_eq!(read.stored(ToolbarEditor::Schematic), None, "an editor without a file keeps the default");
    written.set_stored(ToolbarEditor::Board, None);
    written.save_to(&directory, ToolbarEditor::Board);
    let mut again = super::toolbar_config::Toolbars::default();
    again.load_stored(&directory);
    assert_eq!((again.stored(ToolbarEditor::Board), again.stored(ToolbarEditor::Gerber)), (None, Some(&custom)), "a reset drops the toolbar of one editor only");
    let _ = std::fs::remove_dir_all(&directory);
}
