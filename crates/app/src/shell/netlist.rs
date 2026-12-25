// Port of KiCad 10.0.8 eeschema/dialogs/dialog_export_netlist.cpp (NETLIST_DIALOG) and eeschema/eeschema_jobs_handler.cpp (JobExportNetlist): Export Netlist as the argument form of the netlist job, one output folder and the file that the chosen format names.

use crate::shell::explain::{ErrorKind, explain};
use std::path::Path;

use kelvin_ax::cli::execute;
use kelvin_engine::core::{ArgDef, ArgKind, CommandError, Engine};
use kelvin_engine::jobs::SchNetlistFormat;
use kelvin_engine::sch::bom_plugins::{make_command_line, execute as run_command_line};
use kelvin_engine::sch::netlist::with_netlist;
use kelvin_engine::settings::eeschema_settings::new_eeschema_settings;
use rune::{El, FileDialogOptions, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize};
use serde_json::{Value, json};

use super::job_run::Written;
use super::plot::{output_directory, root_file};
use super::palette::form::{ExportSpec, Extras, Form, JobSpec, Runner, Task, chip};
use super::{State, View};
use crate::dialogs::save_app_settings;
use crate::theme::{Colors, kit, text as ty};
use crate::shell::feedback::Kind;

const PLUGIN: &str = "plugin";
const MAXIMUM_PLUGINS: usize = 8;

const ARGS: [ArgDef; 4] = [
    ArgDef::new("format", ArgKind::Text, "").values(&["kicadsexpr", "kicadxml", "pads", "allegro", "cadstar", "orcadpcb2", "spice", "spicemodel", PLUGIN]).default("\"kicadsexpr\""),
    ArgDef::new("current_sheet_as_root", ArgKind::Bool, "Lists the components of the sheet on view and of the sheets below it.").default("false"),
    ArgDef::new("plugin_title", ArgKind::Text, "Names the exporter in the list."),
    ArgDef::new("plugin_command", ArgKind::Text, "The command line that reads the intermediate netlist: %I is that file, %O the output file without extension, %B its base name and %P the project folder."),
];

const JOB: JobSpec = JobSpec {
    output_note: "Absolute, or relative to the schematic file. Created when it does not exist.",
    notice,
    placeholder: "Path of the folder to write",
    preview,
    extras: Some(&EXTRAS),
    ..JobSpec::to_folder("Export Netlist", "sch.netlist", &ARGS, output_directory, Runner::Worker(run))
};

static EXTRAS: Extras = Extras { remember: |_, _, _| None, movable: &[], below, risk: |_| None };

const SPEC: ExportSpec = ExportSpec {
    shown,
    job: Some(&JOB),
    about: "Writes the netlist of the schematic in the format that your board tool, your simulator or your fab reads.",
    labels: &[("format", "Netlist format"), ("current_sheet_as_root", "Use current sheet as root"), ("plugin_title", "Title"), ("plugin_command", "Netlist command")],
    choices: &[("format", &["KiCad", "KiCad XML", "PADS", "Allegro", "CADSTAR", "OrCAD PCB2", "SPICE", "SPICE model", "Plugin exporter"])],
    ..ExportSpec::EMPTY
};

pub(super) fn shown(values: &Value, name: &str) -> bool {
    match name {
        "current_sheet_as_root" => matches!(values["format"].as_str(), Some("spice" | "spicemodel")),
        "plugin_title" | "plugin_command" => values["format"].as_str() == Some(PLUGIN),
        _ => true,
    }
}

fn notice(engine: &Engine) -> Option<String> {
    super::plot::unsaved(engine).then(|| "Unsaved changes are not in the netlist: save first.".to_owned())
}

fn extension(format: &str) -> &'static str {
    match format {
        PLUGIN => "",
        "kicadxml" => "xml",
        "pads" => "asc",
        "allegro" => "txt",
        "cadstar" => "frp",
        "spice" | "spicemodel" => "cir",
        _ => "net",
    }
}

fn file_name(root: &Path, args: &Value) -> String {
    let stem = root.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    match extension(args["format"].as_str().unwrap_or("kicadsexpr")) {
        "" => stem,
        extension => format!("{stem}.{extension}"),
    }
}

fn run_plugin(engine: &Engine, args: &Value, directory: &Path) -> Result<Task, String> {
    let command = args["plugin_command"].as_str().unwrap_or_default().trim().to_owned();
    let root = root_file(engine).ok_or("The project has no schematic.")?;
    let stem = root.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    let final_file = directory.join(&stem);
    let intermediate = directory.join(format!("{stem}.xml"));
    let directory = directory.to_path_buf();
    let schematic = engine.aside();
    Ok(Box::new(move || -> Result<Written, String> {
        let reply = schematic.query("sch.bom_netlist", &json!({})).map_err(|error| match error {
            CommandError::Refused(reason) => reason.replace("Generating BOM", "Exporting netlist"),
            other => explain(ErrorKind::Engine(&super::words::Names { components: &[], design: Some(schematic.design()) }, &other), &other.to_string(), None).cause,
        })?;
        let xml = reply["xml"].as_str().unwrap_or_default();
        let project_dir = reply["project_dir"].as_str().unwrap_or_default().trim_end_matches(['/', '\\']).to_owned();
        std::fs::create_dir_all(&directory).map_err(|error| explain(ErrorKind::CannotWrite, &error.to_string(), Some(&directory)).cause)?;
        std::fs::write(&intermediate, xml).map_err(|error| explain(ErrorKind::CannotWrite, &error.to_string(), Some(&intermediate)).cause)?;
        let mut files = vec![intermediate.to_string_lossy().into_owned()];
        let mut notes = Vec::new();
        if !command.is_empty() {
            let line = make_command_line(&command, &intermediate, &final_file, &project_dir);
            let result = run_command_line(&line);
            notes.push(line);
            notes.extend(result.output);
            notes.extend(result.errors);
            if result.code != 0 {
                let output = notes.join(" ");
                return Err(explain(ErrorKind::Plugin, &format!("Netlist exporter exited with {}: {output}", result.code), None).cause);
            }
            notes.push("Done.".to_owned());
            if final_file.is_file() {
                files.push(final_file.to_string_lossy().into_owned());
            }
        }
        Ok((files, notes))
    }))
}

fn preview(engine: &Engine, args: &Value) -> Vec<String> {
    root_file(engine).map(|root| vec![file_name(&root, args)]).unwrap_or_default()
}

fn run(engine: &Engine, args: &Value, directory: &Path) -> Result<Task, String> {
    if args["format"].as_str() == Some(PLUGIN) {
        return run_plugin(engine, args, directory);
    }
    let root = root_file(engine).ok_or("The project has no schematic.")?;
    let file = directory.join(file_name(&root, args));
    let format = args["format"].as_str().unwrap_or("kicadsexpr");
    if args["current_sheet_as_root"].as_bool() == Some(true) && matches!(format, "spice" | "spicemodel") {
        let format = if format == "spice" { SchNetlistFormat::Spice } else { SchNetlistFormat::SpiceModel };
        let page = args["current_page"].as_str().unwrap_or_default().to_owned();
        let directory = directory.to_path_buf();
        return Ok(Box::new(move || -> Result<Written, String> {
            let text = with_netlist(&root, |netlist| netlist.write_spice_from_sheet(format, &page))?;
            std::fs::create_dir_all(&directory).map_err(|error| explain(ErrorKind::CannotWrite, &error.to_string(), Some(&directory)).cause)?;
            kelvin_engine::richio::write_text(&file, text.as_bytes()).map_err(|error| explain(ErrorKind::CannotWrite, &error.to_string(), Some(&file)).cause)?;
            Ok((vec![file.to_string_lossy().into_owned()], Vec::new()))
        }));
    }
    let words: Vec<String> = ["kicad-cli", "sch", "export", "netlist", "--format", args["format"].as_str().unwrap_or("kicadsexpr"), "-o"].map(str::to_owned).into_iter().chain([file.to_string_lossy().into_owned(), root.to_string_lossy().into_owned()]).collect();
    Ok(Box::new(move || -> Result<Written, String> {
        let outcome = execute(&words);
        if outcome.code != 0 {
            let message: Vec<&str> = outcome.stderr.lines().chain(outcome.stdout.lines()).map(str::trim).filter(|line| !line.is_empty()).collect();
            return Err(explain(ErrorKind::Job, &message.join(" "), Some(&file)).cause);
        }
        Ok((vec![file.to_string_lossy().into_owned()], Vec::new()))
    }))
}

fn exporters(s: &State) -> Vec<(String, String)> {
    s.ui.eeschema.netlist_plugins.as_array().into_iter().flatten().filter_map(|entry| Some((entry["name"].as_str()?.to_owned(), entry["command"].as_str().unwrap_or_default().to_owned()))).collect()
}

fn typed(s: &State) -> (String, String) {
    let values = s.palette.form.as_ref().map(Form::values).unwrap_or_default();
    let get = |name: &str| values.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
    (get("plugin_title"), get("plugin_command"))
}

fn below(s: &State, c: &Colors) -> Option<(El, f32)> {
    let form = s.palette.form.as_ref()?;
    if form.values().get("format").and_then(Value::as_str) != Some(PLUGIN) {
        return None;
    }
    let kit = kit(c);
    let (title, _) = typed(s);
    let list = exporters(s);
    let chips = list.iter().enumerate().map(|(index, (name, _))| {
        let on = *name == title;
        chip(format!("netlist-exporter-{index}"), name.clone(), on, c).on_press(move |s: &mut State| s.netlist_pick_exporter(index))
    });
    let known = list.iter().any(|(name, _)| *name == title);
    let buttons = row()
        .gap(8.0)
        .child(Button::new("Add Exporter").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(|s: &mut State| s.netlist_add_exporter()).build(&kit).key("netlist-add-exporter"))
        .child(Button::new("Remove Exporter").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).disabled(!known).on_press(|s: &mut State| s.netlist_remove_exporter()).build(&kit).key("netlist-remove-exporter"))
        .child(Button::new("Browse Scripts…").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press_tx(browse_scripts).build(&kit).key("netlist-browse-scripts"));
    let label = if list.is_empty() { "No exporter is saved yet.".to_owned() } else { "Exporters".to_owned() };
    let line = col().gap(8.0).w_full().child(text(label).font(ty::LABEL).color(c.ink_muted)).child(row().gap(6.0).wrap().children(chips)).child(buttons);
    Some((line, 96.0))
}

fn browse_scripts(_: &mut State, tx: &mut Tx) {
    let options = FileDialogOptions { title: "Generator File".into(), ..FileDialogOptions::default() };
    tx.open_file(options, |s: &mut State, result: rune::FileDialogResult, _: &mut Tx| {
        if let Ok(Some(path)) = result {
            s.netlist_browse_exporter(&path);
        }
    });
}

fn script_command(path: &Path) -> String {
    let file = path.to_string_lossy();
    match path.extension().map(|extension| extension.to_string_lossy().into_owned()).unwrap_or_default().as_str() {
        "xsl" => format!("xsltproc -o \"%O\" \"{file}\" \"%I\""),
        "exe" | "" => format!("\"{file}\" > \"%O\" < \"%I\""),
        "py" => format!("python \"{file}\" \"%I\" \"%O\""),
        _ => format!("\"{file}\""),
    }
}

impl State {
    fn netlist_store_exporters(&mut self, list: &[(String, String)]) {
        self.ui.eeschema.netlist_plugins = Value::Array(list.iter().map(|(name, command)| json!({ "name": name, "path": "", "command": command })).collect());
        save_app_settings(new_eeschema_settings, &self.ui.eeschema);
    }

    pub fn netlist_pick_exporter(&mut self, index: usize) {
        let Some((name, command)) = exporters(self).get(index).cloned() else { return };
        if let Some(form) = self.palette.form.as_mut() {
            form.fill("plugin_title", &name);
            form.fill("plugin_command", &command);
        }
    }

    pub fn netlist_add_exporter(&mut self) {
        let (title, command) = typed(self);
        let mut list = exporters(self);
        if title.is_empty() {
            self.say(Kind::Refusal { near: None }, "Export Netlist", "You must provide a netlist generator title");
        } else if list.iter().any(|(name, _)| *name == title) {
            self.say(Kind::Refusal { near: None }, "Export Netlist", "This plugin already exists.");
        } else if list.len() >= MAXIMUM_PLUGINS {
            self.say(Kind::Refusal { near: None }, "Export Netlist", "Maximum number of plugins already added to dialog.");
        } else {
            list.push((title, command));
            self.netlist_store_exporters(&list);
        }
    }

    pub fn netlist_remove_exporter(&mut self) {
        let (title, _) = typed(self);
        let mut list = exporters(self);
        let before = list.len();
        list.retain(|(name, _)| *name != title);
        if list.len() == before {
            return;
        }
        self.netlist_store_exporters(&list);
        if let Some(form) = self.palette.form.as_mut() {
            form.fill("plugin_title", "");
            form.fill("plugin_command", "");
        }
    }

    pub fn netlist_browse_exporter(&mut self, path: &Path) {
        let Some(form) = self.palette.form.as_mut() else { return };
        form.fill("plugin_command", &script_command(path));
        if typed_title_is_empty(form) {
            form.fill("plugin_title", &path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default());
        }
    }

    pub(super) fn netlist_remember_edits(&mut self) {
        let (title, command) = typed(self);
        let mut list = exporters(self);
        if let Some(entry) = list.iter_mut().find(|(name, saved)| *name == title && *saved != command) {
            entry.1 = command;
            self.netlist_store_exporters(&list);
        }
    }

    pub(super) fn export_netlist(&mut self) {
        if self.ui.view != View::Schematic {
            self.say(Kind::Refusal { near: None }, "Export Netlist", "The netlist is made from the schematic: open the schematic first.");
            return;
        }
        self.open_export_form(&SPEC, "Export Netlist", "The project has no schematic.");
    }
}

fn typed_title_is_empty(form: &Form) -> bool {
    form.values().get("plugin_title").and_then(Value::as_str).unwrap_or_default().is_empty()
}

pub mod scenes {
    use super::super::{State, View};

    pub fn plugin(s: &mut State) {
        open(s);
        s.ui.eeschema.netlist_plugins = serde_json::json!([{ "name": "Reference list", "path": "", "command": "python \"list.py\" \"%I\" \"%O\"" }, { "name": "Pads", "path": "", "command": "xsltproc -o \"%O\" \"pads.xsl\" \"%I\"" }]);
        if let Some(form) = s.palette.form.as_mut() {
            form.choose("format", "plugin");
        }
        s.netlist_pick_exporter(0);
        crate::shell::palette::form::check(s);
    }

    pub fn open(s: &mut State) {
        s.set_view(View::Schematic);
        s.export_netlist();
    }

    pub fn spice(s: &mut State) {
        open(s);
        s.fill_form(|form| {
            form.choose("format", "spice");
            form.toggle("current_sheet_as_root", true);
        });
    }
}
