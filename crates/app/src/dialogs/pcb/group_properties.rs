// Port of KiCad 10.0.8 common/dialogs/dialog_group_properties.cpp (the name, the library link, the lock and the member list of a group).

use kelvin_engine::core::{ArgDef, ArgKind, DocId};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::libeval::units::EdaUnits;
use kelvin_engine::pcb::drc::describe::{item_description, item_map};
use serde_json::json;

use crate::dialogs::{Button, Control, Dialog, Values, subject_line};
use crate::shell::State;
use crate::shell::model::Units;
use crate::shell::palette::form::Form;
use crate::shell::palette::form_report::Details;
use crate::shell::feedback::Kind;

static CONTROLS: [Control; 3] = [
    Control::new(ArgDef::new("name", ArgKind::Text, ""), "Name", ""),
    Control::new(ArgDef::new("library_link", ArgKind::Text, ""), "Library link", "").help("The design block of the group, as Library:Name. Empty for none."),
    Control::new(ArgDef::new("locked", ArgKind::Bool, "").default("false"), "Locked", ""),
];

pub static GROUP_PROPERTIES: Dialog = Dialog {
    report: "Group members",
    idle: "The group has no members.",
    title: "Group Properties",
    command: "board_group.set",
    controls: &CONTROLS,
    args,
    apply: "Save group changes",
    buttons: &[Button { label: "Add Item…", press: |s| s.start_pick_member() }, Button { label: "Remove Item", press: remove_member }],
    load,
    beside: true,
    ..Dialog::PLAIN
};

pub fn open(s: &mut State) {
    let Some(engine) = s.engine.as_ref() else { return };
    let selected = s.shown_selection();
    let mut groups: Vec<Kiid> = selected.iter().filter_map(|id| engine.design().parent_group(DocId::Board, *id)).collect();
    groups.dedup();
    let [group] = groups.as_slice() else {
        s.say(Kind::Refusal { near: None }, GROUP_PROPERTIES.title, "Select the items of one group first.");
        return;
    };
    let Some(mut form) = Form::of_dialog(s, &GROUP_PROPERTIES) else { return };
    form.ids = vec![group.to_string()];
    crate::dialogs::show(s, &GROUP_PROPERTIES, form);
}

fn load(s: &State, form: &mut Form) {
    let Some(engine) = s.engine.as_ref() else { return };
    let board = engine.design().pcb();
    let id = form.ids.first().and_then(|id| Kiid::parse(id));
    let Some(group) = board.groups.iter().find(|group| Some(group.uuid) == id) else { return };
    let items = format!("{} item{}", group.members.len(), if group.members.len() == 1 { "" } else { "s" });
    form.subject = subject_line([if group.name.is_empty() { "Unnamed group" } else { &group.name }, &items]);
    form.fill("name", &group.name);
    form.fill("library_link", group.lib_id.as_deref().unwrap_or_default());
    form.toggle("locked", group.locked);
    form.ids.truncate(1);
    form.ids.extend(group.members.iter().map(ToString::to_string));
    show_members(s, form, None);
}

fn described(s: &State, form: &Form) -> Vec<(Kiid, String)> {
    let Some(engine) = s.engine.as_ref() else { return Vec::new() };
    let board = engine.design().pcb();
    let units = match s.doc.cursor.units {
        Units::Mm => EdaUnits::Mm,
        Units::Mil => EdaUnits::Mils,
        Units::Inch => EdaUnits::Inch,
    };
    let items = item_map(board);
    form.ids.iter().skip(1).filter_map(|id| Kiid::parse(id)).filter_map(|member| items.get(&member).map(|item| (member, item_description(board, *item, units)))).collect()
}

fn show_members(s: &State, form: &mut Form, selected: Option<usize>) {
    let lines: Vec<String> = described(s, form).into_iter().map(|(_, line)| line).collect();
    let count = lines.len();
    form.details = Some(Details::choosable_list("Group members", format!("{count} {}", if count == 1 { "member" } else { "members" }), lines, selected));
}

fn contains_group(s: &State, holder: Kiid, wanted: Kiid) -> bool {
    let Some(engine) = s.engine.as_ref() else { return false };
    let board = engine.design().pcb();
    let mut pending = vec![holder];
    let mut seen = Vec::new();
    while let Some(current) = pending.pop() {
        if seen.contains(&current) {
            continue;
        }
        seen.push(current);
        let Some(group) = board.groups.iter().find(|group| group.uuid == current) else { continue };
        if group.members.contains(&wanted) {
            return true;
        }
        pending.extend(group.members.iter().copied());
    }
    false
}

pub fn add_member(s: &mut State, item: Kiid) {
    let Some(form) = s.palette.form.as_ref() else { return };
    let Some(group) = form.ids.first().and_then(|id| Kiid::parse(id)) else { return };
    if form.ids.iter().skip(1).any(|id| Kiid::parse(id) == Some(item)) {
        return;
    }
    if item == group {
        s.say(Kind::Refusal { near: None }, GROUP_PROPERTIES.title, "A group cannot contain itself.");
        return;
    }
    if contains_group(s, item, group) {
        s.say(Kind::Refusal { near: None }, GROUP_PROPERTIES.title, "Cannot add this group because it already contains the current group.");
        return;
    }
    let Some(mut form) = s.palette.form.take() else { return };
    form.ids.push(item.to_string());
    let at = described(s, &form).iter().position(|(member, _)| *member == item);
    show_members(s, &mut form, at);
    s.palette.form = Some(form);
}

fn remove_member(s: &mut State) {
    let Some(mut form) = s.palette.form.take() else { return };
    let selected = form.details.as_deref().and_then(|details| details.selected);
    if let Some(at) = selected
        && let Some((member, _)) = described(s, &form).into_iter().nth(at)
    {
        form.ids.retain(|id| Kiid::parse(id) != Some(member));
        show_members(s, &mut form, None);
    }
    s.palette.form = Some(form);
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    if let Some(id) = form.ids.first() {
        args.insert("id".to_owned(), json!(id));
    }
    for name in ["name", "library_link"] {
        args.insert(name.to_owned(), values.get(name).cloned().unwrap_or_else(|| json!("")));
    }
    args.insert("members".to_owned(), json!(form.ids.iter().skip(1).collect::<Vec<_>>()));
    if let Some(locked) = values.get("locked") {
        args.insert("locked".to_owned(), locked.clone());
    }
    args
}
