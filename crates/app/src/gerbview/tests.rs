use std::path::PathBuf;

use kelvin_engine::gerber::{OUTDATED_JOB_FILE, UNSELECTED_LAYER};
use kelvin_engine::pcb::layer::F_CU;

use super::load::Kind;
use super::super::keymap::Action;
use super::super::{State, View};

fn corpus(name: &str) -> PathBuf {
    PathBuf::from(crate::test_ref::corpus(&format!("kicad/qa/data/gerbview/{name}")))
}

fn viewer() -> State {
    let mut s = State::blank();
    s.set_view(View::Gerber);
    s
}

fn finish_loading(s: &mut State) {
    let steps = s.gerbview.loading.take().expect("a read was started").recv().expect("the reading thread answers");
    s.finish_gerbers(steps);
}

fn toast_detail(s: &State, title: &str) -> String {
    s.ui.toasts.iter().find(|toast| toast.title == title).map(|toast| toast.detail.clone()).unwrap_or_else(|| panic!("no toast `{title}` in {:?}", s.ui.toasts.iter().map(|t| &t.title).collect::<Vec<_>>()))
}

#[test]
fn a_job_file_opens_the_plot_files_that_it_lists_and_an_outdated_job_file_is_refused_with_the_message_of_kicad() {
    let plot = corpus("clear_polarity_plane.gbr");
    let directory = crate::test_ref::scratch("job");
    std::fs::copy(&plot, directory.join("top.gbr")).unwrap();
    let job = directory.join("board.gbrjob");
    std::fs::write(&job, r#"{"FilesAttributes":[{"Path":"top.gbr"},{"Path":"gone.gbr"}]}"#).unwrap();
    let outdated = directory.join("old.gbrjob");
    std::fs::write(&outdated, "%TF.GenerationSoftware,KiCad*%\n").unwrap();
    let mut s = viewer();

    s.drop_gerbers(&[job]);
    finish_loading(&mut s);
    assert_eq!(s.gerbview.loaded(), 1, "the listed file that exists is open");
    assert!(s.gerbview.file_at(0).unwrap().name.ends_with("top.gbr"));
    assert!(toast_detail(&s, "Not done").contains("File not found"), "the listed file that is gone is reported");

    s.drop_gerbers(&[outdated]);
    finish_loading(&mut s);
    assert_eq!(s.gerbview.loaded(), 1);
    assert_eq!(toast_detail(&s, "Messages"), OUTDATED_JOB_FILE);
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn export_to_pcb_editor_refuses_an_empty_view_and_writes_a_board_from_the_layers_that_are_mapped_and_refuses_an_inner_layer_without_the_copper() {
    let plot = corpus("clear_polarity_plane.gbr");
    let directory = crate::test_ref::scratch("export");
    let mut s = viewer();
    s.run(Action::GerbExportToPcbnew);
    assert!(s.gerbview.export.is_none());
    assert!(toast_detail(&s, "Export to PCB Editor").contains("None of the Gerber layers contain any data"));

    let copy = directory.join("plane.gbr");
    std::fs::copy(plot, &copy).unwrap();
    s.open_gerber_list(vec![copy], Kind::Gerber);
    finish_loading(&mut s);
    s.run(Action::GerbExportToPcbnew);
    let export = s.gerbview.export.as_mut().expect("the layer map opens");
    assert_eq!(export.mapping, vec![UNSELECTED_LAYER], "no layer is mapped before the choice");

    export.mapping[0] = F_CU.0 + 6;
    s.run_export();
    assert!(toast_detail(&s, "Export to PCB Editor").contains("not have enough copper layers"));
    assert!(s.gerbview.export.is_some(), "the panel stays open");

    s.gerbview.export.as_mut().unwrap().mapping[0] = F_CU.0;
    s.waker = Some(std::sync::Arc::new(|| {}));
    s.run_export();
    assert!(s.engine.is_none() && s.palette.exports.len() == 1, "the board is converted beside the frame, with no project open");
    let started = std::time::Instant::now();
    while !s.palette.exports.is_empty() {
        crate::shell::palette::form_export::poll(&mut s);
        assert!(started.elapsed().as_secs() < 60, "the export did not end");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(s.gerbview.export.is_none(), "the panel closes after the export");
    let file_image = &s.gerbview.files[s.gerbview.slots[0].unwrap()];
    let layers = [kelvin_engine::gerber::ExportLayer { image: &file_image.image, excellon: file_image.excellon, pcb_layer: F_CU.0 }];
    let expected = kelvin_engine::gerber::export_pcb(&layers, s.gerbview.export_copper);
    assert_eq!(std::fs::read_to_string(directory.join("noname.kicad_pcb")).unwrap(), expected);
    let file = directory.join("noname.kicad_pcb");
    assert_eq!(toast_detail(&s, "Exported to PCB Editor"), file.display().to_string());
    let board = kelvin_engine::pcb::parse_board(&std::fs::read_to_string(&file).unwrap()).expect("the exported file is a board that the engine reads");
    assert!(!board.drawings.is_empty() || !board.zones.is_empty() || !board.tracks.is_empty(), "the board holds what the layer drew");
    assert_eq!(board.drawings.iter().filter(|drawing| drawing.layer() == F_CU).count(), 2, "both drawings sit on the mapped layer");
    assert_eq!(board.tracks.iter().filter(|track| track.layer() == F_CU).count(), 1, "the track sits on the mapped layer");
    let _ = std::fs::remove_dir_all(directory);
}
