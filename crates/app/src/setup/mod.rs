// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_board_setup.cpp, eeschema/dialogs/dialog_schematic_setup.cpp,
// common/widgets/paged_dialog.cpp and pcbnew/dialogs/dialog_import_settings.cpp.


mod bom_presets;
mod buses;
mod component_classes;
mod constraints;
mod defaults;
mod embedded;
mod field_names;
mod fields;
mod finish;
mod formatting;
mod hatch;
mod import;
mod layers;
mod mask_paste;
mod zone_defaults;
mod net_classes;
mod pin_map;
mod profiles;
pub mod rule_editor;
mod rules;
mod rules_complete;
mod sch_annotation;
mod sch_formatting;
mod search;
mod severities;
mod sizes;
mod stackup;
mod teardrops;
#[cfg(test)]
mod tests;
mod text_variables;
mod tuning;

use kelvin_engine::core::setup::read_page;
use kelvin_engine::core::{Author, Call, Transaction};
use kelvin_engine::libeval::units::EdaUnits;
use kelvin_engine::project::project_file::ProjectFile;
use rune::{Color, Cursor, El, col, el, row, spacer, text};
use rune_kit::Kit;
use serde_json::{Value, json};

pub use import::Import;

use crate::shell::chrome::{self, glide, hovered};
use crate::shell::confirm;
use crate::shell::{List, State, dialog_shell, parts};
use crate::theme::space::HEADER_H;
use crate::theme::{Colors, radius, size, space, step, text as ty};

const WIDTH: f32 = 1120.0;
const HEIGHT: f32 = 720.0;
const MIN_WIDTH: f32 = 1040.0;
const MIN_HEIGHT: f32 = 620.0;
const TREE_W: f32 = 220.0;
const NARROW_FOOTER: f32 = 720.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Board,
    Schematic,
}

pub(crate) fn setup_page(s: &mut crate::shell::State, action: crate::shell::keymap::Action, title: &str) {
    if action == crate::shell::keymap::Action::SchematicSetup {
        s.set_view(crate::shell::View::Schematic);
    }
    s.run(action);
    if let Some(d) = s.setup.as_mut() {
        d.current = d.page_index(title);
    }
}

impl Kind {
    pub fn title(self) -> &'static str {
        match self {
            Kind::Board => "Board Setup",
            Kind::Schematic => "Schematic Setup",
        }
    }
}

pub enum Body {
    TextVariables(text_variables::Draft),
    NetClasses(net_classes::Draft),
    Severities(severities::Draft),
    Constraints(constraints::Draft),
    Sizes(sizes::Draft),
    Teardrops(teardrops::Draft),
    Tuning(tuning::Draft),
    MaskPaste(mask_paste::Draft),
    Formatting(formatting::Draft),
    ComponentClasses(component_classes::Draft),
    Layers(layers::Draft),
    Rules(rules::Draft),
    Defaults(defaults::Draft),
    Stackup(stackup::Draft),
    Finish(finish::Draft),
    Hatch(hatch::Draft),
    Profiles(profiles::Draft),
    SchFormatting(sch_formatting::Draft),
    SchAnnotation(sch_annotation::Draft),
    FieldNames(field_names::Draft),
    PinMap(pin_map::Draft),
    Buses(buses::Draft),
    BomPresets(bom_presets::Draft),
    Embedded(embedded::Draft),
}

pub struct Page {
    pub group: &'static str,
    pub title: &'static str,
    query: &'static str,
    import: &'static str,
    command: &'static str,
    pub body: Body,
    loaded: Option<Value>,
    changed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    pub page: usize,
    pub field: String,
    pub message: String,
}

pub struct Dialog {
    pub kind: Kind,
    pub pages: Vec<Page>,
    pub current: usize,
    pub fault: Option<Fault>,
    pub import: Option<Import>,
    pub help: Option<crate::syntax_help::Document>,
    pub menu: Option<String>,
    pub units: EdaUnits,
    pub kit: Kit,
    hint: Kit,
    search: rune::TextEdit,
    delete_removed: bool,
}

use crate::theme::kit;

impl Dialog {
    fn select(&mut self, index: usize) {
        let page = &mut self.pages[self.current];
        page.changed = page.is_changed(self.units);
        self.current = index;
        self.menu = None;
    }

    fn changed_pages(&self) -> usize {
        self.pages.iter().enumerate().filter(|(index, page)| if *index == self.current { page.is_changed(self.units) } else { page.changed }).count()
    }

    fn status_line(&self) -> (Option<String>, bool) {
        if let Some(fault) = &self.fault {
            return (Some(format!("{}: {}", self.pages[fault.page].title, fault.message)), true);
        }
        let changed = self.changed_pages();
        let noun = if changed == 1 { "section" } else { "sections" };
        ((changed > 0).then(|| format!("{changed} {noun} changed. Apply settings to keep them.")), false)
    }

    pub fn page_index(&self, title: &str) -> usize {
        self.pages.iter().position(|page| page.title == title).unwrap_or_else(|| panic!("{} has a page {title}", self.kind.title()))
    }
}

pub fn dialog(s: &mut State) -> &mut Dialog {
    s.setup.as_mut().expect("the setup dialog is open")
}

fn hint_kit(s: &State) -> &Kit {
    &s.setup.as_ref().expect("the setup dialog is open").hint
}

pub fn body(s: &State) -> &Body {
    let d = s.setup.as_ref().expect("the setup dialog is open");
    &d.pages[d.current].body
}

pub fn toggle_menu(s: &mut State, key: &str) {
    let d = dialog(s);
    d.menu = if d.menu.as_deref() == Some(key) { None } else { Some(key.to_owned()) };
}

pub fn body_mut(s: &mut State) -> &mut Body {
    let d = dialog(s);
    &mut d.pages[d.current].body
}

type Layout = (&'static str, &'static str, &'static str, &'static str, &'static str);

fn layout(kind: Kind) -> Vec<Layout> {
    match kind {
        Kind::Board => vec![
            ("Board Stackup", "Board Editor Layers", "board_layers", "Board layers and physical stackup", "board_layers.set"),
            ("Board Stackup", "Physical Stackup", "board_stackup", "Board layers and physical stackup", "board_stackup.set"),
            ("Board Stackup", "Board Finish", "board_finish", "Board layers and physical stackup", "board_finish.set"),
            ("Board Stackup", "Solder Mask/Paste", "mask_paste", "Solder mask/paste defaults", "mask_paste.set"),
            ("Board Stackup", "Zone Hatch Offsets", "zone_hatch_offsets", "Zone hatched fill offsets", "zone_hatch_offsets.set"),
            ("Text & Graphics", "Defaults", "board_defaults", "Text & graphics default properties", "board_defaults.set"),
            ("Text & Graphics", "Formatting", "board_formatting", "Text & graphics formatting", "board_formatting.set"),
            ("Text & Graphics", "Text Variables", "text_variables", "", "text_variables.set"),
            ("Design Rules", "Constraints", "constraints", "Design rule constraints", "constraints.set"),
            ("Design Rules", "Pre-defined Sizes", "predefined_sizes", "Predefined track & via dimensions", "predefined_sizes.set"),
            ("Design Rules", "Teardrops", "teardrops", "Teardrop defaults", "teardrops.set"),
            ("Design Rules", "Length-tuning Patterns", "tuning_patterns", "Length-tuning pattern defaults", "tuning_patterns.set"),
            ("Design Rules", "Tuning Profiles", "tuning_profiles", "Tuning Profiles", "tuning_profiles.set"),
            ("Design Rules", "Net Classes", "net_classes", "Net classes", "net_classes.set"),
            ("Design Rules", "Component Classes", "component_classes", "Component classes", "component_classes.set"),
            ("Design Rules", "Custom Rules", "custom_rules", "Custom rules", "custom_rules.set"),
            ("Design Rules", "Violation Severity", "board_severities", "Violation severities", "drc_severities.set"),
            ("Board Data", "Embedded Files", "embedded_files", "", "board.set_embedded_fonts"),
        ],
        Kind::Schematic => vec![
            ("General", "Formatting", "schematic_formatting", "Formatting preferences", "schematic_formatting.set"),
            ("General", "Annotation", "schematic_annotation", "Annotation preferences", "schematic_annotation.set"),
            ("General", "Field Name Templates", "field_name_templates", "Field name templates", "field_name_templates.set"),
            ("General", "BOM Presets", "bom_presets", "BOM presets", "bom_presets.set"),
            ("Electrical Rules", "Violation Severity", "schematic_severities", "Violation severities", "erc_severities.set"),
            ("Electrical Rules", "Pin Conflicts Map", "pin_map", "Pin conflict map", "pin_map.set"),
            ("Project", "Net Classes", "net_classes", "Net classes", "net_classes.set"),
            ("Project", "Bus Alias Definitions", "bus_aliases", "Bus alias definitions", "bus_aliases.set"),
            ("Project", "Text Variables", "text_variables", "Text variables", "text_variables.set"),
            ("Schematic Data", "Embedded Files", "embedded_files", "", "sch.set_embedded_fonts"),
        ],
    }
}

fn page_value(engine: &kelvin_engine::core::Engine, kind: Kind, query: &str) -> Value {
    match query {
        "embedded_files" => embedded::value(engine, kind),
        _ => engine.query("setup", &json!({ "page": query })).expect("the setup query reads every page"),
    }
}

fn fill(kind: Kind, query: &str, value: &Value, units: EdaUnits) -> Body {
    match query {
        "text_variables" => Body::TextVariables(text_variables::Draft::load(value)),
        "net_classes" => Body::NetClasses(net_classes::Draft::load(value, units, kind == Kind::Schematic)),
        "board_severities" | "schematic_severities" => Body::Severities(severities::Draft::load(value)),
        "constraints" => Body::Constraints(constraints::Draft::load(value, units)),
        "predefined_sizes" => Body::Sizes(sizes::Draft::load(value, units)),
        "teardrops" => Body::Teardrops(teardrops::Draft::load(value, units)),
        "tuning_patterns" => Body::Tuning(tuning::Draft::load(value, units)),
        "mask_paste" => Body::MaskPaste(mask_paste::Draft::load(value, units)),
        "board_formatting" => Body::Formatting(formatting::Draft::load(value)),
        "component_classes" => Body::ComponentClasses(component_classes::Draft::load(value)),
        "board_layers" => Body::Layers(layers::Draft::load(value)),
        "custom_rules" => Body::Rules(rules::Draft::load(value)),
        "board_defaults" => Body::Defaults(defaults::Draft::load(value, units)),
        "board_stackup" => Body::Stackup(stackup::Draft::load(value, units)),
        "board_finish" => Body::Finish(finish::Draft::load(value)),
        "zone_hatch_offsets" => Body::Hatch(hatch::Draft::load(value, units)),
        "tuning_profiles" => Body::Profiles(profiles::Draft::load(value, units)),
        "schematic_formatting" => Body::SchFormatting(sch_formatting::Draft::load(value, units)),
        "schematic_annotation" => Body::SchAnnotation(sch_annotation::Draft::load(value)),
        "field_name_templates" => Body::FieldNames(field_names::Draft::load(value)),
        "pin_map" => Body::PinMap(pin_map::Draft::load(value)),
        "bus_aliases" => Body::Buses(buses::Draft::load(value)),
        "bom_presets" => Body::BomPresets(bom_presets::Draft::load(value)),
        "embedded_files" => Body::Embedded(embedded::Draft::load(value)),
        _ => unreachable!("a page of the layout"),
    }
}

impl Body {
    fn args(&self, units: EdaUnits) -> Result<Value, (String, String)> {
        match self {
            Body::TextVariables(d) => d.args(),
            Body::NetClasses(d) => d.args(units),
            Body::Severities(d) => Ok(d.args()),
            Body::Constraints(d) => d.args(units),
            Body::Sizes(d) => d.args(units),
            Body::Teardrops(d) => d.args(units),
            Body::Tuning(d) => d.args(units),
            Body::MaskPaste(d) => d.args(units),
            Body::Formatting(d) => d.args(),
            Body::ComponentClasses(d) => Ok(d.args()),
            Body::Layers(d) => Ok(d.args()),
            Body::Rules(d) => Ok(d.args()),
            Body::Defaults(d) => d.args(units),
            Body::Stackup(d) => d.args(units),
            Body::Finish(d) => Ok(d.args()),
            Body::Hatch(d) => d.args(units),
            Body::Profiles(d) => d.args(units),
            Body::SchFormatting(d) => d.args(),
            Body::SchAnnotation(d) => d.args(),
            Body::FieldNames(d) => Ok(d.args()),
            Body::PinMap(d) => Ok(d.args()),
            Body::Buses(d) => d.args(),
            Body::BomPresets(d) => Ok(d.args()),
            Body::Embedded(d) => Ok(d.args()),
        }
    }
}

impl Page {
    fn new(kind: Kind, (group, title, query, import, command): Layout, value: &Value, units: EdaUnits) -> Page {
        let body = fill(kind, query, value, units);
        let loaded = body.args(units).ok();
        Page { group, title, query, import, command, body, loaded, changed: false }
    }

    fn is_changed(&self, units: EdaUnits) -> bool {
        matches!(&self.body, Body::Embedded(d) if d.has_file_changes()) || self.body.args(units).ok() != self.loaded
    }

    fn call(&self, units: EdaUnits) -> Result<Option<Call>, (String, String)> {
        let mut args = self.body.args(units)?;
        if self.loaded.as_ref() == Some(&args) {
            return Ok(None);
        }
        if let (Body::Teardrops(_) | Body::Constraints(_) | Body::MaskPaste(_) | Body::Formatting(_) | Body::Defaults(_) | Body::SchFormatting(_) | Body::SchAnnotation(_), Some(Value::Object(loaded)), Value::Object(fields)) = (&self.body, &self.loaded, &mut args) {
            fields.retain(|key, value| loaded.get(key) != Some(value));
        }
        Ok(Some(Call { command: self.command.to_owned(), args }))
    }
}

impl State {
    pub fn open_setup(&mut self, kind: Kind) {
        let Some(engine) = &self.engine else {
            self.say(crate::shell::feedback::Kind::Refusal { near: None }, kind.title(), "Open a project first.");
            return;
        };
        if engine.project.is_none() {
            self.say(crate::shell::feedback::Kind::Refusal { near: None }, kind.title(), "The design has no project file (.kicad_pro), so it has no project settings.");
            return;
        }
        let units = self.doc.cursor.units.eda();
        let pages = layout(kind)
            .into_iter()
            .map(|page| {
                let value = page_value(engine, kind, page.2);
                let mut page = Page::new(kind, page, &value, units);
                if let Body::Rules(draft) = &mut page.body
                    && value["exists"] == true
                {
                    draft.compile(engine);
                }
                page
            })
            .collect();
        self.ui.palette_open = false;
        let kit = kit(&self.theme.c);
        self.setup = Some(Box::new(Dialog {
            kind, pages, current: 0, search: rune::TextEdit::default(), fault: None, import: None, help: None, menu: None,
            units, hint: fields::placeholder_kit(&kit), kit, delete_removed: false,
        }));
    }

    pub fn apply_setup(&mut self) {
        let Some(d) = self.setup.as_mut() else { return };
        let mut calls = Vec::new();
        let mut pages = Vec::new();
        let mut failed = None;
        let mut asked = None;
        for (index, page) in d.pages.iter_mut().enumerate() {
            if let Body::FieldNames(draft) = &mut page.body
                && draft.ask()
            {
                asked = Some(index);
                break;
            }
            if let Body::Embedded(draft) = &page.body {
                for call in draft.op_calls(d.kind) {
                    calls.push(call);
                    pages.push(index);
                }
            }
            match page.call(d.units) {
                Ok(Some(call)) => {
                    calls.push(call);
                    pages.push(index);
                }
                Ok(None) => {}
                Err(error) => {
                    failed = Some((index, error));
                    break;
                }
            }
        }
        if let Some(index) = asked {
            d.search.clear();
            d.select(index);
            return;
        }
        if let Some((index, (field, message))) = failed {
            if let Body::Defaults(draft) = &mut d.pages[index].body {
                draft.truncate_thickness(d.units);
            }
            d.search.clear();
            d.select(index);
            d.fault = Some(Fault { page: index, field, message });
            return;
        }
        let label = d.kind.title().to_owned();
        if calls.is_empty() {
            self.setup = None;
            return;
        }
        let removed = calls
            .iter()
            .find(|call| call.command == "board_layers.set")
            .zip(self.engine.as_ref())
            .map(|(call, engine)| kelvin_engine::core::setup::items_on_removed_layers(engine.design().pcb(), &call.args["layers"], d.units))
            .unwrap_or_default();
        if !removed.is_empty() {
            if !std::mem::take(&mut d.delete_removed) {
                let (ids, descriptions): (Vec<_>, Vec<_>) = removed.into_iter().map(|item| (item.id, item.description)).unzip();
                let warning = confirm::Dialog::items_list(
                    "Delete items on removed layers",
                    "Items have been found on removed layers. This operation will delete all items from removed layers and cannot be undone.",
                    "Show Details",
                    descriptions,
                    move |s, index| {
                        if let Some(&id) = ids.get(index) {
                            std::sync::Arc::make_mut(&mut s.selected).clear();
                            std::sync::Arc::make_mut(&mut s.selected).insert(id);
                        }
                    },
                    |s, answer| {
                        if answer.reply == confirm::Reply::Ok {
                            dialog(s).delete_removed = true;
                            s.apply_setup();
                        }
                    },
                )
                .buttons(&[(confirm::Reply::Ok, "Delete items"), (confirm::Reply::Cancel, "Cancel")], Some(confirm::Reply::Cancel))
                .destructive(confirm::Reply::Ok);
                confirm::show(self, warning);
                return;
            }
            for call in calls.iter_mut().filter(|call| call.command == "board_layers.set") {
                call.args["delete_items"] = json!(true);
            }
        }
        let Some(engine) = self.engine.as_mut() else { return };
        match engine.apply(Transaction { label: label.clone(), author: Author::Human, calls }) {
            Ok(applied) => {
                pages.dedup();
                let message = if let [index] = pages.as_slice() {
                    format!("{} updated.", d.pages[*index].title)
                } else {
                    format!("Updated {} sections.", pages.len())
                };
                self.setup = None;
                self.say(crate::shell::feedback::Kind::HiddenEdit { undo: true }, label, message);
                self.refresh_after(&applied.diff);
                self.refresh_net_colors();
            }
            Err(error) => {
                let d = dialog(self);
                let page = pages[error.index];
                d.search.clear();
                d.select(page);
                d.fault = Some(Fault { page, field: String::new(), message: error.error.to_string() });
            }
        }
    }
}

pub fn scene_error(s: &mut State) {
    s.open_setup(Kind::Board);
    let Some(d) = s.setup.as_mut() else { return };
    d.current = d.page_index("Constraints");
    if let Body::Constraints(draft) = &mut d.pages[d.current].body
        && let Some(constraints::Field::Length(drill)) = draft.fields.iter_mut().nth(constraints::index_of("rules.min_through_hole_diameter"))
    {
        drill.edit = rune::TextEdit::new("0.01");
    }
    s.apply_setup();
}

pub fn scene_removed_layer_items(s: &mut State) {
    for (index, text) in ["Fixture note", "Rework area", "Keep clear"].into_iter().enumerate() {
        let y = 10_000_000 + index as i64 * 3_000_000;
        s.engine_apply(Call { command: "board.add_text".into(), args: json!({ "layer": "Dwgs.User", "at": [20_000_000, y], "text": text }) }).expect("scene board-setup-removed-layer-items: board.add_text");
    }
    s.engine_apply(Call { command: "board.add_line".into(), args: json!({ "layer": "Dwgs.User", "start": [10_000_000, 10_000_000], "end": [60_000_000, 10_000_000] }) }).expect("scene board-setup-removed-layer-items: board.add_line");
    s.open_setup(Kind::Board);
    let Some(d) = s.setup.as_mut() else { return };
    d.current = d.page_index("Board Editor Layers");
    if let Body::Layers(draft) = &mut d.pages[d.current].body {
        draft.set_enabled("Dwgs.User", false);
    }
    s.apply_setup();
    confirm::toggle_details(s);
    confirm::select_list(s, 0);
}

pub fn scene_component_classes(s: &mut State) {
    s.open_setup(Kind::Board);
    let Some(d) = s.setup.as_mut() else { return };
    d.current = d.page_index("Component Classes");
    let value = json!({
        "sheet_component_classes": true,
        "assignments": [
            { "component_class": "Power", "match_all": false, "conditions": [
                { "type": "REFERENCE", "primary": "U1,U2", "secondary": "" },
                { "type": "SIDE", "primary": "Front", "secondary": "" },
            ] },
            { "component_class": "Analog", "match_all": true, "conditions": [
                { "type": "FOOTPRINT_FIELD", "primary": "Domain", "secondary": "analog" },
                { "type": "ROTATION", "primary": "90", "secondary": "" },
            ] },
        ],
    });
    d.pages[d.current].body = Body::ComponentClasses(component_classes::Draft::load(&value));
}

pub fn scene_rules_complete(s: &mut State) {
    s.open_setup(Kind::Board);
    let Some(d) = s.setup.as_mut() else { return };
    d.current = d.page_index("Custom Rules");
    let mut draft = rules::Draft::load(&json!({ "text": "(rule \"pads_on_gnd\"\n\t(condition \"A.Type == 'Pad'\")\n\t(constraint hole" }));
    draft.complete_at_end(&rules_complete::Names::default());
    d.pages[d.current].body = Body::Rules(draft);
}

pub fn scene_field_names(s: &mut State) {
    field_names::scene(s);
}

pub fn scene_bom_presets(s: &mut State) {
    bom_presets::scene(s);
}

pub fn scene_buses(s: &mut State) {
    buses::scene(s);
}

pub fn scene_field_names_space(s: &mut State) {
    field_names::scene_space(s);
    s.apply_setup();
}

pub fn scene_teardrops_error(s: &mut State) {
    teardrops::scene_error(s);
}

pub fn scene_tuning_profiles(s: &mut State) {
    s.open_setup(Kind::Board);
    let Some(d) = s.setup.as_mut() else { return };
    d.current = d.page_index("Tuning Profiles");
    profiles::scene(s);
}

pub fn scene_import(s: &mut State) {
    s.open_setup(Kind::Board);
    import::open(s);
    let source = crate::test_ref::reference("kicad/demos/video/video.kicad_pcb");
    let dir = crate::shell::scene_dir::SceneDir::new("setup-import");
    let path = dir.path().join("video.kicad_pcb");
    for extension in ["kicad_pcb", "kicad_pro"] {
        crate::test_ref::copy_writable(&source.with_extension(extension), &path.with_extension(extension));
    }
    s.manager.scene_dir = Some(dir);
    if let Some(import) = dialog(s).import.as_mut() {
        import.path = rune::TextEdit::new(path.to_string_lossy().as_ref());
        import.chosen[0] = true;
        import.chosen[2] = true;
    }
}

pub fn scene_import_sheet(s: &mut State) {
    import::open(s);
}

fn tree(s: &State, d: &Dialog, c: &Colors) -> El {
    let mut rows = Vec::new();
    let mut pages_at = Vec::new();
    let query = d.search.text.trim().to_lowercase();
    let matches: Vec<_> = d.pages.iter().enumerate().filter(|(_, page)| page.matches(&query)).collect();
    for group in matches.chunk_by(|a, b| a.1.group == b.1.group) {
        rows.push(row().h(space::ROW_H).px(space::ROW_PAD).items_center()
            .child(parts::section_heading(c, group[0].1.group))
            .child(spacer())
            .child(text(group.len().to_string()).font(ty::FIGURE).color(c.ink)));
        pages_at.push(None);
        for &(index, page) in group {
            let current = index == d.current;
            let faulted = d.fault.as_ref().is_some_and(|f| f.page == index);
            let changed = if current { page.is_changed(d.units) } else { page.changed };
            let mark: Option<Color> = if faulted { Some(c.error) } else { changed.then_some(c.edited_dot) };
            let label = if faulted { format!("{}, error", page.title) } else if changed { format!("{}, changed", page.title) } else { page.title.to_owned() };
            let tab = row()
                .key(format!("setup-page-{index}"))
                .h(space::ROW_H)
                .pl(space::DIALOG_PAD)
                .pr(space::ROW_PAD)
                .gap(step::S2H)
                .items_center()
                .radius(radius::ROW)
                .cursor(Cursor::Pointer)
                .press(c.pressed)
                .role("tab")
                .focusable(true)
                .checked(current)
                .label(label)
                .on_press_tx(move |s: &mut State, tx| {
                    tx.instant();
                    dialog(s).select(index);
                })
                .child(text(page.title).font(if current { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink).grow(1.0).min_w(0.0).truncate().help_when_truncated(page.title))
                .children(mark.map(|ink| el().size(size::DOT, size::DOT).radius(radius::FULL).fill(ink).a11y_hidden()));
            rows.push(chrome::row_state(tab, c, if current { chrome::RowState::Selected } else { chrome::RowState::Rest }));
            pages_at.push(Some(index));
        }
    }
    if rows.is_empty() {
        return search::no_results(s);
    }
    let hover = hovered(s, List::Setup).filter(|&i| pages_at.get(i).copied().flatten().is_some_and(|page| page != d.current));
    let count = rows.len();
    crate::shell::chrome::scrolled(col()
        .key("setup-tree")
        .w(TREE_W)
        .grow(1.0)
        .min_h(0.0)
        .px(radius::SHEET_INSET)
        .pb(8.0)
        .child(glide(List::Setup, hover, space::ROW_H, count, rows, c))
        )
}

const RESETTABLE: [&str; 2] = ["schematic_annotation", "pin_map"];

fn reset_page(s: &mut State) {
    let d = dialog(s);
    let page = &mut d.pages[d.current];
    let defaults = ProjectFile::parse("{}").expect("an empty object is a project file");
    let value = read_page(page.query, &defaults, None).expect("a resettable page reads from the project file");
    page.body = fill(d.kind, page.query, &value, d.units);
}

fn empty_page(s: &State, message: &str, key: &str, action: &str, press: impl Fn(&mut State, &mut rune::Tx) + 'static) -> El {
    col().gap(space::ROW_PAD).items_start()
        .child(text(message).font(ty::BODY).color(s.theme.c.ink_muted))
        .child(chrome::button(&s.theme.kit, key, action, chrome::Weight::Primary).h(space::PRIMARY_H).on_press_tx(press))
}

fn page_view(s: &State, d: &Dialog, layer: &mut Vec<El>) -> El {
    let page = &d.pages[d.current];
    let fault = d.fault.as_ref().filter(|f| f.page == d.current);
    let k = &d.kit;
    let content = match &page.body {
        Body::TextVariables(draft) => draft.view(s, k, fault),
        Body::NetClasses(draft) => draft.view(s, k, fault, d.units, layer),
        Body::Severities(draft) => draft.view(),
        Body::Constraints(draft) => draft.view(s, k, fault, d.units),
        Body::Sizes(draft) => draft.view(s, k, fault, d.units),
        Body::Teardrops(draft) => draft.view(s, k, fault, d.units),
        Body::Tuning(draft) => draft.view(s, k, fault, d.units),
        Body::MaskPaste(draft) => draft.view(s, k, fault, d.units),
        Body::Formatting(draft) => draft.view(s, k, fault),
        Body::ComponentClasses(draft) => draft.view(s, k, fault, layer),
        Body::Layers(draft) => draft.view(s, k, fault, layer),
        Body::Rules(draft) => draft.view(s, k),
        Body::Defaults(draft) => draft.view(s, k, fault, d.units, layer),
        Body::Stackup(draft) => draft.view(s, k, fault, d.units, layer),
        Body::Finish(draft) => draft.view(s, k, layer),
        Body::Hatch(draft) => draft.view(s, k, fault, d.units),
        Body::Profiles(draft) => draft.view(s, k, fault, d.units, layer),
        Body::SchFormatting(draft) => draft.view(s, k, fault, layer),
        Body::SchAnnotation(draft) => draft.view(s, k, fault, layer),
        Body::FieldNames(draft) => draft.view(s, k),
        Body::PinMap(draft) => draft.view(s),
        Body::Buses(draft) => draft.view(s, k, fault),
        Body::BomPresets(draft) => draft.view(s, k),
        Body::Embedded(draft) => draft.view(s, k, d.kind),
    };
    let content = match page.body {
        Body::Stackup(_) | Body::Defaults(_) | Body::Profiles(_) | Body::SchFormatting(_) | Body::NetClasses(_) | Body::ComponentClasses(_) => {
            col().key(format!("setup-columns-{}", d.current)).w_full().min_w(0.0).scroll_x().scroll_edge_fade(step::S6).child(content)
        }
        _ => content,
    };
    let preview = match &page.body {
        Body::Constraints(draft) => draft.preview(d.units),
        Body::MaskPaste(draft) => draft.preview(d.units),
        Body::Formatting(draft) => draft.preview(),
        Body::SchFormatting(draft) => draft.preview(),
        _ => None,
    };
    col()
        .key(format!("setup-body-{}", d.current))
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .h_full()
        .child(row().h(HEADER_H).px(24.0).gap(16.0).items_center()
            .child(text(page.title).font(ty::BODY_STRONG).color(s.theme.c.ink))
            .children(preview.map(|value| text(&value).key("setup-result").role("status").min_w(0.0)
                .font(ty::FIGURE).color(s.theme.c.ink_muted).truncate().help_when_truncated(value))))
        .child(crate::shell::chrome::scrolled(col().key(format!("setup-scroll-{}", d.current)).grow(1.0).min_h(0.0).px(24.0).pb(24.0)).child(content))
}

pub fn view(s: &State, d: &Dialog, window: [f32; 2]) -> El {
    if let Some(prompt) = field_names::prompt(s, d, window) { return prompt; }
    let c = &s.theme.c;
    let mut layer = Vec::new();
    let body = match &d.import {
        Some(import) => col()
            .key("setup-import-body")
            .grow(1.0)
            .min_w(0.0)
            .min_h(0.0)
            .h_full()
            .child(row().h(HEADER_H).px(24.0).items_center().child(text("Import Settings").font(ty::BODY_STRONG).color(c.ink)))
            .child(chrome::scrolled(col().key("setup-import-scroll").grow(1.0).min_h(0.0).px(24.0).pb(24.0)).child(import::content(s, d, import))),
        None => page_view(s, d, &mut layer),
    };
    let side = col()
        .w(TREE_W)
        .h_full()
        .min_h(0.0)
        .border_sides([0.0, 0.5, 0.0, 0.0], c.rule)
        .child(search::field(d))
        .child(tree(s, d, c));
    let content = row().w_full().h_full().min_h(0.0).children(d.import.is_none().then_some(side)).child(body).children(d.help.filter(|_| d.import.is_none()).map(|document| crate::syntax_help::pane(s, document, State::close_setup_syntax_pane)));
    fn close(s: &mut State) {
        if s.setup.as_ref().is_some_and(|d| d.import.is_some()) {
            import::close_import(s);
        } else if s.setup.as_ref().is_some_and(|d| d.help.is_some()) {
            s.close_setup_syntax_pane();
        } else {
            s.setup = None;
        }
    }
    let spec = dialog_shell::Spec {
        key: "setup",
        scrim: "setup-scrim",
        content: "setup-content",
        width: crate::syntax_help::width(WIDTH, d.help.is_some() && d.import.is_none()),
        height_hint: Some(HEIGHT - space::HEADER_H - space::DIALOG_FOOTER_H),
        ..crate::dialogs::sheet_spec(d.kind.title(), close)
    };
    let mut extra = vec![dialog_shell::Action::new("setup-import", import::label(d.kind), |s: &mut State, _tx| import::open(s))];
    if d.kind == Kind::Schematic {
        let page = &d.pages[d.current];
        let resettable = RESETTABLE.contains(&page.query);
        let label = if resettable { format!("Reset {} to Defaults", page.title) } else { "Reset to Defaults".to_owned() };
        let reset = dialog_shell::Action::new("setup-reset", label, |s: &mut State, _tx| reset_page(s));
        extra.push(if resettable { reset } else { reset.disabled("This page cannot be reset to its defaults.") });
    }
    let (extra, cancel, primary) = match &d.import {
        Some(import) => {
            let all = import.chosen.iter().all(|on| *on);
            let extra = vec![
                dialog_shell::Action::new("setup-import-back", "Back", |s: &mut State, _tx| import::close_import(s)),
                dialog_shell::Action::new("setup-import-select-all", if all { "Deselect All" } else { "Select All" }, |s: &mut State, _tx| import::select_all(s)),
            ];
            let primary = if import::ready(import) {
                dialog_shell::Primary::Ready { key: "setup-import-primary".to_owned(), label: "Import Settings".to_owned(), press: import::run }
            } else {
                dialog_shell::Primary::Blocked { key: "setup-import-primary".to_owned(), label: "Import Settings".to_owned(), reason: "Choose a file and a setting.".to_owned() }
            };
            (extra, None, primary)
        }
        None => (
            extra,
            Some(("Cancel", close as fn(&mut State))),
            dialog_shell::Primary::Built(
                chrome::button_if(&s.theme.kit, "setup-ok", "Apply settings", chrome::Weight::Primary, true)
                    .default_button()
                    .on_press_tx(|s: &mut State, tx| {
                        s.apply_setup();
                        if let Some(fault) = s.setup.as_ref().and_then(|d| d.fault.as_ref()) {
                            tx.scroll_into_view(format!("setup-page-{}", fault.page));
                            if !fault.field.is_empty() {
                                tx.scroll_into_view(&fault.field);
                                tx.focus_when_shown(&fault.field, true);
                            }
                        }
                    }),
            ),
        ),
    };
    let (summary, error) = d.status_line();
    let footer = dialog_shell::Footer::Actions {
        summary,
        error,
        extra,
        cancel,
        primary,
    };
    let (width, room) = dialog_shell::fit(window, &spec.width, space::HEADER_H, space::DIALOG_FOOTER_H);
    let fits = width >= MIN_WIDTH && room + space::HEADER_H + space::DIALOG_FOOTER_H >= MIN_HEIGHT;
    let frame = match footer {
        dialog_shell::Footer::Actions { extra, primary: dialog_shell::Primary::Built(apply), .. } if !fits => full_page(s, d, content, extra, apply, close, window[0], &mut layer),
        footer => dialog_shell::dialog(s, window, spec, dialog_shell::Body::Fill(content), footer),
    };
    frame.children(layer)
}

fn full_page(s: &State, d: &Dialog, content: El, extra: Vec<dialog_shell::Action>, apply: El, close: fn(&mut State), window_w: f32, layer: &mut Vec<El>) -> El {
    let c = &s.theme.c;
    let k = &s.theme.kit;
    let (summary, error) = d.status_line();
    let title = text(d.kind.title()).font(ty::BODY_STRONG).color(c.ink);
    let dismiss = chrome::icon_button(c, "dialog-close".into(), &rune_kit::glyphs::CLOSE, space::ICON_BUTTON, false)
        .label("Close").help("Close (Esc)").on_press(close);
    let actions = if window_w < NARROW_FOOTER {
        vec![crate::dialogs::overflow_menu(s, "setup-more", extra, layer)]
    } else {
        extra.into_iter().map(|action| {
            let button = chrome::button_if(k, action.key, &action.label, chrome::Weight::Secondary, action.disabled.is_none()).h(space::BUTTON_H);
            if let Some(reason) = action.disabled {
                button.help(reason)
            } else {
                button.on_press_tx(move |s: &mut State, tx| (action.press)(s, tx))
            }
        }).collect()
    };
    let footer = row().h(space::DIALOG_FOOTER_H).px(space::DIALOG_PAD).gap(space::BUTTON_GAP).items_center()
        .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
        .children(actions)
        .child(spacer())
        .child(chrome::button(k, "dialog-cancel", "Cancel", chrome::Weight::Secondary).h(space::BUTTON_H).on_press(close))
        .child(apply.h(space::PRIMARY_H));
    col().key("setup-scrim").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).modal(false, close)
        .child(col().key("setup").w_full().h_full().fill(c.raised).role("dialog").label(d.kind.title())
            .child(parts::header_bar(c, title, dismiss))
            .child(col().key("setup-content").grow(1.0).h(0.0).min_h(0.0).child(content))
            .children(summary.map(|message| text(&message).key("dialog-summary").role("status").font(ty::LABEL).color(if error { c.error } else { c.ink_muted })
                .px(space::DIALOG_PAD).py(step::S1).truncate().help_when_truncated(message)))
            .child(footer))
}
