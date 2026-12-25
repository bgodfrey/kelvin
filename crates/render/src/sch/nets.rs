// Port of KiCad 10.0.8 eeschema/sch_item.cpp (SCH_ITEM::GetEffectiveNetClass) and common/project/net_settings.cpp
// (NET_SETTINGS::makeEffectiveNetclass) for the values that the schematic painter reads, eeschema/schematic.cpp
// (RecomputeIntersheetRefs) and eeschema/sch_label.cpp (SCH_GLOBALLABEL::ResolveTextVar, the connection tokens).

use std::collections::{BTreeSet, HashMap, HashSet};

use kelvin_engine::kiid::Kiid;
use kelvin_engine::project::project_file::{NetClass, NetSettings, ProjectFile};
use kelvin_engine::sch::common::LineStyle;
use kelvin_engine::sch::connectivity::design::Design;
use kelvin_engine::sch::connectivity::graph::ConnectionGraph;
use kelvin_engine::sch::connectivity::items::{ItemType, build_items};
use kelvin_engine::sch::connectivity::netclass::{NetClasses, label_assignments};
use kelvin_engine::sch::connectivity::rule_area::screen_rule_areas;
use kelvin_engine::sch::hierarchy::Schematic;
use kelvin_engine::sch::label::{Label, LabelKind};
use kelvin_engine::sch::screen::SchItem;
use kelvin_engine::settings::color4d::Color4d;

use super::context::{LabelVars, Owner, SheetContext};
use super::inputs::{Connectivity, LabelNet, NetStyle};
use super::settings::SchematicSettings;

const SCH_IU_PER_MIL: f64 = 254.0;

#[derive(Clone, Debug, Default)]
pub struct SheetNets {
    pub styles: HashMap<Kiid, NetStyle>,
    pub on_bus: HashSet<Kiid>,
    pub label_nets: HashMap<Kiid, LabelNet>,
    pub intersheet_refs: HashMap<Kiid, String>,
}

impl SheetNets {
    pub fn apply(&self, connectivity: &mut Connectivity) {
        connectivity.nets = self.styles.clone();
        connectivity.on_bus = self.on_bus.clone();
        connectivity.label_nets = self.label_nets.clone();
        connectivity.intersheet_refs = self.intersheet_refs.clone();
    }
}

struct IntersheetFormat {
    list_own_page: bool,
    format_short: bool,
    prefix: String,
    suffix: String,
}

impl IntersheetFormat {
    fn from_project(project: Option<&ProjectFile>) -> IntersheetFormat {
        let drawing = project.map(ProjectFile::schematic_drawing).unwrap_or_default();
        IntersheetFormat {
            list_own_page: drawing.intersheets_ref_own_page.unwrap_or(false),
            format_short: drawing.intersheets_ref_short.unwrap_or(false),
            prefix: drawing.intersheets_ref_prefix.unwrap_or_default(),
            suffix: drawing.intersheets_ref_suffix.unwrap_or_default(),
        }
    }
}

fn intersheet_refs(schematic: &Schematic, settings: &SchematicSettings, format: &IntersheetFormat, out: &mut [SheetNets]) {
    let shown = |sheet: usize, label: &Label| {
        let context = SheetContext::new(schematic, sheet, &settings.text_vars);
        let vars = LabelVars { net: out[sheet].label_nets.get(&label.uuid), intersheet_refs: None };
        context.text_shown(&label.text.text, Owner::Label(label, vars))
    };
    let global_labels = |sheet: usize| {
        let screen = &schematic.screens[schematic.hierarchy[sheet].screen].screen;
        screen.items.iter().filter_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
    };
    let mut page_refs: HashMap<String, BTreeSet<usize>> = HashMap::new();
    let mut texts: Vec<Vec<(Kiid, String)>> = Vec::new();
    for sheet in 0..schematic.hierarchy.len() {
        let labels: Vec<(Kiid, String)> = global_labels(sheet).map(|label| (label.uuid, shown(sheet, label))).collect();
        for (_, text) in &labels {
            page_refs.entry(text.clone()).or_default().insert(sheet + 1);
        }
        texts.push(labels);
    }
    for (sheet, labels) in texts.into_iter().enumerate() {
        for (uuid, text) in labels {
            let reference = match page_refs.get(&text) {
                None => "?".to_owned(),
                Some(pages) => {
                    let pages: Vec<usize> = pages.iter().copied().filter(|&p| format.list_own_page || p != sheet + 1).collect();
                    let page_name = |page: usize| schematic.hierarchy[page - 1].page_number.clone();
                    if format.format_short && pages.len() > 2 {
                        format!("{}..{}", page_name(pages[0]), page_name(pages[pages.len() - 1]))
                    } else {
                        pages.iter().map(|&p| page_name(p)).collect::<Vec<_>>().join(",")
                    }
                }
            };
            out[sheet].intersheet_refs.insert(uuid, format!("{}{reference}{}", format.prefix, format.suffix));
        }
    }
}

pub(super) fn with_graph<R>(schematic: &Schematic, settings: &SchematicSettings, f: impl FnOnce(&ConnectionGraph) -> R) -> R {
    let aliases = kelvin_engine::sch::bus_aliases::bus_alias_cache(&schematic.bus_aliases);
    let top_names = schematic
        .top_levels
        .iter()
        .map(|top| {
            let index = schematic.hierarchy.iter().position(|h| h.path.0 == [top.uuid]);
            index.and_then(|i| SheetContext::new(schematic, i, &settings.text_vars).sheet_names.last().cloned()).unwrap_or_else(|| "Root".to_owned())
        })
        .collect();
    let default = Connectivity::defaults(settings).default_net;
    let design = Design::new(schematic, top_names, settings.text_vars.iter().cloned().collect());
    let table = build_items(&design, default.wire_width, default.bus_width);
    let item_orders = schematic.screens.iter().map(|s| (0..s.screen.items.len()).collect()).collect();
    f(&ConnectionGraph::recalculate(&design, table, aliases, item_orders))
}

pub fn sheet_nets(schematic: &Schematic, project: Option<&ProjectFile>, settings: &SchematicSettings) -> Vec<SheetNets> {
    kelvin_engine::trace::mark("sheet nets: start");
    let mut out = with_graph(schematic, settings, |graph| {
        kelvin_engine::trace::mark("sheet nets: graph");
        let out = graph_nets(schematic, project, settings, graph);
        kelvin_engine::trace::mark("sheet nets: per item");
        out
    });
    kelvin_engine::trace::mark("sheet nets: styles");
    intersheet_refs(schematic, settings, &IntersheetFormat::from_project(project), &mut out);
    kelvin_engine::trace::mark("sheet nets: intersheet refs");
    out
}

fn graph_nets(schematic: &Schematic, project: Option<&ProjectFile>, settings: &SchematicSettings, graph: &ConnectionGraph) -> Vec<SheetNets> {
    let net_settings = project.map(ProjectFile::net_settings).unwrap_or_default();
    let default = Connectivity::defaults(settings).default_net;
    let design = graph.design;
    let rule_areas: Vec<_> = schematic.screens.iter().map(|s| screen_rule_areas(&s.screen.items)).collect();
    let classes = NetClasses::new(&net_settings, label_assignments(graph, &rule_areas));
    kelvin_engine::trace::mark("sheet nets: classes");
    let mut by_net: HashMap<&str, (String, NetStyle)> = HashMap::new();
    let mut out = vec![SheetNets::default(); design.sheets.len()];
    let mut ids_of_screen: Vec<Vec<usize>> = vec![Vec::new(); schematic.screens.len()];
    for (id, item) in graph.table.items.iter().enumerate() {
        ids_of_screen[item.screen].push(id);
    }
    for (sheet, nets) in out.iter_mut().enumerate() {
        let screen_index = design.sheets[sheet].screen;
        let screen = &schematic.screens[screen_index].screen;
        for &id in &ids_of_screen[screen_index] {
            let item = &graph.table.items[id];
            let uuid = match (item.ty, &screen.items[item.index]) {
                (ItemType::Pin | ItemType::Notes, _) => continue,
                (ItemType::SheetPin, SchItem::Sheet(s)) => s.pins[item.sub].uuid,
                (_, other) => other.uuid(),
            };
            if item.ty == ItemType::Junction && item.bus_junction {
                nets.on_bus.insert(uuid);
            }
            let Some(conn) = graph.connection(id, sheet) else { continue };
            if matches!(item.ty, ItemType::Label(_) | ItemType::SheetPin) && graph.conns.is_bus(conn) {
                nets.on_bus.insert(uuid);
            }
            let name = graph.conns.name(conn, false);
            let (class, style) = by_net.entry(name).or_insert_with(|| {
                let class = classes.effective_name(name);
                let style = effective_style(&class, &net_settings, &default);
                (class, style)
            });
            if let ItemType::Label(_) = item.ty {
                let net = LabelNet { name: name.to_owned(), short_name: graph.conns.get(conn).local_name.to_string(), class: class.clone() };
                nets.label_nets.insert(uuid, net);
            }
            nets.styles.insert(uuid, style.clone());
        }
    }
    out
}

fn effective_style(names: &str, settings: &NetSettings, default: &NetStyle) -> NetStyle {
    let classes: Vec<&NetClass> = names.split(',').filter_map(|name| settings.classes.iter().find(|c| c.name == name)).collect();
    let mils = |mils: f64| (mils * SCH_IU_PER_MIL).round() as i32;
    NetStyle {
        color: classes
            .iter()
            .filter_map(|c| c.schematic_color.as_deref().map(Color4d::from_string))
            .find(|color| *color != Color4d::UNSPECIFIED)
            .unwrap_or(Color4d::UNSPECIFIED),
        wire_width: classes.iter().find_map(|c| c.wire_width).map_or(default.wire_width, mils),
        bus_width: classes.iter().find_map(|c| c.bus_width).map_or(default.bus_width, mils),
        line_style: classes.iter().find_map(|c| c.line_style).map_or(default.line_style, LineStyle::from_value),
    }
}
