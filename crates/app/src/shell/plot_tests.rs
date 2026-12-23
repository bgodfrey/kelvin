use std::path::{Path, PathBuf};

use serde_json::json;

use super::palette::form::{self, Outcome};
use super::State;

pub(super) static ONE_PLOT_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

use crate::test_ref::pic_schematic as schematic;

fn plot_current_page_svg(s: &mut State, directory: &Path) -> String {
    let _ = std::fs::remove_dir_all(directory);
    s.plot();
    let form = s.palette.form.as_mut().expect("File > Plot opens its form on the schematic view");
    form.export.as_mut().unwrap().path = rune::TextEdit::new(directory.to_string_lossy().as_ref());
    form.choose("format", "svg");
    form.toggle("plot_all", false);
    form::check(s);
    form::apply(s);
    let outcome = s.palette.form.as_ref().map(|form| format!("{:?}", matches!(form.outcome, Outcome::Failed(_))));
    assert!(s.palette.form.is_none(), "the plot ran and closed the form: {outcome:?}");
    let file = std::fs::read_dir(directory).unwrap().filter_map(Result::ok).map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "svg")).expect("the plot wrote an SVG file");
    std::fs::read_to_string(file).unwrap()
}

fn leftover_copies() -> Vec<PathBuf> {
    let prefix = format!("kelvin-plot-{}-", std::process::id());
    std::fs::read_dir(std::env::temp_dir()).unwrap().filter_map(Result::ok).map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&prefix))).collect()
}

#[test]
fn the_plot_takes_the_sheet_in_memory_and_leaves_the_file_and_no_copy_behind() {
    let _one = ONE_PLOT_AT_A_TIME.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut s = schematic();
    let directory = crate::test_ref::scratch("plot-memory-test");
    let saved = plot_current_page_svg(&mut s, &directory);
    let root = s.engine.as_ref().unwrap().design().file(kelvin_engine::core::DocId::Screen(0)).to_path_buf();
    let on_disk = std::fs::read(&root).unwrap();
    let call = kelvin_engine::core::Call { command: "schematic.set_page_settings".into(), args: json!({ "paper": "A3", "title": "Plotted before saving" }) };
    s.engine.as_mut().unwrap().apply_batch(&[call]).unwrap();
    assert!(super::plot::unsaved(s.engine.as_ref().unwrap()), "the edit is not saved");
    s.plot();
    assert!(!matches!(s.palette.form.as_ref().unwrap().outcome, Outcome::Failed(_) | Outcome::Missing(_)), "unsaved changes no longer stop the plot");
    s.palette.form = None;
    let unsaved = plot_current_page_svg(&mut s, &directory);
    assert_ne!(saved, unsaved, "the plot shows the edit that is not saved");
    assert!(unsaved.contains("A3") || unsaved.contains("420"), "the plot has the new paper size");
    assert_eq!(std::fs::read(&root).unwrap(), on_disk, "the plot does not write the schematic");
    assert!(leftover_copies().is_empty(), "the copy of the sheets is removed: {:?}", leftover_copies());
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn an_export_that_ends_after_its_form_closed_still_says_whether_the_file_was_written() {
    let mut s = schematic();
    let results = [
        (Ok((vec!["plot.svg".to_owned()], Vec::new())), "Wrote "),
        (Err("Failed to create file 'plot.svg': Access is denied.".to_owned()), "Failed to create file 'plot.svg'"),
    ];
    for (result, said) in results {
        s.ui.toasts.clear();
        s.plot();
        let (send, done) = std::sync::mpsc::channel();
        super::palette::form_export::follow(&mut s, done);
        form::close(&mut s);
        assert!(s.palette.form.is_none());
        send.send(result).unwrap();
        super::palette::form_export::poll(&mut s);
        assert!(s.ui.toasts.iter().any(|toast| toast.detail.starts_with(said)), "no toast says {said}");
    }
}
