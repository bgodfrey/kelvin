// Port of KiCad 10.0.8 eeschema/tools/sch_line_wire_bus_tool.cpp (UnfoldBus, doUnfoldBus, the unfold steps of
// doDrawSegments, and finishSegments for an unfold).

use crate::core::ReadScope;
use std::collections::HashMap;

use serde_json::{Value, json};

use crate::geom::V2;
use crate::geom::seg::Seg;
use crate::sch::common::unescape_string;
use crate::sch::connectivity::connection::ConnectionType;
use crate::sch::connectivity::design::Design as Resolver;
use crate::kiid::Kiid;
use crate::sch::format::mils_to_iu;
use crate::sch::items::{BusEntry, LineLayer};
use crate::sch::label::{Label, LabelKind, SpinStyle, set_spin_style};
use crate::sch::screen::SchItem;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::queries::QueryDef;
use crate::sch::connectivity::connection::is_super_sub_overbar;

use super::{CommandError, Engine, sch_connection, sch_create, sch_wire};

pub(super) const BUS_MEMBERS: QueryDef = QueryDef {
    name: "bus.members",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "List bus members",
    description: "The members that KiCad's Unfold from Bus menu lists for a bus line: each member's full local name,                   and, for a member that is itself a bus, its own members. `ui` is the name as KiCad's PrintBusForUI shows it. A bus member is a submenu (`submenu` true) that holds its own members, and the members of a differential pair that end in +, -, P or N are grouped under one submenu, as the menu of KiCad nests them.",
    args: &[
        ArgDef::new("bus", ArgKind::Id, "The bus line.").required(),
        ArgDef::new("page", ArgKind::Text, "Page number or sheet path (/uuid/uuid) of the sheet, when several sheets use the document's file. Omitted: the first sheet path."),
    ],
    run: bus_members,
};

fn bus_members(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let id = args.id("bus");
    let found = design.documents().into_iter().find_map(|doc| match doc {
        DocId::Screen(screen) => {
            design.screen(doc).items.iter().position(|item| matches!(item, SchItem::Line(line) if line.uuid == id && line.layer == LineLayer::Bus)).map(|index| (screen, index))
        }
        _ => None,
    });
    let (screen_index, index) = found.ok_or_else(|| CommandError::argument("bus", format!("{id} is not a bus")))?;
    let schematic = design.schematic();
    let sheet = sch_connection::sheet_of(design, screen_index, args.opt_text("page"))?;
    let resolver = Resolver::new(schematic, Vec::new(), design.text_vars.clone());
    let graph = sch_connection::recalculate(design, &resolver);
    let Some(item) = graph.table.first[screen_index][index] else { return Ok(json!({ "members": [] })) };
    let Some(conn) = graph.connection(item, sheet).filter(|&conn| graph.conns.is_bus(conn)) else { return Ok(json!({ "members": [] })) };
    let mut menu = UnfoldMenu::default();
    for member in graph.conns.members(conn) {
        let name = graph.conns.full_local_name(member);
        if graph.conns.kind(member) != ConnectionType::Bus {
            menu.top.push(Entry::Item(name));
            continue;
        }
        let submenu = if ends_like_a_pair(&name) && !graph.conns.members(member).is_empty() {
            let submenu_name = drop_last(&name);
            match menu.pairs.get(&submenu_name) {
                Some(&existing) => existing,
                None => {
                    let created = menu.create(&submenu_name);
                    menu.pairs.insert(submenu_name, created);
                    menu.top.push(Entry::Submenu(created));
                    created
                }
            }
        } else {
            let created = menu.create(&name);
            menu.top.push(Entry::Submenu(created));
            created
        };
        for sub_member in graph.conns.members(member) {
            let name = graph.conns.full_local_name(sub_member);
            if ends_like_a_pair(&name) {
                let submenu_name = drop_last(&name);
                let pair = match menu.pairs.get(&submenu_name) {
                    Some(&existing) => existing,
                    None => {
                        let created = menu.create(&submenu_name);
                        menu.pairs.insert(submenu_name, created);
                        menu.menus[submenu].push(Entry::Submenu(created));
                        created
                    }
                };
                menu.menus[pair].push(Entry::Item(name));
            } else {
                menu.menus[submenu].push(Entry::Item(name));
            }
        }
    }
    Ok(json!({ "members": menu.top.iter().map(|entry| menu.describe(entry)).collect::<Vec<_>>() }))
}

enum Entry {
    Item(String),
    Submenu(usize),
}

#[derive(Default)]
struct UnfoldMenu {
    top: Vec<Entry>,
    names: Vec<String>,
    menus: Vec<Vec<Entry>>,
    pairs: HashMap<String, usize>,
}

impl UnfoldMenu {
    fn create(&mut self, name: &str) -> usize {
        self.names.push(name.to_string());
        self.menus.push(Vec::new());
        self.menus.len() - 1
    }

    fn describe(&self, entry: &Entry) -> Value {
        match entry {
            Entry::Item(name) => entry_json(name, Vec::new(), false),
            Entry::Submenu(index) => entry_json(&self.names[*index], self.menus[*index].iter().map(|inner| self.describe(inner)).collect(), true),
        }
    }
}

fn ends_like_a_pair(name: &str) -> bool {
    name.ends_with(['+', '-', 'P', 'N'])
}

fn drop_last(name: &str) -> String {
    let mut chars = name.chars();
    chars.next_back();
    chars.as_str().to_string()
}

fn entry_json(name: &str, members: Vec<Value>, submenu: bool) -> Value {
    json!({ "name": name, "ui": print_bus_for_ui(name), "members": members, "submenu": submenu })
}

pub fn print_bus_for_ui(group: &str) -> String {
    let unescaped: Vec<char> = unescape_string(group).chars().collect();
    let mut result = String::new();
    let mut i = 0;
    let mut pass = |i: &mut usize, stop: char| {
        while *i < unescaped.len() {
            let c = unescaped[*i];
            if is_super_sub_overbar(c) && *i + 1 < unescaped.len() && unescaped[*i + 1] == '{' {
                result.push(c);
                *i += 2;
                continue;
            }
            if c == '}' {
                *i += 1;
                continue;
            }
            if c == '\\' && *i + 1 < unescaped.len() && unescaped[*i + 1] == ' ' {
                result.push(' ');
                *i += 2;
                continue;
            }
            result.push(c);
            if c == stop {
                break;
            }
            *i += 1;
        }
    };
    pass(&mut i, '{');
    i += 1;
    pass(&mut i, '}');
    result
}

pub(super) const BUS_UNFOLD: CommandDef = CommandDef {
    name: "bus.unfold",
    effects: &[],
    title: "Unfold from bus",
    description: "Breaks a member out of a bus, as KiCad's unfold tool does: a wire-to-bus entry on the bus at the point \
                  nearest to at, leaning towards the first point; a label with the member's name at the first point, \
                  where the first click places it; and a wire from the entry through the points, finished as wire.add \
                  finishes one. The member is a net name of the bus, as the unfold menu shows it.",
    args: &[
        ArgDef::new("bus", ArgKind::Id, "The bus line.").required(),
        ArgDef::new("member", ArgKind::Text, "The net name of the member.").required(),
        ArgDef::new("at", ArgKind::Point, "The cursor when the tool starts, in nanometres.").required(),
        ArgDef::new("points", ArgKind::Anchors, "The clicks, each [x, y] in nanometres or a pin REF:PIN: the label's point first, then the wire's corners.")
            .required(),
    ],
    kicad_actions: &["eeschema.InteractiveDrawingLineWireBus.unfoldBus"],
    run: bus_unfold,
};

fn bus_unfold(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("bus");
    let doc = commit.find(id)?;
    let design = commit.design();
    let DocId::Screen(_) = doc else {
        return Err(CommandError::argument("bus", format!("{id} is not a bus")));
    };
    let bus = design.screen(doc).items.iter().find_map(|item| match item {
        SchItem::Line(line) if line.uuid == id && line.layer == LineLayer::Bus => Some(line),
        _ => None,
    });
    let bus = bus.ok_or_else(|| CommandError::argument("bus", format!("{id} is not a bus")))?;
    let member = args.text("member");
    if member.is_empty() {
        return Err(CommandError::argument("member", "the member has no name".to_string()));
    }
    let at = sch_create::point_iu("at", args.point("at"))?;
    let mut points = Vec::new();
    for anchor in args.anchors("points") {
        let (anchor_doc, point, _) = sch_create::resolve_anchor(design, Some(doc), "points", anchor)?;
        if anchor_doc != Some(doc) {
            return Err(CommandError::argument("points", "a pin of another sheet is not on the bus's sheet".to_string()));
        }
        points.push(point);
    }
    let &label_at = points.first().ok_or_else(|| CommandError::argument("points", "the label needs the first click".to_string()))?;
    let origin = Seg::new(bus.start, bus.end).nearest_point(at);
    let reach = mils_to_iu(100.0);
    let delta = label_at - origin;
    let mut entry = BusEntry::new();
    entry.position = origin;
    entry.size = V2::new(if delta.x < 0 { -reach } else { reach }, if delta.y < 0 { -reach } else { reach });
    entry.uuid = Kiid::random();
    let wire_start = entry.position + entry.size;
    let mut label = Label::new(LabelKind::Local);
    label.uuid = Kiid::random();
    label.text.text = member.to_string();
    label.text.pos = label_at;
    let size = design.drawing.default_text_size;
    label.text.size = V2::new(size, size);
    let centers = label.centers_vertically();
    set_spin_style(&mut label.text, SpinStyle::Right, centers);
    let corners: Vec<V2> = std::iter::once(wire_start).chain(points).collect();
    let lines = sch_wire::simplify_wire_list(sch_create::polyline(design, doc, LineLayer::Wire, &corners, None));
    commit.add(doc, Item::Sch(SchItem::BusEntry(entry)))?;
    commit.add(doc, Item::Sch(SchItem::Label(label)))?;
    sch_wire::finish_segments(commit, doc, lines)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::geom::V2;
    use crate::sch::screen::SchItem;

    use super::super::sheet_fixture_tests::open_sheet;
    use super::super::{Call, Engine};

    const BUS: &str = "ffffffff-0000-4000-8000-000000000001";
    const G: i64 = 1_270_000;

    fn engine(test: &str, extra: &str) -> Engine {
        let dir = crate::test_ref::scratch(&format!("sch-bus-{test}"));
            open_sheet(
            &dir.join("t.kicad_sch"),
            "ffffffff-0000-4000-8000-0000000000ff",
            "",
            &format!("(bus (pts (xy 0 0) (xy 25.4 0)) (stroke (width 0) (type default)) (uuid \"{BUS}\")) {extra}"),
        )
    }

    fn unfold(engine: &mut Engine, at: [i64; 2], points: &[[i64; 2]]) {
        let args = json!({ "bus": BUS, "member": "D0", "at": [at[0] * G, at[1] * G], "points": points.iter().map(|p| [p[0] * G, p[1] * G]).collect::<Vec<_>>() });
        engine.apply_batch(&[Call { command: "bus.unfold".to_string(), args }]).unwrap();
    }

    fn grid(p: V2) -> (i32, i32) {
        (p.x / 12_700, p.y / 12_700)
    }

    #[test]
    fn the_entry_leans_towards_the_label_and_the_wire_runs_from_its_end() {
        let mut engine = engine("the_entry_leans_towards_the_label", "");
        unfold(&mut engine, [4, 1], &[[6, 6], [10, 6]]);
        unfold(&mut engine, [12, 0], &[[10, -4]]);
        let design = engine.design();
        let items = &design.screen(design.documents()[0]).items;
        let mut entries: Vec<((i32, i32), (i32, i32))> = Vec::new();
        let mut labels = Vec::new();
        let mut wires = Vec::new();
        for item in items {
            match item {
                SchItem::BusEntry(entry) => entries.push((grid(entry.position), grid(entry.size))),
                SchItem::Label(label) => labels.push((label.text.text.clone(), grid(label.text.pos))),
                SchItem::Line(line) if line.uuid.to_string() != BUS => wires.push((grid(line.start), grid(line.end))),
                _ => {}
            }
        }
        entries.sort();
        labels.sort();
        wires.sort();
        assert_eq!(entries, [((4, 0), (2, 2)), ((12, 0), (-2, -2))]);
        assert_eq!(labels, [("D0".to_string(), (6, 6)), ("D0".to_string(), (10, -4))]);
        assert_eq!(wires, [((6, 2), (6, 6)), ((6, 6), (10, 6)), ((10, -2), (10, -4))]);
    }

    #[test]
    fn a_labelled_vector_bus_lists_its_members_and_a_plain_bus_none() {
        let label = "(label \"D[0..2]\" (at 0 0 0) (effects (font (size 1.27 1.27))) (uuid \"ffffffff-0000-4000-8000-000000000002\")) ";
        let engine = engine("a_labelled_vector_bus_lists_its_members", label);
        let listed = engine.query("bus.members", &json!({ "bus": BUS })).unwrap();
        let names: Vec<&str> = listed["members"].as_array().unwrap().iter().map(|m| m["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["D0", "D1", "D2"]);
        let plain = self::engine("a_plain_bus_has_no_members", "");
        assert!(plain.query("bus.members", &json!({ "bus": BUS })).unwrap()["members"].as_array().unwrap().is_empty());
    }

    #[test]
    fn a_group_bus_lists_its_vectors_as_submenus_and_a_differential_pair_shares_one_submenu() {
        let label = "(label \"G{A[0..1] D[0..1]+ D[0..1]- CLK}\" (at 0 0 0) (effects (font (size 1.27 1.27))) (uuid \"ffffffff-0000-4000-8000-000000000002\")) ";
        let engine = engine("a_group_bus_lists_submenus", label);
        let listed = engine.query("bus.members", &json!({ "bus": BUS })).unwrap();
        fn shape(entry: &serde_json::Value) -> String {
            let inner: Vec<String> = entry["members"].as_array().unwrap().iter().map(shape).collect();
            if entry["submenu"] == true { format!("{}[{}]", entry["ui"].as_str().unwrap(), inner.join(",")) } else { entry["ui"].as_str().unwrap().to_string() }
        }
        let tops: Vec<String> = listed["members"].as_array().unwrap().iter().map(shape).collect();
        assert_eq!(tops, ["G.A[0..1][G.A0,G.A1]", "G.D[0..1][G.D0[G.D0+,G.D0-],G.D1[G.D1+,G.D1-]]", "G.CLK"], "{tops:?}");
    }

    #[test]
    fn the_unfold_menu_shows_a_group_name_as_its_prefix_and_its_members_without_the_closing_brace() {
        assert_eq!(super::print_bus_for_ui("USB{DP DM}"), "USB{DP DM");
        assert_eq!(super::print_bus_for_ui("D0"), "D0");
        assert_eq!(super::print_bus_for_ui("~{RESET}"), "~RESET");
    }
}
