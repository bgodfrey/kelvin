// Port of KiCad 10.0.8 common/tool/selection_tool.cpp (setModifiersState, the disambiguation timer and menu) and the
// main loops, SelectRectArea, SelectPolyArea, SelectMultiple and selectNet of pcbnew/tools/pcb_selection_tool.cpp and
// eeschema/tools/sch_selection_tool.cpp.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use kelvin_engine::core::PickGeometry;

use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_render::Handle;
use rune::{Drag, El, Key, KeyEvent, LineCap, Mods, Phase, Shape, Tx, canvas};

use super::super::keymap::Action;
use super::super::{State, View};
use super::{board, clarify, edit, editor, filter, per_point, screen, world};

pub(crate) const DRAG_SLOP: f32 = 4.0;
const DISAMBIGUATION_DELAY: f64 = 0.5;
const BUSY_DELAY: f64 = 0.1;
const HEADLESS_PICK_WAIT: f64 = 0.5;
pub const ACCURACY_PIXELS: f64 = 5.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Rect,
    Lasso,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub additive: bool,
    pub subtractive: bool,
    pub exclusive_or: bool,
    pub highlight_net: bool,
    pub drag_additive: bool,
    pub drag_subtractive: bool,
    pub skip_heuristics: bool,
}

impl Modifiers {
    pub fn of(mods: Mods, ctrl_click_highlights: bool) -> Modifiers {
        let (shift, ctrl, alt) = (mods.shift, mods.cmd, mods.alt);
        Modifiers {
            subtractive: ctrl && shift,
            additive: !ctrl && shift,
            exclusive_or: ctrl && !shift && !ctrl_click_highlights,
            highlight_net: ctrl && !shift && ctrl_click_highlights,
            drag_additive: (ctrl || shift) && !alt,
            drag_subtractive: ctrl && shift && !alt,
            skip_heuristics: !cfg!(windows) && alt,
        }
    }

    pub fn any(self) -> bool {
        self.additive || self.subtractive || self.exclusive_or
    }
}

#[derive(Clone, Debug)]
pub struct Candidate {
    pub id: Kiid,
    pub label: String,
    pub handles: Vec<Handle>,
}

#[derive(Debug, Default)]
pub struct Picked {
    pub kept: Vec<Candidate>,
    pub more: Vec<Candidate>,
    pub rejected: Vec<filter::Row>,
}

struct Press {
    preview: Option<super::hover::Pick>,
    at: [f32; 2],
    due: f64,
    mods: Modifiers,
    fired: bool,
}

enum Stage {
    Warm(Receiver<()>),
    Guess(Receiver<board::Decided>, Arc<PickGeometry>),
}

pub(super) struct BoardQuery {
    point: [f32; 2],
    at: V2,
    mods: Modifiers,
    since: f64,
    revision: Option<u64>,
    stage: Option<Stage>,
}

struct Pending {
    query: BoardQuery,
    preview: Option<super::hover::Pick>,
}

struct CellDrag {
    table: usize,
    anchor: V2,
    base: HashSet<Kiid>,
    mods: Modifiers,
}

pub struct Lasso {
    pub points: Vec<V2>,
    pub pointer: Option<V2>,
    pub mods: Modifiers,
}

#[derive(Default)]
pub struct Select {
    pub mode: Mode,
    press: Option<Press>,
    cells: Option<CellDrag>,
    area: Option<Modifiers>,
    area_origin: Option<V2>,
    pub lasso: Option<Lasso>,
    pub clarify: Option<clarify::Menu>,
    pub filter: filter::Filters,
    pub entered: Option<Kiid>,
    pub autostart: Option<super::sheet_draw::Kind>,
    pub cursor: rune::Cursor,
    pub hover: Option<super::hover::Hovered>,
    pub panning: bool,
    pub grip: Option<super::point_edit::Target>,
    pending: Option<Pending>,
}

impl Select {
    pub fn cancel(&mut self) {
        self.press = None;
        self.pending = None;
        self.cells = None;
        self.area = None;
        self.area_origin = None;
        self.lasso = None;
        self.clarify = None;
    }

    pub fn gesturing(&self) -> bool {
        self.area.is_some() || self.lasso.is_some() || self.cells.is_some()
    }

    pub fn at_rest(&self) -> bool {
        self.press.is_none() && self.pending.is_none() && self.cells.is_none() && self.area.is_none() && self.lasso.is_none() && self.clarify.is_none()
    }

    pub fn press_due(&self) -> Option<f64> {
        self.press.as_ref().filter(|p| !p.fired && p.due.is_finite()).map(|p| p.due)
    }

    pub fn picking(&self) -> bool {
        self.pending.is_some() || self.clarify.is_some()
    }

    pub fn busy(&self, now: f64) -> bool {
        self.pending.as_ref().is_some_and(|pending| now >= pending.query.since + BUSY_DELAY)
    }
}

const DRAG_SELECT: i32 = 0;
const DRAG_ANY: i32 = -2;

pub fn drag_moves(s: &mut State, start: [f32; 2]) -> bool {
    let setting = s.ui.common.input_mouse_left;
    if setting == DRAG_SELECT {
        return false;
    }
    if setting == DRAG_ANY {
        if let Some(id) = edit::unselected_under(s, start) {
            s.set_selection(HashSet::from([id]));
        }
    }
    edit::hovers(s, start) || !s.shown_selection().is_empty() && edit::grips(s, start)
}

pub fn primary(s: &mut State, d: &Drag, tx: &mut rune::Tx) {
    let mods = Modifiers::of(tx.mods(), s.ui.view == View::Board && s.ui.pcbnew.editing_ctrl_click_highlight);
    if s.tools.select.lasso.is_some() {
        lasso_drag(s, d, mods);
        return;
    }
    match d.phase {
        Phase::Down => {
            let preview = super::hover::previewed(s);
            super::hover::clear(s);
            s.ui.marquee = None;
            s.tools.select.pending = None;
            if s.tools.select.clarify.take().is_some() {
                s.emphasize();
                return;
            }
            let on_handle = !mods.any() && super::point_edit::on_handle(s, [d.x, d.y]);
            let due = if on_handle { f64::INFINITY } else { tx.clock() + DISAMBIGUATION_DELAY };
            s.tools.select.press = Some(Press { preview, at: [d.x, d.y], due, mods, fired: false });
            if !on_handle {
                tx.wake_at(due);
            }
            tx.live_only();
        }
        Phase::Move if s.tools.select.cells.is_some() => update_cells(s, world(s, [d.x, d.y])),
        Phase::Move if s.ui.marquee.is_some() => {
            let [x, y] = marquee_start(s, d);
            s.ui.marquee = Some([x, y, d.x, d.y]);
        }
        Phase::Move if s.tools.select.clarify.is_some() => tx.live_only(),
        Phase::Move if d.dx.hypot(d.dy) > DRAG_SLOP && s.tools.select.press.take().is_some() => {
            s.finish_board_rebuild();
            let start = [d.start_x, d.start_y];
            if !mods.any() && super::point_edit::begin(s, start) {
                super::moved(s, [d.x, d.y], tx);
            } else if begin_cells(s, start, mods) {
                update_cells(s, world(s, [d.x, d.y]));
            } else if !mods.any() && drag_moves(s, start) {
                edit::start(s, start, true);
                super::moved(s, [d.x, d.y], tx);
            } else {
                start_area(s, d, mods);
            }
        }
        Phase::Move => tx.live_only(),
        Phase::Up if s.tools.select.cells.take().is_some() => {
            s.probe_other = true;
        }
        Phase::Up => {
            let marquee = s.ui.marquee.take();
            let area = s.tools.select.area.take();
            s.tools.select.area_origin = None;
            let pressed = s.tools.select.press.take().filter(|p| !p.fired);
            if d.cancelled() {
                return;
            }
            match (marquee, area) {
                (Some(rect), Some(m)) => select_rect(s, rect, m),
                _ if d.clicks >= 2 => double_click(s, [d.x, d.y], mods),
                _ if pressed.is_some() && mods.highlight_net && toggle_cell(s, [d.x, d.y]) => {}
                _ if pressed.is_some() && mods.additive && extend_cells(s, [d.x, d.y]) => {}
                _ if pressed.is_some() && mods.highlight_net => s.highlight_net_at([d.x, d.y]),
                _ if let Some(press) = pressed => {
                    let preview = press.preview.filter(|_| !mods.any() && !mods.skip_heuristics);
                    pick(s, [d.x, d.y], mods, preview);
                }
                _ => {}
            }
        }
    }
}

fn selected_cells(s: &State) -> Option<usize> {
    let host = board::host(s).filter(|host| !host.footprint_editor)?;
    let mut table = None;
    for id in s.selected.iter() {
        let (t, _) = board::cell_of(host.board, *id)?;
        if table.is_some_and(|known| known != t) {
            return None;
        }
        table = Some(t);
    }
    table
}

fn begin_cells(s: &mut State, start: [f32; 2], mods: Modifiers) -> bool {
    if s.ui.view != View::Board {
        return false;
    }
    let only_cells = s.selected.is_empty() || s.selected.iter().all(|id| board::host(s).is_some_and(|host| board::cell_of(host.board, *id).is_some()));
    if !only_cells {
        return false;
    }
    let anchor = world(s, start);
    let Some((table, _)) = board::cell_at(s, anchor, 0) else { return false };
    s.tools.select.cells = Some(CellDrag { table, anchor, base: HashSet::clone(&s.selected), mods });
    true
}

fn update_cells(s: &mut State, at: V2) {
    let Some(drag) = s.tools.select.cells.as_ref() else { return };
    let Some(host) = board::host(s) else { return };
    let (inside, all) = (board::cells_between(host.board, drag.table, board::mirror(s, drag.anchor), board::mirror(s, at)), board::table_cell_ids(host.board, drag.table));
    let (mods, base) = (drag.mods, &drag.base);
    let mut selection: HashSet<Kiid> = s.selected.iter().copied().filter(|id| !all.contains(id)).collect();
    for id in all {
        let was = base.contains(&id);
        let take = if inside.contains(&id) { !mods.drag_subtractive && (!mods.exclusive_or || !was) } else { was && (mods.additive || mods.drag_subtractive || mods.exclusive_or) };
        if take {
            selection.insert(id);
        }
    }
    if selection != *s.selected {
        s.set_selection(selection);
    }
}

fn extend_cells(s: &mut State, point: [f32; 2]) -> bool {
    let Some(table) = selected_cells(s) else { return false };
    let at = world(s, point);
    let Some(host) = board::host(s) else { return false };
    let Some((clicked_table, clicked)) = board::cell_at(s, at, 0) else { return false };
    if clicked_table != table {
        return false;
    }
    let first = s.selected.iter().filter_map(|id| board::cell_of(host.board, *id)).map(|(_, cell)| cell).min();
    let (Some(first), Some(clicked_box)) = (first, board::cell_box(host.board, table, clicked)) else { return false };
    let Some(first_box) = board::cell_box(host.board, table, first) else { return false };
    let found = board::cells_between(host.board, table, first_box.center(), clicked_box.center());
    s.set_selection(found.into_iter().collect());
    true
}

fn toggle_cell(s: &mut State, point: [f32; 2]) -> bool {
    if selected_cells(s).is_none() {
        return false;
    }
    let at = world(s, point);
    let Some(host) = board::host(s) else { return false };
    let Some((table, cell)) = board::cell_at(s, at, 0) else { return false };
    let Some(id) = board::table_cell_ids(host.board, table).get(cell).copied() else { return false };
    if selected_cells(s) != Some(table) {
        return false;
    }
    let mut selection = HashSet::clone(&s.selected);
    if !selection.remove(&id) {
        selection.insert(id);
    }
    s.set_selection(selection);
    true
}

fn start_area(s: &mut State, d: &Drag, mods: Modifiers) {
    if !mods.drag_additive && !mods.drag_subtractive && !s.selected.is_empty() {
        s.set_selection(HashSet::new());
    }
    match s.tools.select.mode {
        Mode::Rect => {
            s.tools.select.area = Some(mods);
            s.tools.select.area_origin = Some(world(s, [d.start_x, d.start_y]));
            s.ui.marquee = Some([d.start_x, d.start_y, d.x, d.y]);
        }
        Mode::Lasso => {
            let points = vec![world(s, [d.start_x, d.start_y]), world(s, [d.x, d.y])];
            s.tools.select.lasso = Some(Lasso { points, pointer: None, mods });
        }
    }
}

fn origin_on_screen(s: &State) -> Option<[f32; 2]> {
    let origin = s.tools.select.area_origin?;
    let [x, y] = super::canvas(s).screen_at([f64::from(origin.x), f64::from(origin.y)]);
    Some([x as f32, y as f32])
}

fn marquee_start(s: &State, d: &Drag) -> [f32; 2] {
    origin_on_screen(s).unwrap_or([d.start_x, d.start_y])
}

pub(super) fn follow_pan(s: &mut State, point: [f32; 2]) {
    if s.ui.marquee.is_some() && let Some([x, y]) = origin_on_screen(s) {
        s.ui.marquee = Some([x, y, point[0], point[1]]);
    }
    if s.tools.select.cells.is_some() {
        update_cells(s, world(s, point));
    }
}

fn lasso_drag(s: &mut State, d: &Drag, mods: Modifiers) {
    let at = world(s, [d.x, d.y]);
    let Some(lasso) = s.tools.select.lasso.as_mut() else { return };
    lasso.pointer = Some(at);
    match d.phase {
        Phase::Down => {}
        Phase::Move if d.dx.hypot(d.dy) > DRAG_SLOP => lasso.points.push(at),
        Phase::Move => {}
        Phase::Up if d.clicks >= 2 => {
            let lasso = s.tools.select.lasso.take().expect("the lasso runs");
            let m = Modifiers { subtractive: lasso.mods.subtractive || mods.subtractive, exclusive_or: lasso.mods.exclusive_or, ..lasso.mods };
            select_poly(s, &lasso.points, m);
        }
        Phase::Up => lasso.points.push(at),
    }
}

pub fn lasso_key(s: &mut State, ev: &KeyEvent) -> bool {
    if !ev.is_command('z') && !matches!(ev.key, Key::Backspace | Key::Delete) {
        return false;
    }
    if let Some(lasso) = s.tools.select.lasso.as_mut() {
        lasso.points.pop();
    }
    true
}

pub fn moved(s: &mut State, point: [f32; 2]) -> bool {
    let hover_moved = super::hover::update(s, point);
    let grip = super::point_edit::hovered(s);
    let grip_changed = std::mem::replace(&mut s.tools.select.grip, grip) != grip;
    let hover = super::autostart::hover(s, point);
    let hover_changed = std::mem::replace(&mut s.tools.select.autostart, hover) != hover;
    if s.tools.select.lasso.is_none() {
        return hover_changed || grip_changed || hover_moved;
    }
    let at = world(s, point);
    if let Some(lasso) = s.tools.select.lasso.as_mut() {
        lasso.pointer = Some(at);
    }
    true
}

pub fn poll(s: &mut State, now: f64) -> bool {
    let Some(press) = s.tools.select.press.as_mut() else { return false };
    if press.fired || now < press.due {
        return false;
    }
    press.fired = true;
    let (at, mods) = (press.at, press.mods);
    if s.shown_selection().len() >= 2 && !mods.any() {
        return false;
    }
    select_point(s, at, Modifiers { skip_heuristics: true, ..mods });
    true
}

pub fn secondary(s: &mut State, point: [f32; 2]) {
    s.tools.select.press = None;
    if s.shown_selection().is_empty() {
        select_point(s, point, Modifiers::default());
    }
}

pub fn click(s: &mut State, point: [f32; 2], double: bool) {
    if double {
        double_click(s, point, Modifiers::default());
    } else {
        select_point(s, point, Modifiers::default());
    }
}

fn double_click(s: &mut State, point: [f32; 2], mods: Modifiers) {
    s.finish_board_rebuild();
    if !mods.any() && super::inplace::board_value(s, point) { return; }
    if s.shown_selection().is_empty() {
        select_point(s, point, mods);
    }
    if s.selected_group().is_some() {
        s.enter_group();
        return;
    }
    let shown = s.shown_selection();
    if let [id] = shown.as_slice()
        && let Some((_, name)) = lone_field(s, *id)
    {
        super::inplace::field(s, &name);
        return;
    }
    if let [id] = shown.as_slice()
        && let Some(name) = field_at(s, *id, world(s, point))
    {
        super::inplace::field(s, &name);
        return;
    }
    let sheet = match (shown.as_slice(), &s.sheets, s.schematic()) {
        ([id], Some(sheets), Some(schematic)) if s.ui.view == View::Schematic && super::super::sheets::is_sheet(schematic, sheets, *id) => sheets.child(*id),
        _ => None,
    };
    match sheet {
        Some(index) => s.go_to_sheet(index),
        None if !shown.is_empty() => s.run(Action::Properties),
        None => {}
    }
}

pub fn lone_field(s: &State, id: Kiid) -> Option<(Kiid, String)> {
    use kelvin_engine::sch::screen::SchItem;
    let design = s.engine.as_ref()?.design();
    let screen = s.sheets.as_ref()?.screen(design.schematic.as_ref()?);
    screen.items.iter().find_map(|item| match item {
        SchItem::Symbol(symbol) => symbol.fields.iter().enumerate().find(|&(index, _)| kelvin_engine::sch::field::symbol_field_item_id(symbol.uuid, index) == id).map(|(_, field)| (symbol.uuid, field.display_name().into_owned())),
        _ => None,
    })
}

fn field_at(s: &State, id: Kiid, at: V2) -> Option<String> {
    use kelvin_engine::sch::bounding_box::{field_shown_text, label_field_bbox, sheet_field_bbox, symbol_field_bbox};
    use kelvin_engine::sch::field::FieldParent;
    use kelvin_engine::sch::label::LabelKind;
    use kelvin_engine::sch::screen::SchItem;
    if s.ui.view != View::Schematic {
        return None;
    }
    let design = s.engine.as_ref()?.design();
    let sheets = s.sheets.as_ref()?;
    let screen = sheets.screen(design.schematic.as_ref()?);
    match screen.items.iter().find(|item| item.uuid() == id)? {
        SchItem::Symbol(symbol) => symbol.fields.iter().find(|field| field.text.visible && symbol_field_bbox(symbol, field, &field.text.text).contains(at)).map(|field| field.display_name().into_owned()),
        SchItem::Sheet(sheet) => sheet
            .fields
            .iter()
            .find(|field| field.text.visible && sheet_field_bbox(sheet, field, &field_shown_text(field, &field.text.text)).contains(at))
            .map(|field| field.canonical_name(FieldParent::Sheet).to_owned()),
        SchItem::Label(label) => {
            let parent = if label.kind == LabelKind::Global { FieldParent::GlobalLabel } else { FieldParent::Label };
            label
                .fields
                .iter()
                .find(|field| field.text.visible && !field.text.text.is_empty() && label_field_bbox(label, field, &field_shown_text(field, &field.text.text), &design.drawing).contains(at))
                .map(|field| field.canonical_name(parent).to_owned())
        }
        _ => None,
    }
}

impl BoardQuery {
    pub(super) fn new(s: &State, point: [f32; 2], mods: Modifiers) -> Self {
        Self { point, mods, since: s.ui.now, at: world(s, point), revision: super::revision(s), stage: None }
    }

    pub(super) fn valid(&self, s: &State) -> bool {
        s.ui.view == View::Board && self.revision == super::revision(s) && self.at == world(s, self.point) && s.pcb.is_some()
    }

    pub(super) fn advance(&mut self, s: &State, delay: f64) -> Option<Picked> {
        let ready = self.since + delay;
        match &self.stage {
            Some(Stage::Warm(warmed)) => {
                if matches!(wait(warmed, ready, s.ui.now, "pick"), Err(TryRecvError::Empty)) {
                    return None;
                }
            }
            Some(Stage::Guess(decided, geometry)) => match wait(decided, ready, s.ui.now, "pick") {
                Ok(decision) => {
                    if let Some(picked) = board::finish_later(s, geometry, decision) {
                        return Some(picked);
                    }
                }
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {}
            },
            None => {}
        }
        let accuracy = ACCURACY_PIXELS * per_point(s);
        let under = board::under(s, self.at, accuracy);
        if let Some(warmed) = board::warm_later(s, self.at, accuracy, &under) {
            self.stage = Some(Stage::Warm(warmed));
            return None;
        }
        match board::gather_under(s, self.at, accuracy, self.mods, &under) {
            board::Gathered::Picked(picked) => Some(picked),
            board::Gathered::Guess(guess) => {
                let (decided, geometry) = board::guess_later(s, guess);
                self.stage = Some(Stage::Guess(decided, geometry));
                None
            }
        }
    }
}

fn pick(s: &mut State, point: [f32; 2], mods: Modifiers, preview: Option<super::hover::Pick>) {
    s.tools.select.pending = None;
    if s.ui.view != View::Board {
        return select_point(s, point, mods);
    }
    board::leave_group_outside(s, world(s, point));
    let pending = Pending { query: BoardQuery::new(s, point, mods), preview };
    advance_pick(s, pending);
}

fn advance_pick(s: &mut State, mut pending: Pending) {
    let delay = if pending.preview.is_some() { BUSY_DELAY } else { HEADLESS_PICK_WAIT };
    let picked = if cfg!(test) {
        board::point(s, pending.query.at, ACCURACY_PIXELS * per_point(s), pending.query.mods)
    } else if let Some(picked) = pending.query.advance(s, delay) {
        picked
    } else {
        s.tools.select.pending = Some(pending);
        return;
    };
    let BoardQuery { point, at, mods, .. } = pending.query;
    let keep = |_: &State, item: &Candidate| !matches!(pending.preview, Some(super::hover::Pick::Chosen(id)) if item.id != id);
    if pending.preview.is_none() || picked.kept.iter().any(|item| keep(s, item)) {
        choose(s, point, at, mods, picked, keep, |_, _, _| {});
    }
}

pub(super) fn wait<T>(done: &Receiver<T>, ready: f64, now: f64, task: &str) -> Result<T, TryRecvError> {
    match (rune::is_headless(), now >= ready) {
        (true, false) => Err(TryRecvError::Empty),
        (true, true) => {
            let started = std::time::Instant::now();
            let found = done.recv().map_err(|_| TryRecvError::Disconnected);
            eprintln!("kelvin: headless {task} wait {} ms at {} ms", started.elapsed().as_secs_f64() * 1000.0, now * 1000.0);
            found
        }
        (false, _) => done.try_recv(),
    }
}

pub fn take_pick(s: &mut State, tx: &mut Tx) -> bool {
    let Some(pending) = s.tools.select.pending.take() else { return false };
    if !pending.query.valid(s) {
        return true;
    }
    let busy_at = pending.query.since + BUSY_DELAY;
    advance_pick(s, pending);
    if s.tools.select.pending.is_some() {
        tx.wake_at(if rune::is_headless() || s.ui.now >= busy_at { s.ui.now + BUSY_DELAY } else { busy_at });
        return s.ui.now >= busy_at;
    }
    true
}

pub fn select_point(s: &mut State, point: [f32; 2], mods: Modifiers) {
    select_point_where(s, point, mods, |_, _| true);
}

pub fn select_point_where(s: &mut State, point: [f32; 2], mods: Modifiers, keep: impl Fn(&State, &Candidate) -> bool) {
    select_point_trimmed(s, point, mods, keep, |_, _, _| {});
}

pub fn select_point_trimmed(s: &mut State, point: [f32; 2], mods: Modifiers, keep: impl Fn(&State, &Candidate) -> bool, trim: impl Fn(&State, V2, &mut Vec<Candidate>)) {
    let at = world(s, point);
    if matches!(s.ui.view, View::Board | View::Footprint) {
        board::leave_group_outside(s, at);
    }
    let picked = editor(s).point(s, at, ACCURACY_PIXELS * per_point(s), mods);
    choose(s, point, at, mods, picked, keep, trim);
}

fn choose(s: &mut State, point: [f32; 2], at: V2, mods: Modifiers, mut picked: Picked, keep: impl Fn(&State, &Candidate) -> bool, trim: impl Fn(&State, V2, &mut Vec<Candidate>)) {
    picked.kept.retain(|c| keep(s, c));
    trim(s, at, &mut picked.kept);
    if picked.kept.is_empty() && !picked.rejected.is_empty() {
        let (canvas, now) = (editor(s).canvas(), s.ui.now);
        s.tools.select.filter.flash(canvas, picked.rejected, now);
        if !mods.any() && !s.selected.is_empty() {
            apply(s, &[], mods);
        }
        return;
    }
    leave_group_for(s, at, &picked.kept);
    match picked.kept.len() {
        0 | 1 => {
            let ids: Vec<Kiid> = picked.kept.iter().map(|c| c.id).collect();
            if let [id] = ids[..]
                && !mods.any()
                && super::autostart::start(s, point, id)
            {
                return;
            }
            apply(s, &ids, mods);
        }
        _ => s.tools.select.clarify = Some(clarify::Menu::new(point, picked, mods)),
    }
}

fn leave_group_for(s: &mut State, at: V2, kept: &[Candidate]) {
    let Some(sheets) = &s.sheets else { return };
    let Some(entered) = sheets.entered else { return };
    let outside = sheets.groups.boxes.get(&entered).is_some_and(|&(lo, hi)| at.x < lo.x || at.x > hi.x || at.y < lo.y || at.y > hi.y);
    if outside && !kept.iter().any(|c| sheets.groups.parent(c.id) == Some(entered)) {
        s.leave_group(false);
    }
}

pub fn apply(s: &mut State, ids: &[Kiid], mods: Modifiers) {
    let mut selection = if mods.any() { HashSet::clone(&s.selected) } else { HashSet::new() };
    for &id in ids {
        if mods.subtractive || (mods.exclusive_or && selection.contains(&id)) {
            selection.remove(&id);
            for component in s.doc.components.iter().filter(|c| c.footprint_id == Some(id) || c.symbols.iter().any(|r| r.id == id)) {
                if let Some(f) = component.footprint_id {
                    selection.remove(&f);
                }
                for symbol in &component.symbols {
                    selection.remove(&symbol.id);
                }
            }
        } else {
            selection.insert(id);
        }
    }
    s.set_selection(selection);
    s.probe_other = true;
}

fn select_rect(s: &mut State, rect: [f32; 4], mods: Modifiers) {
    let touching = rect[2] < rect[0];
    let area = if super::canvas(s).rotation_deg == 0.0 {
        let (a, b) = (world(s, [rect[0], rect[1]]), world(s, [rect[2], rect[3]]));
        Area::Rect { lo: V2::new(a.x.min(b.x), a.y.min(b.y)), hi: V2::new(a.x.max(b.x), a.y.max(b.y)), touching }
    } else {
        let [x0, y0, x1, y1] = rect;
        Area::Lasso { points: [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|corner| world(s, corner)).to_vec(), touching }
    };
    select_multiple(s, &area, mods);
}

pub fn select_poly(s: &mut State, points: &[V2], mods: Modifiers) {
    if points.len() < 3 {
        return;
    }
    select_multiple(s, &Area::Lasso { points: points.to_vec(), touching: !is_clockwise(points) }, mods);
}

fn select_multiple(s: &mut State, area: &Area, mods: Modifiers) {
    let ids = editor(s).area(s, area);
    let mut selection = HashSet::clone(&s.selected);
    for id in ids {
        if mods.subtractive || (mods.exclusive_or && selection.contains(&id)) {
            selection.remove(&id);
        } else {
            selection.insert(id);
        }
    }
    s.set_selection(selection);
    s.probe_other = true;
}

pub enum Area {
    Rect { lo: V2, hi: V2, touching: bool },
    Lasso { points: Vec<V2>, touching: bool },
}

impl Area {
    pub fn takes(&self, (lo, hi): (V2, V2)) -> bool {
        let corners = [lo, V2::new(hi.x, lo.y), hi, V2::new(lo.x, hi.y)];
        match self {
            Area::Rect { lo: a, hi: b, touching: false } => lo.x >= a.x && hi.x <= b.x && lo.y >= a.y && hi.y <= b.y,
            Area::Rect { lo: a, hi: b, touching: true } => lo.x <= b.x && hi.x >= a.x && lo.y <= b.y && hi.y >= a.y,
            Area::Lasso { points, touching: false } => corners.iter().all(|&c| inside(points, c)),
            Area::Lasso { points, touching: true } => {
                corners.iter().any(|&c| inside(points, c))
                    || points.iter().any(|p| p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y)
                    || edges(points).any(|(p, q)| (0..4).any(|k| crosses(p, q, corners[k], corners[(k + 1) % 4])))
            }
        }
    }
}

pub fn edges(points: &[V2]) -> impl Iterator<Item = (V2, V2)> + '_ {
    (0..points.len()).map(move |k| (points[k], points[(k + 1) % points.len()]))
}

pub fn inside(points: &[V2], p: V2) -> bool {
    let (x, y) = (f64::from(p.x), f64::from(p.y));
    edges(points).fold(false, |inside, (a, b)| {
        let (ax, ay, bx, by) = (f64::from(a.x), f64::from(a.y), f64::from(b.x), f64::from(b.y));
        if (ay > y) != (by > y) && x < (bx - ax) * (y - ay) / (by - ay) + ax { !inside } else { inside }
    })
}

pub fn crosses(a: V2, b: V2, c: V2, d: V2) -> bool {
    let side = |p: V2, q: V2, r: V2| ((i128::from(q.x) - i128::from(p.x)) * (i128::from(r.y) - i128::from(p.y)) - (i128::from(q.y) - i128::from(p.y)) * (i128::from(r.x) - i128::from(p.x))).signum();
    side(a, b, c) * side(a, b, d) < 0 && side(c, d, a) * side(c, d, b) < 0
}

pub fn is_clockwise(points: &[V2]) -> bool {
    -0.5 * edges(points).map(|(i, j)| (f64::from(j.x) + f64::from(i.x)) * (f64::from(j.y) - f64::from(i.y))).sum::<f64>() > 0.0
}

pub fn select_net(s: &mut State) {
    if s.ui.view != View::Board {
        return;
    }
    if s.shown_selection().is_empty()
        && let Some(point) = s.ui.pointer
    {
        select_point(s, point, Modifiers::default());
    }
    let ids = board::net_items(s);
    let mut selection = HashSet::clone(&s.selected);
    selection.extend(ids);
    s.set_selection(selection);
}

fn symbol_part_is(s: &State, id: Kiid, kinds: &[&str]) -> bool {
    s.symbol_editor.parts.iter().find(|part| part.id == id).is_some_and(|part| kinds.contains(&super::super::palette::menu::symbol_kind(part)))
}

pub fn select_node(s: &mut State) {
    if s.ui.view == View::Symbol {
        if let Some(point) = s.ui.pointer {
            let before = HashSet::clone(&s.selected);
            select_point_where(s, point, Modifiers::default(), |s, c| symbol_part_is(s, c.id, &["pin"]));
            if s.shown_selection().is_empty() {
                s.set_selection(before);
            }
        }
        return;
    }
    if s.ui.view != View::Schematic {
        return;
    }
    if let Some(point) = s.ui.pointer {
        select_point_where(s, point, Modifiers::default(), |s, c| super::super::palette::menu::is_connected_item(s, c.id));
    }
}

pub fn select_connection(s: &mut State) {
    if s.ui.view == View::Symbol {
        const EXPANDABLE: &[&str] = &["pin", "shape"];
        if s.shown_selection().is_empty()
            && let Some(point) = s.ui.pointer
        {
            select_point_where(s, point, Modifiers::default(), |s, c| symbol_part_is(s, c.id, EXPANDABLE));
        }
        let kept: HashSet<Kiid> = s.shown_selection().into_iter().filter(|id| symbol_part_is(s, *id, EXPANDABLE)).collect();
        s.set_selection(kept);
        return;
    }
    let board = match s.ui.view {
        View::Schematic => false,
        View::Board => true,
        _ => return,
    };
    if s.shown_selection().is_empty()
        && let Some(point) = s.ui.pointer
    {
        select_point(s, point, Modifiers::default());
    }
    let ids: Vec<String> = s.shown_selection().iter().map(Kiid::to_string).collect();
    if ids.is_empty() {
        return;
    }
    let mut args = serde_json::json!({ "ids": ids });
    if board {
        args["pixel"] = serde_json::json!(per_point(s));
    } else if let Some(page) = super::super::palette::form::sheet_of(s).1 {
        args["page"] = serde_json::json!(page);
    }
    let (query, key) = if board { ("board.expand_connection", "ids") } else { ("schematic.expand_connection", "items") };
    let Some(Ok(answer)) = s.engine.as_ref().map(|engine| engine.query(query, &args)) else { return };
    let mut selection = HashSet::clone(&s.selected);
    selection.extend(answer[key].as_array().into_iter().flatten().filter_map(|id| Kiid::parse(id.as_str()?)));
    selection.extend(answer["pins"].as_array().into_iter().flatten().filter_map(|pin| Kiid::parse(pin["uuid"].as_str()?)));
    s.set_selection(selection);
}

pub fn select_same_sheet(s: &mut State) {
    if s.ui.view != View::Board {
        return;
    }
    let Some(engine) = s.engine.as_ref() else { return };
    let Some((_, board)) = engine.design().board.as_ref() else { return };
    let Some(footprint) = board.footprints.iter().find(|footprint| s.selected.contains(&footprint.uuid)).map(|footprint| footprint.uuid) else { return };
    let Ok(answer) = engine.query("board.select_sheet", &serde_json::json!({ "footprint": footprint.to_string() })) else { return };
    let ids: HashSet<Kiid> = answer["ids"].as_array().into_iter().flatten().filter_map(|id| Kiid::parse(id.as_str()?)).collect();
    if !ids.is_empty() {
        s.set_selection(ids);
    }
}

pub fn select_sheet_on_board(s: &mut State, path: &str) {
    let Some(engine) = s.engine.as_ref() else { return };
    if engine.design().board.is_none() {
        return;
    }
    let sheet = path[1..].find('/').map_or("/", |end| &path[end + 1..]);
    let Ok(answer) = engine.query("board.select_sheet", &serde_json::json!({ "sheet": sheet })) else { return };
    let ids: HashSet<Kiid> = answer["ids"].as_array().into_iter().flatten().filter_map(|id| Kiid::parse(id.as_str()?)).collect();
    s.set_view(View::Board);
    s.set_selection(ids);
}

pub fn table_cells_scene(s: &mut State) {
    table_scene(s, |columns| vec![0, 1, columns, columns + 1]);
}

pub fn table_cell_point_editor_scene(s: &mut State) {
    table_scene(s, |columns| vec![columns + 1]);
    if s.selected.is_empty() {
        eprintln!("kelvin: scene set-up table-cell-point-editor: no table cell is selected");
        return;
    }
    let scale = f64::from(s.canvases[super::super::BOARD].viewport()[0].max(1440.0)) / 180_000_000.0;
    s.canvases[super::super::BOARD].jump_to(([105_000_000.0, 130_000_000.0], scale));
    let Some(host) = board::host(s) else {
        eprintln!("kelvin: scene set-up table-cell-point-editor: no board is open");
        return;
    };
    let Some((table, cell)) = s.selected.iter().next().and_then(|id| board::cell_of(host.board, *id)) else {
        eprintln!("kelvin: scene set-up table-cell-point-editor: the selection is not a table cell");
        return;
    };
    if board::cell_box(host.board, table, cell).is_none() {
        eprintln!("kelvin: scene set-up table-cell-point-editor: the cell has no box");
        return;
    }
    let handles = super::point_edit::handles(s);
    let Some(&(_, corner)) = handles.first() else {
        eprintln!("kelvin: scene set-up table-cell-point-editor: the selected cell has no handles");
        return;
    };
    let press = screen(s, corner);
    s.ui.pointer = Some(press);
    if !super::point_edit::begin(s, press) {
        eprintln!("kelvin: scene set-up table-cell-point-editor: the point editor did not start on the cell");
    }
}

fn table_scene(s: &mut State, picks: impl FnOnce(usize) -> Vec<usize>) {
    s.set_view(View::Board);
    let Some(layer) = s.shown_layer(s.active_layer()).map(|row| row.name.clone()) else { return };
    s.run_command("board.add_table", serde_json::json!({ "layer": layer, "start": [60_000_000, 120_000_000], "end": [150_000_000, 140_000_000] }));
    let Some(host) = board::host(s) else { return };
    let Some(table) = host.board.drawings.iter().rposition(|drawing| matches!(drawing, kelvin_engine::pcb::item::Drawing::Table(_))) else { return };
    let cells = board::table_cell_ids(host.board, table);
    let columns = match &host.board.drawings[table] {
        kelvin_engine::pcb::item::Drawing::Table(found) => usize::try_from(found.col_count).unwrap_or(1).max(1),
        _ => 1,
    };
    let picked: HashSet<Kiid> = picks(columns).into_iter().filter_map(|k| cells.get(k).copied()).collect();
    s.set_selection(picked);
}

fn cells_overlay(s: &State) -> Vec<El> {
    let Some(host) = board::host(s).filter(|host| !host.footprint_editor && s.ui.view == View::Board) else { return Vec::new() };
    let c = &s.theme.c;
    let corners_of = |b: &kelvin_engine::geom::box2::Box2I| {
        let (lo, hi) = (b.origin(), b.end());
        [lo, V2::new(hi.x, lo.y), hi, V2::new(lo.x, hi.y)].into_iter().map(|p| screen(s, p)).collect::<Vec<_>>()
    };
    let tables: Vec<usize> = host.board.drawings.iter().enumerate()
        .filter(|(_, drawing)| matches!(drawing, kelvin_engine::pcb::item::Drawing::Table(table) if table.cells.iter().any(|cell| s.selected.contains(&cell.textbox.uuid))))
        .map(|(table, _)| table)
        .collect();
    if tables.is_empty() {
        return Vec::new();
    }
    let pointer = s.ui.pointer.map(|point| world(s, point));
    let mut shape = Shape::new();
    let mut active: Option<(Vec<[f32; 2]>, String)> = None;
    for &table in &tables {
        let kelvin_engine::pcb::item::Drawing::Table(found) = &host.board.drawings[table] else { continue };
        let columns = usize::try_from(found.col_count).unwrap_or(1).max(1);
        for (index, cell) in found.cells.iter().enumerate() {
            let Some(b) = board::cell_box(host.board, table, index) else { continue };
            let corners = corners_of(&b);
            shape = shape.stroke_with(corners.clone(), true, 1.0, LineCap::Butt, c.edge);
            if !s.selected.contains(&cell.textbox.uuid) {
                continue;
            }
            shape = shape.fill(corners.clone(), c.raised.alpha(0.6));
            let under_pointer = pointer.is_some_and(|at| at.x >= b.x() && at.x <= b.end().x && at.y >= b.y() && at.y <= b.end().y);
            if active.is_none() || under_pointer {
                let words = cell.textbox.text.text.trim().to_owned();
                let words = if words.is_empty() { format!("R{} C{}", index / columns + 1, index % columns + 1) } else { words };
                active = Some((corners.clone(), words));
                if under_pointer {
                    break;
                }
            }
        }
    }
    let mut out = Vec::new();
    if let Some((corners, words)) = active {
        shape = shape.stroke_with(corners.clone(), true, 2.0, LineCap::Butt, c.accent);
        out.push(canvas(shape).key("table-cells").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
        out.push(super::draw_marks::value_pill(s, words, [corners[0][0] + 4.0, corners[0][1] - 18.0]));
    } else {
        out.push(canvas(shape).key("table-cells").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
    }
    out
}

pub fn overlay(s: &State) -> Vec<El> {
    let Some(lasso) = &s.tools.select.lasso else {
        let mut out = cells_overlay(s);
        out.extend(super::hover::overlay(s));
        out.extend(super::hover::cue(s));
        out.extend(super::point_edit::overlay(s));
        return out;
    };
    let c = &s.theme.c;
    let mut points: Vec<V2> = lasso.points.clone();
    points.extend(lasso.pointer);
    let screen_points: Vec<[f32; 2]> = points.iter().map(|&p| screen(s, p)).collect();
    let touching = points.len() >= 3 && !is_clockwise(&points);
    let mut shape = Shape::new();
    if screen_points.len() >= 3 {
        shape = shape.fill(screen_points.clone(), c.accent.alpha(if touching { 0.04 } else { 0.08 }));
    }
    shape = shape.stroke_with(screen_points, true, 1.0, LineCap::Round, c.accent.alpha(if touching { 0.5 } else { 0.9 }));
    vec![canvas(shape).key("lasso").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))]
}
