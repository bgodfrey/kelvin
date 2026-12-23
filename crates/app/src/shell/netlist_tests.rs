use std::path::Path;

use serde_json::json;

use super::palette::form::{self};
use super::{State, View, open};

fn subsheets_path() -> &'static str {
    crate::test_ref::demo("simulation/subsheets")
}

fn plugin_form(s: &mut State, directory: &Path) {
    s.export_netlist();
    let form = s.palette.form.as_mut().expect("File > Export Netlist opens its form on the schematic view");
    form.export.as_mut().unwrap().path = rune::TextEdit::new(directory.to_string_lossy().as_ref());
    form.choose("format", "plugin");
}

#[test]
fn a_plugin_exporter_is_added_removed_kept_and_runs_its_command_line_on_the_intermediate_netlist() {
    let source = Path::new(subsheets_path());
    let work = crate::test_ref::scratch("netlist-plugin");
    for entry in std::fs::read_dir(source).unwrap().filter_map(Result::ok).filter(|e| e.path().is_file()) {
        std::fs::copy(entry.path(), work.join(entry.file_name())).unwrap();
    }
    let mut s = State::blank();
    s.install(open::open(&work.join("mainsheet.kicad_pro"), s.look(), None).unwrap());
    s.set_view(View::Schematic);
    let out = work.join("out-plugin");
    plugin_form(&mut s, &out);
    assert!(super::netlist::shown(&json!({ "format": "plugin" }), "plugin_title") && !super::netlist::shown(&json!({ "format": "spice" }), "plugin_command"));
    let command = if cfg!(windows) { "cmd /c type \"%I\" > \"%O\"" } else { "cp \"%I\" \"%O\"" };
    let form = s.palette.form.as_mut().unwrap();
    form.fill("plugin_title", "Copy");
    form.fill("plugin_command", command);
    s.netlist_add_exporter();
    assert_eq!(s.netlist_exporters(), [("Copy".to_owned(), command.to_owned())], "Add Exporter keeps the title and the command line");
    s.netlist_add_exporter();
    assert_eq!(s.netlist_exporters().len(), 1, "a title that exists is refused");
    s.palette.form.as_mut().unwrap().fill("plugin_title", "");
    s.palette.form.as_mut().unwrap().fill("plugin_command", "");
    s.netlist_pick_exporter(0);
    let values = s.palette.form.as_ref().unwrap().values();
    assert_eq!((values["plugin_title"].as_str(), values["plugin_command"].as_str()), (Some("Copy"), Some(command)), "a click on the exporter shows its title and command");
    let edited = if cfg!(windows) { format!("{command} & rem edited") } else { command.replacen("cp", "cp -f", 1) };
    s.palette.form.as_mut().unwrap().fill("plugin_command", &edited);
    form::check(&mut s);
    form::apply(&mut s);
    assert!(s.palette.form.is_none(), "the export ran and closed the form");
    let xml = std::fs::read_to_string(out.join("mainsheet.xml")).expect("the intermediate netlist is written next to the output");
    assert!(xml.contains("<export") && xml.contains("<components>"), "the intermediate file is the XML netlist");
    let produced = std::fs::read_to_string(out.join("mainsheet")).expect("the command writes the output file without extension");
    assert_eq!(produced.replace("\r\n", "\n"), xml.replace("\r\n", "\n"), "%I and %O of the command line are the two files");
    assert_eq!(s.netlist_exporters()[0].1, edited, "the edited command line of a saved exporter is kept at the export");
    plugin_form(&mut s, &out);
    s.netlist_pick_exporter(0);
    s.netlist_remove_exporter();
    assert!(s.netlist_exporters().is_empty(), "Remove Exporter takes the exporter out of the list");
    let _ = std::fs::remove_dir_all(&work);
}
