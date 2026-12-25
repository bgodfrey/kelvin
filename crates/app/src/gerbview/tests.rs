use std::path::PathBuf;

use kelvin_engine::gerber::OUTDATED_JOB_FILE;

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
