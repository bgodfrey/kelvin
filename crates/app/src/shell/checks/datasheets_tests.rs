use std::path::PathBuf;

use kelvin_engine::datasheet_check::{self, sheets};
use serde_json::json;

use super::{Severity, State, close, dismiss, open, select, start};
use crate::shell::agentbar::Home;

fn checked(test: &str) -> (State, PathBuf) {
    let dir = crate::test_ref::scratch(test);
    let source = PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set")).join("kicad/demos/pic_programmer");
    let project = dir.join("pic_programmer");
    std::fs::create_dir_all(&project).unwrap();
    for entry in std::fs::read_dir(&source).unwrap().flatten().filter(|entry| entry.path().is_file()) {
        std::fs::copy(entry.path(), project.join(entry.file_name())).unwrap();
    }
    let mut s = State::blank();
    s.install(crate::shell::open::open(&project.join("pic_programmer.kicad_pro"), s.look(), None).unwrap());
    s.agent_bar.home = Some(Home::in_folder(&dir, Vec::new(), None));
    (s, dir)
}

#[test]
fn a_finding_marks_board_and_sheet_until_it_is_dismissed_and_the_drc_marks_come_back() {
    let (mut s, dir) = checked("datasheet-marks");
    let report = serde_json::from_value(json!({ "parts": ["U1"], "pins": ["U1.1"], "claim": "Pin 1 is on the wrong net", "why": "It floats", "fix": "Tie it low" })).unwrap();
    datasheet_check::report(s.engine.as_ref().unwrap(), report).unwrap();
    open(&mut s);
    let marks = s.checks.datasheets.board_marks().expect("the tab draws its own marks");
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].1, Severity::Warning, "a finding with no checked quote is never an error");
    assert_eq!(s.checks.datasheets.sheet_marks().map(|marks| marks.len()), Some(1));
    let id = s.checks.datasheets.listed[0].id;
    select(&mut s, id);
    assert!(!s.selected.is_empty(), "choosing a finding selects its part");
    s.checks.datasheets.dismissing = Some(rune::TextEdit::new("Intended"));
    dismiss(&mut s);
    assert_eq!(s.checks.datasheets.board_marks(), Some(Vec::new()));
    let kept = datasheet_check::findings(s.engine.as_ref().unwrap()).unwrap();
    assert!(kept[0].dismissed && kept[0].finding.reason.as_deref() == Some("Intended"), "{kept:?}");
    close(&mut s);
    assert_eq!(s.checks.datasheets.board_marks(), None, "closing the tab gives the canvases back to DRC and ERC");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn with_no_agent_the_button_starts_nothing_and_the_typed_draft_stays() {
    let (mut s, dir) = checked("datasheet-no-agent");
    s.agent_bar.edit = rune::TextEdit::new("half a question");
    open(&mut s);
    start(&mut s);
    assert!(s.agent_bar.running.is_none());
    assert_eq!(s.agent_bar.edit.text, "half a question");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn with_no_findings_the_unchecked_parts_stop_the_panel_from_reading_as_all_clear() {
    let (mut s, dir) = checked("datasheet-unchecked");
    let items = serde_json::from_value(json!([{ "parts": ["U1", "U3"], "why": "No order number" }])).unwrap();
    datasheet_check::set_unchecked(s.engine.as_ref().unwrap(), items).unwrap();
    open(&mut s);
    let words = super::nothing_found(s.checks.datasheets.unchecked.as_deref(), false);
    assert!(words.contains("2 parts were not checked"), "{words}");
    super::select_unchecked(&mut s, 0);
    assert_eq!(s.selected.len(), 4, "choosing the row selects both its parts, on the board and on the sheet");
    start(&mut s);
    assert!(s.checks.datasheets.unchecked.is_some(), "a run that does not start keeps the last list");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_kicad_11_board_that_was_not_read_whole_never_reads_as_clean() {
    let words = super::nothing_found(Some(&[]), true);
    assert!(words.contains("not an all-clear"), "{words}");
}

#[test]
fn a_shared_project_cannot_make_open_datasheet_launch_a_program_or_a_strange_address() {
    use crate::shell::datasheet::Document;
    let project = crate::test_ref::scratch("datasheet-open");
    let folder = sheets::folder(&project);
    std::fs::create_dir_all(&folder).unwrap();
    for (name, bytes) in [("run.bat", "@calc"), ("x.command", "#!/bin/sh"), ("page.pdf", "<script>"), ("real.pdf", "%PDF-1.4")] {
        std::fs::write(folder.join(name), bytes).unwrap();
    }
    for name in ["run.bat", "x.command", "page.pdf"] {
        let found = super::opened(&project, name, "https://www.ti.com/a.pdf");
        assert!(found.is_err_and(|why| why.contains("not a PDF")), "{name} would be handed to the system");
    }
    for url in ["file:///C:/Windows/System32/calc.exe", "ms-msdt:/id", "http://127.0.0.1/a.pdf", "https://user@ti.com/a.pdf", "https://printer.local/a.pdf", "\\\\server\\share\\a.exe"] {
        let found = super::opened(&project, "gone.pdf", url);
        assert!(found.is_err(), "{url} would be handed to the system");
    }
    assert!(matches!(super::opened(&project, "real.pdf", ""), Ok(Document::File(file)) if file.ends_with("real.pdf")));
    assert!(matches!(super::opened(&project, "gone.pdf", "https://www.ti.com/a.pdf"), Ok(Document::Url(url)) if url == "https://www.ti.com/a.pdf"));
    std::fs::remove_dir_all(project).unwrap();
}
