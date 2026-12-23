// Port of KiCad 10.0.8 eeschema/tools/sch_editor_control.cpp (SimProbe: a click on a wire or a pin adds the signal to the simulator; SimTune: a click on a symbol adds its tuner).

use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::connectivity::{design::Design, graph::ConnectionGraph, items::{ItemType, build_items}};
use kelvin_engine::sch::wires::{DEFAULT_BUS_WIDTH, DEFAULT_WIRE_WIDTH};
use rune::{Drag, El, Phase, row, spacer, text};
use rune_kit::{Checkbox, glyphs};
use serde_json::json;

use super::select::{self, ACCURACY_PIXELS, Modifiers};
use super::{Active, editor, per_point, world};
use crate::shell::{State, View, chrome, sch_highlight};
use crate::theme::{space, text as ty};

pub(super) struct PinCard {
    id: Kiid,
    sheet: usize,
    revision: u64,
    at: V2,
    net: String,
    endpoints: String,
    wires: usize,
    simulation: bool,
}

pub(crate) fn show_pin(s: &mut State, id: Kiid) {
    s.tools.pin_card = pin_card(s, |_, uuid| uuid == id, false);
}

fn pin_card(s: &State, matches: impl Fn(V2, Kiid) -> bool, simulation: bool) -> Option<PinCard> {
    let engine = s.engine.as_ref()?;
    let sheet = s.sheets.as_ref()?.current;
    let schematic = engine.design().schematic.as_ref()?;
    let screen = schematic.hierarchy[sheet].screen;
    let design = Design::new(schematic, Vec::new(), engine.design().text_vars.clone());
    let table = build_items(&design, DEFAULT_WIRE_WIDTH, DEFAULT_BUS_WIDTH);
    let (index, item) = table.items.iter().enumerate().find(|(_, item)| {
        item.screen == screen && item.ty == ItemType::Pin && matches(item.start, design.symbol(screen, item.index).pins[item.sub].uuid)
    })?;
    let id = design.symbol(screen, item.index).pins[item.sub].uuid;
    let at = item.start;
    let orders = schematic.screens.iter().map(|screen| (0..screen.screen.items.len()).collect()).collect();
    let graph = ConnectionGraph::recalculate(&design, table, kelvin_engine::sch::bus_aliases::bus_alias_cache(&schematic.bus_aliases), orders);
    let net = graph.conns.name(graph.connection(index, sheet)?, false);
    let endpoint = |index, sheet| {
        let item = graph.item(index);
        let symbol = design.symbol(item.screen, item.index);
        format!("{} pin {}", design.symbol_ref(item.screen, symbol, sheet, false), symbol.pins[item.sub].number)
    };
    let mut wires = 0;
    let mut others = Vec::new();
    for &sg in graph.net_name_to_subgraphs.get(net).into_iter().flatten() {
        let group = &graph.subgraphs[sg];
        for &other in &group.items {
            match graph.item(other).ty {
                ItemType::Wire => wires += 1,
                ItemType::Pin if (other, group.sheet) != (index, sheet) => others.push(endpoint(other, group.sheet)),
                _ => {}
            }
        }
    }
    others.sort();
    let mut endpoints = endpoint(index, sheet);
    if let Some(other) = others.iter().find(|pin| !pin.starts_with('#')).or(others.first()) {
        endpoints.push_str(&format!(" → {other}"));
        if others.len() > 1 {
            endpoints.push_str(&format!(" +{}", others.len() - 1));
        }
    } else {
        endpoints.push_str(" · No other pin");
    }
    Some(PinCard { id, sheet, revision: engine.revision(), at, net: net.to_owned(), endpoints, wires, simulation })
}

fn active_pin(s: &State) -> Option<&PinCard> {
    let pin = s.tools.pin_card.as_ref()?;
    let sheets = s.sheets.as_ref()?;
    let active = if pin.simulation { s.probing() } else { s.selected.len() == 1 && s.selected.contains(&pin.id) };
    (active && s.ui.view == View::Schematic && sheets.current == pin.sheet && s.engine.as_ref()?.revision() == pin.revision).then_some(pin)
}

pub(super) fn card(s: &State) -> Option<El> {
    let pin = active_pin(s)?;
    let viewport = super::canvas(s).viewport();
    let point = super::screen(s, pin.at);
    if point.iter().zip(viewport).any(|(&p, size)| p < 0.0 || p > size as f32) {
        return None;
    }
    let w = (viewport[0] as f32 - 16.0).clamp(0.0, 264.0);
    let [x, y] = super::hint::place(s, point, [w, 96.0], viewport);
    let c = &s.theme.c;
    let highlighted = !pin.net.is_empty() && s.sheets.as_ref()?.highlighted == pin.net;
    let name = if pin.net.is_empty() { "Unconnected".to_owned() } else { kelvin_engine::sch::common::unescape_string(&pin.net) };
    let net = pin.net.clone();
    let toggle = Checkbox::new(highlighted).label("Highlight net").disabled(net.is_empty()).on_toggle(move |s: &mut State| {
        if highlighted { sch_highlight::clear(s) } else { sch_highlight::set_connection(s, net.clone()) }
    }).build(&s.theme.kit).key("probe-highlight");
    let close = chrome::icon_button(c, "probe-dismiss".into(), &glyphs::CLOSE, space::ICON_BUTTON, false)
        .label("Dismiss pin details").help("Dismiss pin details").on_press(|s: &mut State| s.tools.pin_card = None);
    let count = format!("{} {}", pin.wires, if pin.wires == 1 { "wire" } else { "wires" });
    Some(chrome::surface(c).key("probe-pin-card").pin(Some(x), Some(y), None, None).w(w).px(space::EDGE).py(space::ROW_PAD).gap(space::STRIP_PAD)
        .child(row().items_center().child(text(name.clone()).font(ty::MONO_STRONG).color(c.ink).grow(1.0).min_w(0.0).truncate().help_when_truncated(name)).child(close))
        .child(text(pin.endpoints.clone()).font(ty::MONO).color(c.ink).truncate().help_when_truncated(pin.endpoints.clone()))
        .child(row().h(space::ROW_H).items_center().gap(space::BUTTON_GAP).child(toggle).child(spacer()).child(text(count).font(ty::FIGURE).color(c.ink))))
}

pub fn start(s: &mut State, tool: Active) {
    if s.simulator.is_some() && matches!(s.ui.view, View::Schematic) {
        super::end_active(s);
        s.tools.select.cancel();
        s.tools.active = Some(tool);
    }
}

pub fn primary(s: &mut State, d: &Drag, tune: bool) {
    if matches!(d.phase, Phase::Up) && !d.cancelled() && d.dx.hypot(d.dy) <= select::DRAG_SLOP {
        if tune { tune_click(s, [d.x, d.y]) } else { click(s, [d.x, d.y]) }
    }
}

pub fn moved(s: &mut State, point: [f32; 2]) -> bool {
    if !active_pin(s).is_some_and(|pin| pin.simulation) {
        sch_highlight::hover_net_at(s, point);
    }
    true
}

pub fn cancel(s: &mut State) {
    s.tools.pin_card = None;
    s.tools.active = None;
    sch_highlight::clear(s);
}

pub(super) fn click(s: &mut State, point: [f32; 2]) {
    let at = world(s, point);
    let threshold = (ACCURACY_PIXELS * per_point(s)).round() as i64;
    let mut args = json!({ "x": at.x, "y": at.y, "threshold": threshold });
    if let Some(document) = crate::shell::palette::form::sheet_of(s).0 {
        args["document"] = json!(document);
    }
    let Some(reply) = s.engine.as_ref().and_then(|engine| engine.query("sim.probe", &args).ok()) else { return };
    s.tools.pin_card = if reply["kind"] == "current" {
        pin_card(s, |p, _| p.x.abs_diff(at.x) <= threshold as u32 && p.y.abs_diff(at.y) <= threshold as u32, true)
    } else {
        None
    };
    if let Some(signal) = reply["signal"].as_str() {
        s.simulator_probe(signal);
    }
}

fn tune_click(s: &mut State, point: [f32; 2]) {
    let at = world(s, point);
    let picked = editor(s).point(s, at, ACCURACY_PIXELS * per_point(s), Modifiers::default());
    let found = picked.kept.iter().find_map(|candidate| s.doc.components.iter().find(|component| component.symbols.iter().any(|symbol| symbol.id == candidate.id)).map(|component| (component.reference.clone(), candidate.id)));
    if let Some((reference, id)) = found {
        s.simulator_tune(&reference, Some(id));
    }
}
