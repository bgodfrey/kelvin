// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) kicad/multiboard/mb_sch_frame.cpp (MB_SCH_CANVAS): the boards as
// boxes with their connectors, and the connections between them.

use kelvin_engine::multiboard::schematic::{BoardEntry, Connection, ConnectionType, Module, Schematic};
use rune::{Color, Cursor, Drag, El, LineCap, Phase, Shape, Tx, WheelEvent, canvas, col, el, row, text};

use super::system::{Dragging, Picked, System};
use crate::shell::State;
use crate::shell::chrome::Cut;
use crate::theme::{Colors, radius, space, stroke, text as ty};

const HEADER_MM: f64 = 22.0;
const ROW_MM: f64 = 15.0;
const ROW_H_MM: f64 = 11.5;
const SAME_COLUMN_MM: f64 = 20.0;
const SNAP_MM: f64 = 0.5;
const MOST_ROWS: usize = 8;
const MARGIN_MM: [f64; 2] = [20.0, 25.0];
const COLUMN_GAP_MM: f64 = 60.0;
const GRID_MM: f64 = 10.0;
const LOOP_ROOM_MM: f64 = 48.0;
const MIN_ZOOM: f32 = 0.4;
const MAX_ZOOM: f32 = 10.0;
const FIT_ZOOM: f32 = 3.2;
const FIT_TOP: f32 = 48.0;
const FIT_EDGE: f32 = 32.0;
const READABLE_ROW: f32 = 20.0;
const GRID_PX: f32 = 12.0;
const LOOP_PX: f32 = 36.0;
const LANE_PX: f32 = 12.0;
const REACH_PX: f32 = 7.0;
const WHEEL_ZOOM: f32 = 1.12;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Look {
    pub zoom: f32,
    pub pan: [f32; 2],
}

impl Look {
    fn point(&self, mm: [f64; 2]) -> [f32; 2] {
        [0, 1].map(|axis| mm[axis] as f32 * self.zoom + self.pan[axis])
    }

    fn mm(&self, point: [f32; 2]) -> [f64; 2] {
        [0, 1].map(|axis| f64::from((point[axis] - self.pan[axis]) / self.zoom))
    }

    fn zoomed(&self, at: [f32; 2], factor: f32) -> Look {
        let zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let applied = zoom / self.zoom;
        Look { zoom, pan: [0, 1].map(|axis| at[axis] - (at[axis] - self.pan[axis]) * applied) }
    }
}

fn is_used(model: &Schematic, module: &str, reference: &str) -> bool {
    model.connections.iter().any(|connection| [&connection.from_module, &connection.from_entry] == [module, reference] || [&connection.to_module, &connection.to_entry] == [module, reference])
}

fn shown<'a>(model: &Schematic, module: &'a Module) -> Vec<&'a BoardEntry> {
    let all = module.entries.len() <= MOST_ROWS;
    module.entries.iter().filter(|entry| all || is_used(model, &module.id, &entry.reference)).collect()
}

fn height(model: &Schematic, module: &Module) -> f64 {
    let rows = shown(model, module).len();
    let more = usize::from(rows < module.entries.len());
    let needed = HEADER_MM + 2.0 + (rows + more) as f64 * ROW_MM;
    if more == 0 { module.sch_size_mm[1].max(needed) } else { needed }
}

pub(super) fn arrange(model: &mut Schematic) {
    let mut columns: Vec<Vec<usize>> = Vec::new();
    let mut left: Vec<usize> = (0..model.modules.len()).collect();
    let joined = |a: &str, b: &str| model.connections.iter().any(|connection| (connection.from_module == a && connection.to_module == b) || (connection.from_module == b && connection.to_module == a));
    while !left.is_empty() {
        let next: Vec<usize> = match columns.last() {
            Some(last) => left.iter().copied().filter(|at| last.iter().any(|before| joined(&model.modules[*before].id, &model.modules[*at].id))).collect(),
            None => Vec::new(),
        };
        let next = if next.is_empty() { vec![left[0]] } else { next };
        left.retain(|at| !next.contains(at));
        columns.push(next);
    }
    let mut x = MARGIN_MM[0];
    for column in columns {
        let mut y = MARGIN_MM[1];
        let widest = column.iter().map(|at| model.modules[*at].sch_size_mm[0]).fold(0.0, f64::max);
        for at in column {
            let tall = height(model, &model.modules[at]);
            model.modules[at].sch_at_mm = [x, y];
            y += tall + SAME_COLUMN_MM;
        }
        x += widest + COLUMN_GAP_MM;
    }
}

pub(super) fn is_piled_up(model: &Schematic) -> bool {
    model.modules.iter().enumerate().any(|(at, module)| model.modules[at + 1..].iter().any(|other| other.sch_at_mm == module.sch_at_mm))
}

fn row_middle(module: &Module, index: usize) -> f64 {
    module.sch_at_mm[1] + HEADER_MM + index as f64 * ROW_MM + ROW_H_MM / 2.0
}

fn same_column(from: &Module, to: &Module) -> bool {
    (from.sch_at_mm[0] - to.sch_at_mm[0]).abs() < SAME_COLUMN_MM
}

pub(super) fn fit(model: &Schematic, area: [f32; 2]) -> Look {
    let mut bounds = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for module in &model.modules {
        let far = [module.sch_at_mm[0] + module.sch_size_mm[0], module.sch_at_mm[1] + height(model, module)];
        bounds = ([0, 1].map(|axis| bounds.0[axis].min(module.sch_at_mm[axis])), [0, 1].map(|axis| bounds.1[axis].max(far[axis])));
    }
    if model.modules.is_empty() {
        return Look { zoom: 2.0, pan: [FIT_EDGE; 2] };
    }
    let looped = model.connections.iter().any(|connection| model.module(&connection.from_module).zip(model.module(&connection.to_module)).is_some_and(|(from, to)| same_column(from, to)));
    if looped {
        bounds.1[0] += LOOP_ROOM_MM;
    }
    let size = [0, 1].map(|axis| (bounds.1[axis] - bounds.0[axis]).max(1.0) as f32);
    let room = [area[0] - 2.0 * FIT_EDGE, area[1] - FIT_EDGE - FIT_TOP].map(|side| side.max(1.0));
    let zoom = (room[0] / size[0]).min(room[1] / size[1]).clamp(MIN_ZOOM, FIT_ZOOM);
    let start = [(area[0] - size[0] * zoom) / 2.0, FIT_TOP + (room[1] - size[1] * zoom) / 2.0];
    Look { zoom, pan: [0, 1].map(|axis| start[axis] - bounds.0[axis] as f32 * zoom) }
}

struct Wire<'a> {
    connection: &'a Connection,
    path: [[f32; 2]; 4],
}

fn port(model: &Schematic, module: &Module, reference: &str, right: bool, look: &Look) -> Option<[f32; 2]> {
    let index = shown(model, module).iter().position(|entry| entry.reference == reference)?;
    Some(look.point([module.sch_at_mm[0] + if right { module.sch_size_mm[0] } else { 0.0 }, row_middle(module, index)]))
}

fn sides(from: &Module, to: &Module) -> (bool, bool) {
    if same_column(from, to) {
        return (true, true);
    }
    let onward = from.sch_at_mm[0] <= to.sch_at_mm[0];
    (onward, !onward)
}

fn wires<'a>(model: &'a Schematic, look: &Look) -> Vec<Wire<'a>> {
    let made = model.connections.iter().enumerate().filter_map(|(index, connection)| {
        let (from, to) = (model.module(&connection.from_module)?, model.module(&connection.to_module)?);
        let (from_right, to_right) = sides(from, to);
        let (start, end) = (port(model, from, &connection.from_entry, from_right, look)?, port(model, to, &connection.to_entry, to_right, look)?);
        let lane = index as f32 * LANE_PX;
        let middle = if same_column(from, to) { start[0].max(end[0]) + LOOP_PX + lane } else { (start[0] + end[0]) / 2.0 + lane - LANE_PX };
        Some(Wire { connection, path: [start, [middle, start[1]], [middle, end[1]], end] })
    });
    made.collect()
}

fn distance(point: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (along, to) = ([b[0] - a[0], b[1] - a[1]], [point[0] - a[0], point[1] - a[1]]);
    let length = along[0] * along[0] + along[1] * along[1];
    let at = if length > 0.0 { ((to[0] * along[0] + to[1] * along[1]) / length).clamp(0.0, 1.0) } else { 0.0 };
    (to[0] - at * along[0]).hypot(to[1] - at * along[1])
}

fn hit(model: &Schematic, look: &Look, point: [f32; 2]) -> Option<Picked> {
    let at = look.mm(point);
    let inside = |module: &&Module| (0..2).all(|axis| at[axis] >= module.sch_at_mm[axis]) && at[0] <= module.sch_at_mm[0] + module.sch_size_mm[0] && at[1] <= module.sch_at_mm[1] + height(model, module);
    if let Some(module) = model.modules.iter().rev().find(inside) {
        return Some(Picked::Module(module.id.clone()));
    }
    let near = |wire: &Wire| wire.path.windows(2).map(|ends| distance(point, ends[0], ends[1])).fold(f32::INFINITY, f32::min);
    let wires = wires(model, look);
    let (nearest, reach) = wires.iter().map(|wire| (wire, near(wire))).min_by(|a, b| a.1.total_cmp(&b.1))?;
    (reach <= REACH_PX).then(|| Picked::Connection(nearest.connection.id.clone()))
}

pub(super) fn ink(c: &Colors, kind: ConnectionType) -> Color {
    match kind {
        ConnectionType::Direct => c.wire,
        ConnectionType::Wire => c.ink_muted,
        ConnectionType::Cable => c.warning,
        ConnectionType::Harness => c.bus,
    }
}

pub(super) fn kind_name(kind: ConnectionType) -> &'static str {
    match kind {
        ConnectionType::Direct => "Direct",
        ConnectionType::Wire => "Wire",
        ConnectionType::Cable => "Cable",
        ConnectionType::Harness => "Harness",
    }
}

fn dashes(mut shape: Shape, path: &[[f32; 2]], pattern: &[f32], width: f32, color: Color) -> Shape {
    let (mut step, mut left) = (0, pattern[0]);
    for ends in path.windows(2) {
        let length = (ends[1][0] - ends[0][0]).hypot(ends[1][1] - ends[0][1]);
        let on_path = |at: f32| [0, 1].map(|axis| ends[0][axis] + (ends[1][axis] - ends[0][axis]) * at / length);
        let mut at = 0.0;
        while at < length {
            let until = (at + left).min(length);
            if step % 2 == 0 {
                shape = shape.line(on_path(at), on_path(until), width, LineCap::Butt, color);
            }
            left -= until - at;
            at = until;
            if left <= 0.0 {
                step = (step + 1) % pattern.len();
                left = pattern[step];
            }
        }
    }
    shape
}

fn drawn(mut shape: Shape, c: &Colors, wire: &Wire, picked: bool) -> Shape {
    let (path, color) = (wire.path.to_vec(), ink(c, wire.connection.kind));
    if picked {
        shape = shape.stroke(path.clone(), 11.0, c.ink.alpha(0.22));
    }
    match wire.connection.kind {
        ConnectionType::Direct => shape.stroke(path.clone(), 4.5, color).stroke(path, 1.2, c.ground),
        ConnectionType::Wire => shape.stroke(path, 2.0, color),
        ConnectionType::Cable => dashes(shape.stroke(path, 5.5, color), &wire.path, &[8.0, 6.0], 2.0, c.ground),
        ConnectionType::Harness => dashes(shape.stroke(path, 6.5, color), &wire.path, &[10.0, 4.0, 2.0, 4.0], 2.0, c.ground),
    }
}

fn grid(c: &Colors, look: &Look, area: [f32; 2]) -> Shape {
    let step = GRID_MM as f32 * look.zoom;
    let mut shape = Shape::new();
    if step < GRID_PX {
        return shape;
    }
    for axis in 0..2 {
        let mut at = look.pan[axis].rem_euclid(step);
        while at < area[axis] {
            let ends = if axis == 0 { ([at, 0.0], [at, area[1]]) } else { ([0.0, at], [area[0], at]) };
            shape = shape.line(ends.0, ends.1, stroke::HAIRLINE, LineCap::Butt, c.rule);
            at += step;
        }
    }
    shape
}

fn dot(c: &Colors, at: [f32; 2], size: f32, color: Color) -> El {
    el().pin(Some(at[0] - size / 2.0), Some(at[1] - size / 2.0), None, None).size(size, size).radius(radius::FULL).fill(color).border(stroke::RING, c.ground)
}

fn board_card(system: &System, model: &Schematic, module: &Module, look: &Look, c: &Colors) -> El {
    let picked = system.picked.as_ref() == Some(&Picked::Module(module.id.clone()));
    let [x, y] = look.point(module.sch_at_mm);
    let (width, tall) = (module.sch_size_mm[0] as f32 * look.zoom, height(model, module) as f32 * look.zoom);
    let row_h = ROW_MM as f32 * look.zoom;
    let title = if module.title.is_empty() { &module.id } else { &module.title };
    let stale = system.is_stale(&module.id);
    let size = format!("{} \u{d7} {} mm{}", super::form::shown(module.board_mm[0]), super::form::shown(module.board_mm[1]), if stale { " \u{b7} changed on disk" } else { "" });
    let used = |reference: &str| is_used(model, &module.id, reference);
    let entries = shown(model, module);
    let hidden = module.entries.len() - entries.len();
    let more = (hidden > 0 && row_h >= READABLE_ROW).then(|| {
        let words = if entries.is_empty() { format!("{hidden} connectors") } else { format!("{hidden} more connectors") };
        row().pin(Some(0.0), Some((HEADER_MM + entries.len() as f64 * ROW_MM) as f32 * look.zoom), Some(0.0), None).h(ROW_H_MM as f32 * look.zoom).px(space::EDGE).items_center().child(text(words).font(ty::MICRO).color(c.ink_muted))
    });
    let head = col().h((HEADER_MM as f32 - 2.0) * look.zoom).px(space::EDGE).justify_center().min_w(0.0).child(Cut::Middle.text(title.clone()).font(ty::BODY_STRONG).color(c.ink).min_w(0.0));
    let head = if row_h >= READABLE_ROW { head.child(Cut::Tail.text(size).font(ty::MICRO).color(if stale { c.warning } else { c.ink_muted }).min_w(0.0)) } else { head };
    let rows = entries.iter().enumerate().filter(|_| row_h >= READABLE_ROW).map(|(index, entry)| {
        let about = if entry.value.is_empty() { &entry.footprint } else { &entry.value };
        row().pin(Some(0.0), Some((HEADER_MM + index as f64 * ROW_MM) as f32 * look.zoom), Some(0.0), None)
            .h(ROW_H_MM as f32 * look.zoom)
            .px(space::EDGE)
            .gap(space::ROW_PAD)
            .items_center()
            .child(text(entry.reference.clone()).font(ty::FIGURE).color(if used(&entry.reference) { c.ink } else { c.ink_muted }))
            .child(Cut::Tail.text(about.clone()).font(ty::MICRO).color(c.ink_muted).min_w(0.0).grow(1.0))
            .child(text(format!("{}P{}", entry.pins.len(), if entry.is_bottom() { " \u{b7} bottom" } else { "" })).font(ty::MICRO).color(c.ink_muted))
    });
    el().key(format!("mb-board-{}", module.id))
        .pin(Some(x), Some(y), None, None)
        .size(width, tall)
        .radius(radius::PANEL)
        .fill(c.raised)
        .border(if picked { stroke::RING } else { stroke::HAIRLINE }, if picked { c.selected_bar } else { c.edge })
        .clip_rounded(radius::PANEL)
        .child(head)
        .children(rows)
        .children(more)
}

fn ports(model: &Schematic, look: &Look, c: &Colors) -> Vec<El> {
    let mut dots = Vec::new();
    for module in &model.modules {
        for entry in shown(model, module) {
            let own = [&module.id, &entry.reference];
            let mut used = [false; 2];
            for connection in &model.connections {
                let Some((from, to)) = model.module(&connection.from_module).zip(model.module(&connection.to_module)) else { continue };
                let (from_right, to_right) = sides(from, to);
                if [&connection.from_module, &connection.from_entry] == own {
                    used[usize::from(from_right)] = true;
                }
                if [&connection.to_module, &connection.to_entry] == own {
                    used[usize::from(to_right)] = true;
                }
            }
            if used == [false; 2] {
                dots.extend(port(model, module, &entry.reference, true, look).map(|at| dot(c, at, 7.0, c.ink_muted)));
            }
            dots.extend((0..2).filter(|side| used[*side]).filter_map(|side| port(model, module, &entry.reference, side == 1, look)).map(|at| dot(c, at, 11.0, c.wire)));
        }
    }
    dots
}

fn label(system: &System, wire: &Wire, taken: &mut Vec<[f32; 2]>, c: &Colors) -> El {
    let id = &wire.connection.id;
    let found: Vec<&str> = system.violations.iter().filter(|violation| violation.connection == *id && violation.severity != "info").map(|violation| violation.severity).collect();
    let name = if wire.connection.label.is_empty() { id } else { &wire.connection.label };
    let words = if found.is_empty() { name.clone() } else { format!("{name} \u{b7} {}", found.len()) };
    let color = if found.contains(&"error") { c.error } else if found.is_empty() { c.ink } else { c.warning };
    let (width, tall) = (words.chars().count() as f32 * 7.0 + 16.0, 20.0);
    let mut at = [wire.path[1][0], (wire.path[1][1] + wire.path[2][1]) / 2.0];
    while taken.iter().any(|known| (known[1] - at[1]).abs() < tall + 2.0 && (known[0] - at[0]).abs() < width) {
        at[1] += tall + 2.0;
    }
    taken.push(at);
    row().key(format!("mb-wire-{id}"))
        .pin(Some(at[0] - width / 2.0), Some(at[1] - tall / 2.0), None, None)
        .size(width, tall)
        .center()
        .radius(radius::KEYCAP)
        .fill(c.panel)
        .border(stroke::HAIRLINE, if system.picked.as_ref() == Some(&Picked::Connection(id.clone())) { c.selected_bar } else { c.edge })
        .child(text(words).font(ty::MICRO).color(color))
}

pub(super) fn view(s: &State, system: &System, area: [f32; 2]) -> El {
    let c = &s.theme.c;
    let Some(model) = system.model() else { return el() };
    let look = system.look.unwrap_or_else(|| fit(model, area));
    let wires = wires(model, &look);
    let is_picked = |wire: &Wire| system.picked.as_ref() == Some(&Picked::Connection(wire.connection.id.clone()));
    let shape = wires.iter().fold(Shape::new(), |shape, wire| drawn(shape, c, wire, is_picked(wire)));
    let mut taken = Vec::new();
    let labels: Vec<El> = wires.iter().map(|wire| label(system, wire, &mut taken, c)).collect();
    let moving = system.dragging.is_some();
    let pointer = el().key("mb-diagram")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .cursor(if moving { Cursor::Grabbing } else { Cursor::Default })
        .role("img")
        .label(format!("System schematic: {} boards, {} connections", model.modules.len(), model.connections.len()))
        .on_drag(|s: &mut State, drag: &mut Drag, _: &mut Tx| s.diagram_drag(drag))
        .on_wheel(move |s: &mut State, event: WheelEvent, _: &mut Tx| s.diagram_wheel(&event, area));
    el().size(area[0], area[1])
        .fill(c.ground)
        .clip_rounded(0.0)
        .child(canvas(grid(c, &look, area)).pin(Some(0.0), Some(0.0), None, None).size(area[0], area[1]))
        .children(model.modules.iter().map(|module| board_card(system, model, module, &look, c)))
        .child(canvas(shape).pin(Some(0.0), Some(0.0), None, None).size(area[0], area[1]))
        .children(ports(model, &look, c))
        .children(labels)
        .child(pointer)
}

impl State {
    pub(super) fn diagram_drag(&mut self, drag: &Drag) {
        let system = self.system();
        let Some(doc) = system.doc.as_mut() else { return };
        let look = system.look.unwrap_or_else(|| fit(&doc.model, [drag.w, drag.h]));
        match drag.phase {
            Phase::Down => {
                let picked = hit(&doc.model, &look, [drag.x, drag.y]);
                let module = match &picked {
                    Some(Picked::Module(id)) => doc.model.module(id).map(|module| (id.clone(), module.sch_at_mm)),
                    _ => None,
                };
                system.dragging = Some(Dragging { module, look, before: doc.model.clone() });
                self.system_pick(picked);
            }
            Phase::Move => match &system.dragging {
                Some(Dragging { module: Some((id, start)), look, .. }) => {
                    system.look = Some(*look);
                    let moved = [drag.dx, drag.dy].map(|travel| f64::from(travel / look.zoom));
                    if let Some(module) = doc.model.module_mut(id) {
                        module.sch_at_mm = [0, 1].map(|axis| ((start[axis] + moved[axis]) / SNAP_MM).round() * SNAP_MM);
                    }
                }
                Some(Dragging { look, .. }) => system.look = Some(Look { zoom: look.zoom, pan: [look.pan[0] + drag.dx, look.pan[1] + drag.dy] }),
                None => {}
            },
            Phase::Up => {
                let Some(dragging) = system.dragging.take() else { return };
                if drag.cancelled() {
                    doc.model = dragging.before;
                } else if doc.changed_from(dragging.before) {
                    self.system_changed();
                }
            }
        }
    }

    pub(super) fn diagram_wheel(&mut self, event: &WheelEvent, area: [f32; 2]) -> bool {
        let system = self.system();
        let Some(model) = system.model() else { return false };
        let look = system.look.unwrap_or_else(|| fit(model, area));
        if event.dx == 0.0 && event.dy == 0.0 {
            return false;
        }
        let slides = event.precise && !event.mods.cmd && !event.mods.ctrl;
        system.look = Some(if slides {
            Look { zoom: look.zoom, pan: [look.pan[0] + event.dx, look.pan[1] + event.dy] }
        } else {
            let turn = if event.dy != 0.0 { event.dy } else { event.dx };
            look.zoomed([event.x, event.y], if turn > 0.0 { WHEEL_ZOOM } else { 1.0 / WHEEL_ZOOM })
        });
        true
    }

    pub(super) fn diagram_arrange(&mut self) {
        self.system_edit(arrange);
        self.system().look = None;
    }

    pub(super) fn diagram_fit(&mut self) {
        self.system().look = None;
    }
}
