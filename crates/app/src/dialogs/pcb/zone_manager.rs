// Port of KiCad 10.0.8 pcbnew/zone_manager/dialog_zone_manager.cpp (the overview of the copper zones with their priorities, Auto-Assign and the zone fill) and pcbnew/zone_manager/model_zones_overview.cpp (the order of the rows).

use kelvin_engine::core::{ArgDef, ArgKind, Call};
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::layer::{Lset, PcbLayerId};
use kelvin_engine::pcb::zone::{TeardropType, Zone};
use serde_json::{Value, json};

use rune::Color;

use crate::dialogs::{Button, Control, Dialog, Values, no_check, no_close, title_key, unchanged};
use crate::shell::State;
use crate::shell::palette::form::{Form, Input, Pick};
use crate::shell::feedback::Kind;

const ROWS: usize = 100;
const NAMES: [&str; ROWS] = ["zone_priority_0", "zone_priority_1", "zone_priority_2", "zone_priority_3", "zone_priority_4", "zone_priority_5", "zone_priority_6", "zone_priority_7", "zone_priority_8", "zone_priority_9", "zone_priority_10", "zone_priority_11", "zone_priority_12", "zone_priority_13", "zone_priority_14", "zone_priority_15", "zone_priority_16", "zone_priority_17", "zone_priority_18", "zone_priority_19", "zone_priority_20", "zone_priority_21", "zone_priority_22", "zone_priority_23", "zone_priority_24", "zone_priority_25", "zone_priority_26", "zone_priority_27", "zone_priority_28", "zone_priority_29", "zone_priority_30", "zone_priority_31", "zone_priority_32", "zone_priority_33", "zone_priority_34", "zone_priority_35", "zone_priority_36", "zone_priority_37", "zone_priority_38", "zone_priority_39", "zone_priority_40", "zone_priority_41", "zone_priority_42", "zone_priority_43", "zone_priority_44", "zone_priority_45", "zone_priority_46", "zone_priority_47", "zone_priority_48", "zone_priority_49", "zone_priority_50", "zone_priority_51", "zone_priority_52", "zone_priority_53", "zone_priority_54", "zone_priority_55", "zone_priority_56", "zone_priority_57", "zone_priority_58", "zone_priority_59", "zone_priority_60", "zone_priority_61", "zone_priority_62", "zone_priority_63", "zone_priority_64", "zone_priority_65", "zone_priority_66", "zone_priority_67", "zone_priority_68", "zone_priority_69", "zone_priority_70", "zone_priority_71", "zone_priority_72", "zone_priority_73", "zone_priority_74", "zone_priority_75", "zone_priority_76", "zone_priority_77", "zone_priority_78", "zone_priority_79", "zone_priority_80", "zone_priority_81", "zone_priority_82", "zone_priority_83", "zone_priority_84", "zone_priority_85", "zone_priority_86", "zone_priority_87", "zone_priority_88", "zone_priority_89", "zone_priority_90", "zone_priority_91", "zone_priority_92", "zone_priority_93", "zone_priority_94", "zone_priority_95", "zone_priority_96", "zone_priority_97", "zone_priority_98", "zone_priority_99"];
const FIXED: usize = 3;
const COUNT: usize = FIXED + ROWS;

const fn controls() -> [Control; COUNT] {
    let mut controls = [Control::new(ArgDef::new("zone_count", ArgKind::Integer, ""), "", "Zones"); COUNT];
    controls[1] = Control::new(ArgDef::new("zone_filter", ArgKind::Text, "Lists the zones whose name or net contains this text."), "Filter", "");
    controls[2] = Control::new(ArgDef::new("zone_filter_on", ArgKind::Text, "").values(&["both", "name", "net"]).default("\"both\""), "Match", "").choices(&["Name and net", "Name", "Net"]);
    let mut at = 0;
    while at < ROWS {
        controls[FIXED + at] = Control::new(ArgDef::new(NAMES[at], ArgKind::Integer, "A whole number from 0. The zone with the higher number is filled first."), "", "Zones").zone(at);
        at += 1;
    }
    controls
}

static CONTROLS: [Control; COUNT] = controls();

static BUTTONS: [Button; 3] = [Button { label: "Edit properties", press: properties }, Button { label: "Auto-assign", press: auto_assign }, Button { label: "Refill all zones", press: refill }];

pub static ZONE_MANAGER: Dialog = Dialog {
    report: "",
    idle: "",
    title: "Zone Manager",
    command: "zone.set_priorities",
    controls: &CONTROLS,
    args,
    renamed: &[],
    shown,
    changed: unchanged,
    key: title_key,
    check: no_check,
    apply: "Apply zone changes",
    buttons: &BUTTONS,
    default: None,
    modeless: false,
    selection: false,
    load,
    closed: no_close,
};

pub fn manager_zones(board: &Board) -> Vec<&Zone> {
    let mut zones: Vec<&Zone> = board.zones.iter().map(|zone| &**zone).filter(|zone| !zone.is_rule_area && zone.teardrop_type == TeardropType::None && zone.layers.and(Lset::all_cu()).any()).collect();
    zones.sort_by(|left, right| right.priority.cmp(&left.priority).then_with(|| right.uuid.to_string().cmp(&left.uuid.to_string())));
    zones.truncate(ROWS);
    zones
}

fn board(s: &State) -> Option<&Board> {
    s.engine.as_ref()?.design().board.as_ref().map(|(_, board)| &**board)
}

pub fn pick(s: &State, row: usize) -> Option<Pick> {
    let board = board(s)?;
    let zone = *manager_zones(board).get(row)?;
    let layers: Vec<_> = s.doc.layers.iter().filter(|layer| zone.layers.contains(PcbLayerId(i32::from(layer.id.0)))).collect();
    let name = if zone.name.is_empty() { "Unnamed zone" } else { zone.name.as_str() };
    let net = crate::shell::net_name::display_net(board.net_name(zone.net));
    let net = if net.is_empty() { "no net" } else { net.as_str() };
    let label = format!("{name}  \u{b7}  {net}  \u{b7}  {}", layers.iter().map(|layer| layer.name.as_str()).collect::<Vec<_>>().join(", "));
    Some(Pick { value: zone.uuid.to_string(), label, color: layers.first().map(|layer| s.layer_color(layer.id)) })
}

fn shown(values: &Values, name: &str) -> bool {
    match NAMES.iter().position(|row| *row == name) {
        Some(at) => at < values.get("zone_count").and_then(Value::as_u64).unwrap_or(0) as usize,
        None => name != "zone_count",
    }
}

fn zone_id(form: &Form, field: usize) -> Option<String> {
    form.fields.get(field).and_then(|field| field.source.as_ref()).map(|source| source.value.clone())
}

fn visible(s: &State, form: &Form) -> Vec<usize> {
    let values = form.values();
    let needle = values.get("zone_filter").and_then(Value::as_str).unwrap_or_default().trim().to_lowercase();
    if needle.is_empty() {
        return form.rows.clone();
    }
    let on = values.get("zone_filter_on").and_then(Value::as_str).unwrap_or("both");
    form.rows
        .iter()
        .copied()
        .filter(|&at| {
            let Some(facts) = zone_id(form, at).and_then(|id| facts(s, &id)) else { return false };
            (on != "net" && facts.name.to_lowercase().contains(&needle)) || (on != "name" && facts.net.to_lowercase().contains(&needle))
        })
        .collect()
}

pub fn draw_preview(s: &mut State) {
    let Some(form) = s.palette.form.as_ref().filter(|form| form.dialog.is_some_and(|dialog| std::ptr::eq(dialog, &ZONE_MANAGER))) else { return };
    let Some(chosen) = form.cursor.and_then(|cursor| zone_id(form, cursor)).and_then(|id| kelvin_engine::kiid::Kiid::parse(&id)) else { return };
    let Some(shown) = board(s).and_then(|board| kelvin_render::library::zone_preview(board, &manager_zones(board), chosen, s.ui.layer_colors.board(s.theme.c.appearance), PREVIEW_SIZE)) else { return };
    let canvas = &mut s.canvases[crate::shell::PREVIEW];
    canvas.scene = shown.scene;
    canvas.jump_to((shown.camera.center, shown.camera.pixels_per_nm));
}

pub(crate) const PREVIEW_SIZE: (u32, u32) = (420, 240);

fn load(s: &State, form: &mut Form) {
    let Some(board) = board(s) else { return };
    let zones = manager_zones(board);
    form.fill("zone_count", &zones.len().to_string());
    form.fill("zone_filter", "");
    for (at, zone) in zones.iter().enumerate() {
        form.fill(NAMES[at], &zone.priority.to_string());
        let name = &zone.name;
        form.zone_names.insert(FIXED + at, (name.clone(), rune::TextEdit::new(name.as_str())));
    }
    form.pool = zones.iter().map(|zone| format!("{}={}", zone.uuid, zone.priority)).collect();
    form.rows = sorted_rows(form);
    form.cursor = form.rows.first().copied();
}

pub(crate) fn renames(form: &Form) -> impl Iterator<Item = Call> + '_ {
    form.zone_names.iter().filter_map(move |(&at, (original, edit))| {
        if *original == edit.text { return None }
        let id = zone_id(form, at)?;
        Some(Call { command: "item.set".into(), args: json!({ "id": id, "property": "Name", "value": edit.text }) })
    })
}

fn args(values: &Values, form: &Form) -> Values {
    let mut priorities = serde_json::Map::new();
    for name in NAMES.iter().filter(|name| shown(values, name)) {
        let id = form.fields.iter().find(|field| field.def.name == *name).and_then(|field| field.source.as_ref()).map(|source| source.value.clone());
        if let (Some(id), Some(priority)) = (id, values.get(*name).filter(|value| value.is_u64())) {
            if form.pool.contains(&format!("{id}={priority}")) {
                continue;
            }
            priorities.insert(id, priority.clone());
        }
    }
    let mut args = Values::new();
    args.insert("priorities".into(), Value::Object(priorities));
    args
}

fn auto_assign(s: &mut State) {
    let Some(answer) = s.engine.as_ref().and_then(|engine| engine.query("zone.auto_assigned_priorities", &json!({})).ok()) else { return };
    let Some(form) = s.palette.form.as_mut() else { return };
    let named: Vec<(&'static str, String)> = form.fields.iter().filter_map(|field| Some((field.def.name, field.source.as_ref()?.value.clone()))).filter(|(name, _)| name.starts_with("zone_priority_")).collect();
    for (name, id) in named {
        if let Some(priority) = answer["priorities"][id.as_str()].as_u64() {
            form.fill(name, &priority.to_string());
        }
    }
    form.rows = sorted_rows(form);
    crate::shell::palette::form::check(s);
}

fn refill(s: &mut State) {
    let before = s.engine.as_ref().map_or(0, |engine| engine.undo_depth());
    s.engine_send(Call { command: "zone.fill".into(), args: json!({}) }, crate::shell::engine_away::Preview::None, move |s| {
        let still = s.palette.form.as_ref().is_some_and(|form| form.dialog.is_some_and(|dialog| std::ptr::eq(dialog, &ZONE_MANAGER)));
        if still {
            crate::dialogs::record_dialog_step(s, before);
        }
    });
}

pub struct Facts {
    pub name: String,
    pub net: String,
    pub layers: Vec<(String, Color)>,
    pub area_mm2: f64,
    pub centre_mm: (f64, f64),
}

pub fn facts(s: &State, uuid: &str) -> Option<Facts> {
    let board = board(s)?;
    let zone = manager_zones(board).into_iter().find(|zone| zone.uuid.to_string() == uuid)?;
    let layers = s.doc.layers.iter().filter(|layer| zone.layers.contains(PcbLayerId(i32::from(layer.id.0)))).map(|layer| (layer.name.clone(), s.layer_color(layer.id))).collect();
    let outline = zone.outline.first();
    let points = outline.map_or(&[][..], |chain| chain.points.as_slice());
    let shoelace = |points: &[kelvin_engine::geom::V2]| (0..points.len()).map(|i| points[i].x as f64 * points[(i + 1) % points.len()].y as f64 - points[(i + 1) % points.len()].x as f64 * points[i].y as f64).sum::<f64>().abs() / 2.0;
    let holes: f64 = zone.outline.iter().skip(1).map(|chain| shoelace(&chain.points)).sum();
    let (min_x, max_x) = points.iter().fold((i32::MAX, i32::MIN), |(lo, hi), p| (lo.min(p.x), hi.max(p.x)));
    let (min_y, max_y) = points.iter().fold((i32::MAX, i32::MIN), |(lo, hi), p| (lo.min(p.y), hi.max(p.y)));
    Some(Facts {
        name: zone.name.clone(),
        net: crate::shell::net_name::display_net(board.net_name(zone.net)),
        layers,
        area_mm2: (shoelace(points) - holes) / 1.0e12,
        centre_mm: (f64::from(min_x / 2 + max_x / 2) / 1.0e6, f64::from(min_y / 2 + max_y / 2) / 1.0e6),
    })
}

pub fn order(s: &State, form: &Form) -> Vec<usize> {
    visible(s, form)
}

fn sorted_rows(form: &Form) -> Vec<usize> {
    let mut rows: Vec<(usize, u64)> = form.fields.iter().enumerate().filter(|(_, field)| field.source.is_some() && field.def.name.starts_with("zone_priority_")).map(|(at, field)| (at, priority(field))).collect();
    rows.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));
    rows.into_iter().map(|(at, _)| at).collect()
}

fn priority(field: &crate::shell::palette::form::Field) -> u64 {
    match &field.input {
        Input::Text(edit) => edit.text.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

#[derive(Clone, Copy)]
pub enum Move {
    Top,
    Up,
    Down,
    Bottom,
}

pub fn select(s: &mut State, field: usize) {
    let Some(form) = s.palette.form.as_mut() else { return };
    form.cursor = Some(field);
    let Some(id) = form.fields.get(field).and_then(|field| field.source.as_ref()).and_then(|source| kelvin_engine::kiid::Kiid::parse(&source.value)) else { return };
    s.set_selection(std::iter::once(id).collect());
    draw_preview(s);
}

fn swap_priority(form: &mut Form, first: usize, second: usize) {
    let (left, right) = (priority(&form.fields[first]).to_string(), priority(&form.fields[second]).to_string());
    form.fill(form.fields[first].def.name, &right);
    form.fill(form.fields[second].def.name, &left);
    let (at_first, at_second) = (form.rows.iter().position(|row| *row == first), form.rows.iter().position(|row| *row == second));
    if let (Some(at_first), Some(at_second)) = (at_first, at_second) {
        form.rows.swap(at_first, at_second);
    }
}

pub fn move_selected(s: &mut State, movement: Move) {
    let Some(form) = s.palette.form.as_ref() else { return };
    let shown = visible(s, form);
    let count = shown.len();
    let Some(at) = form.cursor.and_then(|cursor| shown.iter().position(|row| *row == cursor)) else { return };
    let Some(form) = s.palette.form.as_mut() else { return };
    match movement {
        Move::Up if at >= 1 && count > 1 => swap_priority(form, shown[at], shown[at - 1]),
        Move::Down if at + 1 < count => swap_priority(form, shown[at], shown[at + 1]),
        Move::Top if at >= 1 && count > 1 => (1..=at).rev().for_each(|cur| swap_priority(form, shown[at], shown[cur - 1])),
        Move::Bottom if at + 1 < count => (at..count - 1).for_each(|cur| swap_priority(form, shown[at], shown[cur + 1])),
        _ => return,
    }
    crate::shell::palette::form::check(s);
}

pub fn cancelled(s: &mut State) {
    let Some(form) = s.palette.form.as_ref().filter(|form| form.dialog.is_some_and(|dialog| std::ptr::eq(dialog, &ZONE_MANAGER))) else { return };
    let mut steps = form.own_steps.clone();
    if steps.is_empty() {
        return;
    }
    let mut top = s.engine.as_ref().map_or(0, |engine| engine.undo_depth());
    while let Some(&(before, after)) = steps.last() {
        if after != top {
            break;
        }
        top = before;
        steps.pop();
    }
    while s.engine.as_ref().is_some_and(|engine| engine.undo_depth() > top) && s.history_apply(false).is_ok() {}
    if let Some(&(_, after)) = steps.last() {
        let depth = s.engine.as_ref().map_or(top, |engine| engine.undo_depth());
        if depth > after {
            s.say(Kind::Info, "Zone Manager closed", "The refill stays because other changes were made after it; use Undo to take it back.");
        }
    }
}

fn properties(s: &mut State) {
    let Some(form) = s.palette.form.as_ref() else { return };
    let Some(zone) = form.cursor.and_then(|cursor| form.fields.get(cursor)).and_then(|field| field.source.as_ref()).and_then(|source| kelvin_engine::kiid::Kiid::parse(&source.value)) else {
        s.say(Kind::Refusal { near: None }, "Zone Manager", "Select a zone in the list first.");
        return;
    };
    let calls: Vec<_> = std::iter::once(form.call()).chain(renames(form)).collect();
    if let Err(error) = s.engine_apply_all(&calls) {
        s.say(Kind::Refusal { near: None }, "Not done", error);
        return;
    }
    s.palette.form = None;
    s.ui.palette_open = false;
    s.set_selection(std::iter::once(zone).collect());
    s.item_action(crate::shell::model::ItemAction::ZoneProperties);
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use kelvin_engine::core::Call;
    use serde_json::json;

    use super::*;
    use crate::shell::keymap::Action;

    fn stickhub() -> State {
        let mut s = State::blank();
        s.install(crate::shell::open::open(Path::new(crate::test_ref::demo("stickhub/StickHub.kicad_pro")), s.look(), None).unwrap());
        s.engine_apply(Call { command: "zone.unfill".into(), args: json!({}) }).expect("the zones unfill");
        s
    }

    fn depth(s: &State) -> usize {
        s.engine.as_ref().unwrap().undo_depth()
    }

    fn refill(s: &mut State) {
        (ZONE_MANAGER.buttons[2].press)(s);
    }

    #[test]
    fn inline_zone_name_and_priority_follow_the_same_uuid_and_undo_together() {
        let mut s = stickhub();
        let baseline = depth(&s);
        s.run(Action::ZoneManager);
        let form = s.palette.form.as_mut().unwrap();
        let at = form.cursor.unwrap();
        let id = zone_id(form, at).unwrap();
        let read = |s: &State| {
            let zone = board(s).unwrap().zones.iter().find(|z| z.uuid.to_string() == id).unwrap();
            (zone.name.clone(), zone.priority)
        };
        let name = r#"Ground "A" / plane"#;
        form.zone_names.get_mut(&at).unwrap().1 = rune::TextEdit::new(name);
        let priority = priority(&form.fields[at]) + 1;
        form.fill(form.fields[at].def.name, &priority.to_string());
        let before = read(&s);
        crate::shell::palette::form::apply(&mut s);
        assert_eq!(read(&s), (name.to_owned(), priority as u32));
        assert_eq!(depth(&s), baseline + 1);
        s.history_apply(false).unwrap();
        assert_eq!(read(&s), before);
    }

    #[test]
    fn zone_manager_cancel_undoes_its_own_refill_when_it_is_alone() {
        let mut s = stickhub();
        let baseline = depth(&s);
        s.run(Action::ZoneManager);
        refill(&mut s);
        assert_eq!(depth(&s), baseline + 1, "the refill is one undo step");
        crate::shell::palette::form::close(&mut s);
        assert_eq!(depth(&s), baseline, "Cancel takes back only the refill");
        assert!(!s.ui.toasts.iter().any(|toast| toast.detail.contains("refill stays")), "nothing else was done, so no note: {:?}", s.ui.toasts.iter().map(|t| &t.detail).collect::<Vec<_>>());
    }

    #[test]
    fn zone_manager_cancel_keeps_edits_that_are_not_its_own() {
        let mut s = stickhub();
        let baseline = depth(&s);
        s.run(Action::ZoneManager);
        refill(&mut s);
        assert_eq!(depth(&s), baseline + 1, "the refill is one undo step");
        s.engine_apply(Call { command: "board.set_origin".into(), args: json!({ "type": "grid", "point": [1_000_000, 2_000_000] }) }).expect("the later edit applies");
        assert_eq!(depth(&s), baseline + 2);
        crate::shell::palette::form::close(&mut s);
        assert_eq!(depth(&s), baseline + 2, "Cancel undoes neither the later edit nor the refill below it");
        assert!(s.ui.toasts.iter().any(|toast| toast.detail.contains("refill stays")), "the toast says the refill stays: {:?}", s.ui.toasts.iter().map(|t| &t.detail).collect::<Vec<_>>());
    }
}
