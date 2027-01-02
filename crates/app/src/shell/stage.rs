mod host;

use std::collections::{HashMap, HashSet};

use kelvin_app::canvas::{self, Canvas, Insets};
use kelvin_engine::drawing_sheet::PageInfo;
use kelvin_engine::geom::V2;
use kelvin_engine::gerber::IU_PER_MM;
use kelvin_engine::geom::corner_strategy::CornerStrategy;
use kelvin_engine::geom::shape::ARC_LOW_DEF;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::field::FieldId;
use kelvin_engine::sch::screen::SchItem;
use rune::{Align, Cursor, El, PointerEvent, Tx, col, el, text};
use serde_json::json;

use super::frame::{Frame, fit_margins};
use super::model::{ComponentEntry, Selection, SelectionMember};
use super::open::Opening;
use super::probe;
use super::{BOARD, FOOTPRINT, SHEET, SYMBOL, State, View, footprint_editor, gerbview, props, symbol_editor, tools, viewer3d};
use crate::theme::{motion, radius, space, text as ty};

const HIT_SLOP_POINTS: f64 = 4.0;

pub fn canvases(s: &mut State) -> &mut [Canvas] {
    let preview = tools::draw_tool(s).is_some_and(|d| d.dims_board());
    s.canvases[BOARD].scene.dim_preview = preview && s.ui.view == View::Board;
    s.canvases[FOOTPRINT].scene.dim_preview = preview && s.ui.view == View::Footprint;
    &mut s.canvases
}

fn world(canvas: &Canvas, [point_x, point_y]: [f32; 2]) -> V2 {
    let [wx, wy] = canvas.world_at([f64::from(point_x), f64::from(point_y)]);
    V2::new(wx.round() as i32, wy.round() as i32)
}

fn title_case(kind: &str) -> String {
    let words = kind.replace('_', " ");
    let mut chars = words.chars();
    chars.next().map(|f| f.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

impl State {
    pub fn set_selection(&mut self, mut ids: HashSet<Kiid>) {
        if !super::workspace::split::stored_both(self) || self.split.linked {
            let linked = self.linked_to(&ids);
            ids.extend(linked);
        }
        self.selected = std::sync::Arc::new(ids);
        self.selection_order.retain(|id| self.selected.contains(id));
        if self.selection_order.len() < self.selected.len() {
            let mut added: Vec<Kiid> = if self.selection_order.len() < 64 {
                self.selected.iter().filter(|id| !self.selection_order.contains(id)).copied().collect()
            } else {
                let retained = self.selection_order.iter().copied().collect();
                self.selected.difference(&retained).copied().collect()
            };
            added.sort();
            self.selection_order.extend(added);
        }
        self.emphasize();
        self.doc.selection = self.describe_selection();
        self.sync_inspector_drafts();
        if self.ui.view == View::Board && let [only] = self.shown_selection()[..] {
            self.start_stand_in_note(only);
        }
        super::net_navigator::follow(self);
    }

    fn linked_to(&self, ids: &HashSet<Kiid>) -> Vec<Kiid> {
        let current = self.sheets.as_ref().map(|sheets| sheets.current);
        let on_board = |component: &&ComponentEntry| component.footprint_id.is_some_and(|footprint| ids.contains(&footprint));
        let mut linked: Vec<&ComponentEntry> = self.doc.components.iter().filter(on_board).collect();
        let claimed: HashSet<Kiid> = linked.iter().flat_map(|component| &component.symbols).map(|symbol| symbol.id).collect();
        let mut by_symbol: HashMap<Kiid, (bool, &ComponentEntry)> = HashMap::new();
        for component in &self.doc.components {
            for symbol in component.symbols.iter().filter(|symbol| ids.contains(&symbol.id) && !claimed.contains(&symbol.id)) {
                let here = Some(symbol.sheet) == current;
                let of = by_symbol.entry(symbol.id).or_insert((here, component));
                if here && !of.0 {
                    *of = (here, component);
                }
            }
        }
        linked.extend(by_symbol.into_values().map(|(_, component)| component));
        linked.iter().flat_map(|component| component.footprint_id.into_iter().chain(component.symbols.iter().map(|symbol| symbol.id))).collect()
    }

    pub(super) fn catch_up_sheet_emphasis(&mut self) -> bool {
        let stale = self.sheets.as_ref().is_some_and(|sheets| sheets.emphasis_stale);
        if stale && !self.sheet_ghost_shown() && super::workspace::split::shows(self, View::Schematic) {
            self.emphasize();
            return true;
        }
        false
    }

    pub(crate) fn go_to_selected_sheet(&mut self) {
        let Some(current) = self.sheets.as_ref().map(|s| s.current) else { return };
        let sheets: Vec<usize> = self.doc.components.iter().flat_map(|c| &c.symbols).filter(|r| self.selected.contains(&r.id)).map(|r| r.sheet).collect();
        if let Some(&sheet) = sheets.first()
            && !sheets.contains(&current)
        {
            self.go_to_sheet(sheet);
        }
    }

    pub fn focus_on_items(&mut self, items: Vec<Kiid>) {
        self.focus_items = items;
        self.emphasize();
    }

    pub fn emphasize(&mut self) {
        self.withdraw_typed_place();
        self.tools.select.hover = None;
        let ghost = self.sheet_ghost_shown();
        let sheet_shown = super::workspace::split::shows(self, View::Schematic);
        let hide_sheet = self.flash_hides(View::Schematic);
        if let Some(sheets) = self.sheets.as_mut().filter(|_| !ghost) {
            if sheet_shown {
                let empty = HashSet::new();
                sheets.emphasize(&mut self.canvases[SHEET].scene, if hide_sheet { &empty } else { &self.selected }, &self.focus_items);
            }
            sheets.emphasis_stale = !sheet_shown;
        }
        let emphasis = self.board_emphasis();
        if let Some(pcb) = self.pcb.as_mut() {
            let board = pcb.board().clone();
            pcb.select_footprints(&mut self.canvases[BOARD].scene, &board, &emphasis.selected);
        }
        let kept = self.tour_reference_pads();
        if let Some(pcb) = self.pcb.as_mut() {
            pcb.keep_references_of(&kept);
            pcb.dim_to = if kept.is_empty() { 0.30 } else { 0.55 };
            pcb.emphasize(&mut self.canvases[BOARD].scene, &emphasis.brightened, &emphasis.nets, emphasis.dim);
        }
        self.xray_paint();
        self.crosstalk_refresh();
        super::signals::follow(self);
        self.sync_marker_path();
        let symbol = &self.symbol_editor;
        super::symbol_editor::emphasize(&symbol.parts, &symbol.backgrounds, &mut self.canvases[SYMBOL].scene, &self.selected);
        let fe = &mut self.footprint_editor;
        if let Some(pcb) = fe.pcb.as_mut() {
            let mut lit = HashSet::clone(&self.selected);
            lit.extend(self.pad_table.as_ref().and_then(|table| table.rows.get(table.active.0)).and_then(|draft| Kiid::parse(&draft.id)));
            pcb.emphasize(&mut self.canvases[FOOTPRINT].scene, &lit, &[], true);
        }
        self.follow_typed_place();
    }

    pub(crate) fn board_emphasis(&self) -> super::pcb::BoardEmphasis {
        let selected = if self.flash_hides(View::Board) { Default::default() } else { self.selected.clone() };
        let mut brightened = HashSet::clone(&selected);
        brightened.extend(self.ghost_lit().into_iter().flatten().copied());
        let (hover, dim) = tools::inspect_emphasis(self);
        brightened.extend(hover);
        brightened.extend(self.focus_items.iter().copied());
        brightened.extend(self.xray_marked());
        let lens = self.lens.lit();
        brightened.extend(lens.iter().flat_map(|set| set.footprints.iter().copied()));
        let nets = self.net.into_iter().chain(self.also_nets.iter().copied()).chain(lens.iter().flat_map(|set| set.nets.iter().copied())).collect();
        super::pcb::BoardEmphasis { selected, brightened, nets, dim }
    }

    pub fn set_net(&mut self, net: Option<i32>) {
        if net != self.net && self.net.is_some() {
            self.last_net = self.net;
        }
        self.current_net = net;
        self.apply_net(net);
    }

    fn apply_net(&mut self, net: Option<i32>) {
        let changed = net != self.net;
        self.net = net;
        self.also_nets.clear();
        if changed {
            self.cross_probe_net();
        }
        self.emphasize();
    }

    pub fn clear_highlight(&mut self) {
        self.set_net(None);
        self.last_net = None;
    }

    pub fn toggle_net_highlight(&mut self) {
        let turn_on = self.net.is_none() && self.current_net.is_some();
        self.apply_net(if turn_on { self.current_net } else { None });
    }

    pub fn toggle_last_net_highlight(&mut self) {
        let last = self.last_net;
        self.last_net = self.net;
        self.current_net = last;
        self.apply_net(last);
    }

    pub fn highlight_net_selection(&mut self) {
        let Some(pcb) = &self.pcb else { return };
        let nets = pcb.selection_nets(pcb.board(), &self.selected);
        match nets.first() {
            Some(&net) => {
                self.set_net(Some(net));
                self.also_nets = nets.iter().copied().skip(1).collect();
                self.emphasize();
            }
            None => {
                if let Some(point) = self.ui.pointer {
                    self.pick_net_at(point, false);
                }
            }
        }
    }

    pub fn highlight_net_under_pointer(&mut self) {
        if let Some(point) = self.ui.pointer {
            self.highlight_net_at(point);
        }
    }

    pub fn highlight_net_at(&mut self, point: [f32; 2]) {
        self.pick_net_at(point, true);
    }

    fn pick_net_at(&mut self, point: [f32; 2], toggle: bool) {
        let Some(pcb) = &self.pcb else { return };
        let canvas = &self.canvases[BOARD];
        let slop = (HIT_SLOP_POINTS / canvas.points_per_nm).round() as i32;
        let net = pcb.net_at(&canvas.scene, pcb.board(), world(canvas, point), slop);
        self.set_net(if toggle && net == self.net { None } else { net });
    }

    pub fn travel_to_net(&mut self, code: i32) {
        if !self.board_drawn() {
            return;
        }
        self.set_view(View::Board);
        self.set_net(Some(code));
        let bounds = self.pcb.as_ref().and_then(|pcb| pcb.net_bounds(&self.canvases[BOARD].scene, code));
        if let Some((lo, hi)) = bounds {
            self.go_to(lo, hi, true);
        }
    }

    fn linked_parts(&self) -> impl Iterator<Item = &super::model::ComponentEntry> + Clone {
        let current = self.sheets.as_ref().map(|s| s.current);
        self.doc.components.iter().filter(move |part| {
            let Some(id) = part.footprint_id else { return false };
            match self.ui.view {
                View::Board => current.is_some() && self.selected.contains(&id) && !part.symbols.is_empty(),
                View::Schematic => self.pcb.is_some() && part.symbols.iter().any(|sym| Some(sym.sheet) == current && self.selected.contains(&sym.id)),
                _ => false,
            }
        })
    }

    pub(super) fn counterpart(&self) -> Option<(super::Action, &'static str)> {
        self.linked_parts().next()?;
        Some(if self.ui.view == View::Board {
            (super::Action::SelectOnSchematic, "Show in schematic")
        } else {
            (super::Action::SelectOnPcb, "Show on board")
        })
    }

    pub(super) fn show_counterpart(&mut self, target: View) {
        let (sheet, ids) = if target == View::Schematic {
            let current = self.sheets.as_ref().map(|s| s.current);
            let symbols = self.linked_parts().flat_map(|part| &part.symbols);
            let Some(sheet) = symbols.clone().find(|sym| Some(sym.sheet) == current).or_else(|| symbols.clone().next()).map(|sym| sym.sheet) else { return };
            (Some(sheet), symbols.filter(|sym| sym.sheet == sheet).map(|sym| sym.id).collect::<HashSet<_>>())
        } else {
            (None, self.linked_parts().filter_map(|part| part.footprint_id).collect())
        };
        if ids.is_empty() {
            return;
        }
        self.probe_other = false;
        self.set_view(target);
        if let Some(sheet) = sheet {
            self.go_to_sheet(sheet);
        }
        self.set_selection(ids);
        self.start_cross_flash();
        if let Some((lo, hi)) = self.selection_bounds() {
            self.go_to(lo, hi, false);
        }
    }

    pub fn shown_selection(&self) -> Vec<Kiid> {
        match (self.ui.view, &self.sheets, &self.pcb) {
            (View::Schematic, Some(sheets), _) => sheets.items.iter().map(|i| i.uuid).filter(|id| self.selected.contains(id)).chain(sheets.sub_selected(&self.selected)).collect(),
            (View::Board | View::Board3d, _, Some(pcb)) => pcb.on_board(&self.selected),
            (View::Footprint, _, _) => self.footprint_editor.pcb.as_ref().map(|pcb| pcb.on_board(&self.selected)).unwrap_or_default(),
            (View::Symbol, _, _) => self.symbol_editor.parts.iter().map(|p| p.id).filter(|id| self.selected.contains(id)).collect(),
            _ => Vec::new(),
        }
    }

    pub(super) fn inspected_selection(&self) -> Vec<Kiid> {
        if self.board_awaits_rebuild() && let Some(engine) = &self.engine {
            return self.selection_order.iter().copied().filter(|id| engine.board_item(id).is_some()).collect();
        }
        self.shown_selection()
    }

    pub(super) fn describe_selection(&self) -> Option<Selection> {
        let engine = self.engine.as_ref()?;
        let shown = self.inspected_selection();
        let first = *shown.first()?;
        let (groups, actions) = match (self.ui.view, &self.sheets, &engine.design().schematic, &engine.design().board) {
            (View::Schematic, Some(sheets), Some(schematic), _) => {
                let picked = props::screen_items(sheets.screen(schematic), &shown, &schematic.hierarchy[sheets.current].path);
                let mut groups = props::groups(&picked, shown.len(), None, None);
                let rows = props::sheet_hierarchical_path(&picked, schematic, &engine.design().text_vars, sheets.current).into_iter().chain(props::text_exclusion_row(&picked));
                if let Some(last) = groups.last_mut() {
                    last.props.extend(rows);
                }
                (groups, props::item_actions(&picked))
            }
            (View::Board | View::Board3d, _, _, Some((_, board))) => {
                let is_symbol = |id: &Kiid| self.doc.components.iter().any(|component| component.symbols.iter().any(|symbol| symbol.id == *id));
                let ids: HashSet<Kiid> = if self.selected.len() <= 8 {
                    self.selected.iter().filter(|id| !is_symbol(id)).copied().collect()
                } else {
                    let symbols: HashSet<Kiid> = self.doc.components.iter().flat_map(|component| component.symbols.iter().map(|symbol| symbol.id)).collect();
                    self.selected.iter().filter(|id| !symbols.contains(id)).copied().collect()
                };
                let picked = match self.pcb.as_ref().filter(|pcb| pcb.indexes_board(board)) {
                    Some(pcb) => props::painted_board_items(board, &ids, |id| pcb.painted(id)),
                    None => props::board_items(board, &ids),
                };
                (props::groups(&picked, shown.len(), Some(board), Some(self.display_origin_transforms())), props::item_actions(&picked))
            }
            (View::Footprint, ..) => match self.footprint_editor.board.as_ref() {
                Some(board) => {
                    let picked = props::board_items(board, &self.selected);
                    (props::groups(&picked, shown.len(), Some(board), Some(self.display_origin_transforms())), props::item_actions(&picked))
                }
                None => (Vec::new(), Vec::new()),
            },
            _ => (Vec::new(), Vec::new()),
        };
        if shown.len() > 1 {
            let mut members: Vec<_> = shown.iter().take(if shown.len() > 10 { 3 } else { 10 }).map(|&id| self.selection_member(id).unwrap_or_else(|| SelectionMember {
                id, kind: "Item".into(), reference: id.to_string(), value: String::new(),
            })).collect();
            members.sort_by(|a, b| kelvin_engine::sch::lib_symbol::str_num_cmp(&a.reference, &b.reference).then_with(|| a.id.cmp(&b.id)));
            return Some(Selection {
                remaining: shown.len() - members.len(), members, kind: String::new(), reference: format!("{} objects selected", shown.len()),
                value: String::new(), groups, actions, stand_in: None,
            });
        }
        let SelectionMember { kind, reference, value, .. } = self.selection_member(first)?;
        Some(Selection { members: Vec::new(), remaining: 0, kind, reference, value, groups, actions, stand_in: None })
    }

    fn drawn_value(&self, id: Kiid) -> Option<&str> {
        let (View::Schematic, Some(sheets), Some(schematic)) = (self.ui.view, &self.sheets, &self.engine.as_ref()?.design().schematic) else { return None };
        sheets.screen(schematic).items.iter().find_map(|item| match item {
            SchItem::Symbol(symbol) if symbol.uuid == id => symbol.fields.iter().find(|field| field.id == FieldId::Value).map(|field| field.text.text.as_str()),
            _ => None,
        })
    }

    fn selection_member(&self, first: Kiid) -> Option<SelectionMember> {
        let engine = self.engine.as_ref()?;
        let (kind, label) = match self.ui.view {
            View::Board | View::Board3d | View::Gerber | View::Footprint => tools::description(self, first)?,
            View::Symbol => return None,
            View::Schematic => match self.sheets.as_ref().and_then(|sheets| sheets.subs.iter().find(|sub| sub.id == first)) {
                Some(sub) => (sub.kind.to_owned(), sub.label.clone()),
                None => {
                    let item = engine.query("item", &json!({ "id": first.to_string() })).ok()?;
                    (item["kind"].as_str().unwrap_or_default().to_owned(), item["label"].as_str().unwrap_or_default().to_owned())
                }
            },
        };
        let component = self.doc.components.iter().find(|c| c.footprint_id == Some(first) || c.symbols.iter().any(|r| r.id == first));
        let kind = title_case(&kind);
        let (reference, value) = match component {
            Some(c) => (c.reference.clone(), self.drawn_value(first).unwrap_or(&c.value).to_owned()),
            None => (label, String::new()),
        };
        Some(SelectionMember { id: first, kind, reference, value })
    }

    pub fn selection_bounds(&self) -> Option<(V2, V2)> {
        self.selection_bounds_in(self.ui.view)
    }

    pub(super) fn selection_bounds_in(&self, view: View) -> Option<(V2, V2)> {
        if view == View::Footprint {
            return self.footprint_editor.pcb.as_ref().and_then(|pcb| pcb.bounds(&self.canvases[FOOTPRINT].scene, &self.selected));
        }
        match (view, &self.sheets, &self.pcb) {
            (View::Schematic, Some(sheets), _) => sheets.bounds(&self.canvases[SHEET].scene, &self.selected),
            (View::Board, _, Some(pcb)) => pcb.bounds(&self.canvases[BOARD].scene, &self.selected),
            _ => None,
        }
    }

    pub fn zoom_to_selection(&mut self, animate: bool) {
        match self.selection_bounds() {
            Some((lo, hi)) => self.frame(self.ui.view.canvas(), lo, hi, animate),
            None => self.fit(self.ui.view, animate),
        }
    }

    pub(super) fn size_new_canvas(&mut self) {
        let [_, _, width, height] = super::frame::Frame::of(self, self.ui.window_size).free();
        if let Some(canvas) = self.canvases.get_mut(self.ui.view.canvas()).filter(|canvas| canvas.viewport()[0] <= 0.0) {
            canvas.set_viewport([f64::from(width), f64::from(height)]);
        }
    }

    pub fn go_to_marker(&mut self, [at_x, at_y]: [i64; 2], items: &[String]) {
        let ids: std::collections::HashSet<_> = items.iter().filter_map(|id| kelvin_engine::kiid::Kiid::parse(id)).collect();
        let selected = !ids.is_empty();
        self.set_selection(ids);
        if selected && self.selection_bounds().is_some() {
            self.focus_on_selection();
            return;
        }
        let canvas = &mut self.canvases[self.ui.view.canvas()];
        let scale = canvas.points_per_nm;
        canvas.fitted = false;
        canvas.jump_to(([at_x as f64, at_y as f64], scale));
    }

    pub fn focus_on_selection(&mut self) {
        let Some((lo, hi)) = self.selection_bounds() else { return };
        self.focus_on_location([(f64::from(lo.x) + f64::from(hi.x)) / 2.0, (f64::from(lo.y) + f64::from(hi.y)) / 2.0]);
    }

    pub fn focus_on_location(&mut self, at: [f64; 2]) {
        self.reveal_location(at, 0.1);
    }

    pub(super) fn reveal_finding(&mut self, at: [f64; 2]) {
        self.reveal_location(at, 0.0);
    }

    fn reveal_location(&mut self, [at_x, at_y]: [f64; 2], margin: f64) {
        if self.canvases[self.ui.view.canvas()].pinned() {
            return;
        }
        let [left, top, right, bottom] = self.panel_insets(self.ui.view);
        let dialog = self.dialog_rect();
        let canvas = &mut self.canvases[self.ui.view.canvas()];
        let [width, height] = canvas.viewport();
        let screen = [left, top, width - right, height - bottom];
        let on_screen = canvas.screen_at([at_x, at_y]);
        let shrink = (screen[2] - screen[0]) * margin;
        let mut centre_view = !contains([screen[0] + shrink, screen[1] + shrink, screen[2] - shrink, screen[3] - shrink], on_screen);
        if let Some([x0, y0, x1, y1]) = dialog {
            let grow = (x1 - x0) / 10.0;
            centre_view |= contains([x0 - grow, y0 - grow, x1 + grow, y1 + grow], on_screen);
        }
        if !centre_view {
            return;
        }
        let band = dialog.map(|[_, y0, _, y1]| [screen[0], y0, screen[2], y1]);
        let [free_x, free_y] = unobscured_centre(screen, band.as_slice());
        let scale = canvas.points_per_nm;
        canvas.fitted = false;
        let [off_x, off_y] = canvas.offset_to_world([free_x - width / 2.0, free_y - height / 2.0]);
        canvas.jump_to(([at_x - off_x, at_y - off_y], scale));
    }

    fn dialog_rect(&self) -> Option<[f64; 4]> {
        self.palette.form.as_ref().filter(|f| self.ui.palette_open && f.dialog.is_some() && !super::palette::docked_form(self))?;
        let ([w, h], [window_w, window_h]) = (rune::memo::layout_size("palette")?, rune::memo::layout_size("shell")?);
        let (x, y) = (f64::from(window_w - w) / 2.0, f64::from(window_h * super::palette::DIALOG_TOP));
        Some([x, y, x + f64::from(w), y + f64::from(h)])
    }

    pub(super) fn cross_probing(&self) -> &kelvin_engine::settings::app_settings_params::AppSettingsParams {
        if matches!(self.ui.view, View::Board | View::Board3d) { &self.ui.pcbnew.base.params } else { &self.ui.eeschema.base.params }
    }

    pub fn cross_probe(&mut self, animate: bool) {
        self.start_cross_flash();
        let (center, zoom) = (self.cross_probing().cross_probing_center_on_items, self.cross_probing().cross_probing_zoom_to_fit);
        if !center {
            return;
        }
        if let Some((lo, hi)) = self.selection_bounds() {
            self.probe_with(lo, hi, animate, zoom);
        }
    }

    pub fn probe_to(&mut self, lo: V2, hi: V2, animate: bool) {
        self.probe_with(lo, hi, animate, true);
    }

    fn probe_with(&mut self, lo: V2, hi: V2, animate: bool, zoom: bool) {
        self.probe_in(self.ui.view, lo, hi, animate, zoom);
    }

    pub(super) fn probe_in(&mut self, view: View, lo: V2, hi: V2, animate: bool, zoom: bool) {
        if hi.x <= lo.x || hi.y <= lo.y || self.canvases[view.canvas()].pinned() {
            return;
        }
        let insets = self.panel_insets(view);
        let canvas = &mut self.canvases[view.canvas()];
        let [width, height] = canvas.viewport();
        let screen = [width / canvas.points_per_nm, height / canvas.points_per_nm];
        let editor = if view == View::Board { &probe::BOARD } else { &probe::SCHEMATIC };
        let scale = editor.ratio(lo, hi, screen).filter(|_| zoom).map_or(canvas.points_per_nm, |ratio| canvas.points_per_nm / ratio);
        let target = (canvas.centring(lo, hi, insets, scale), scale);
        canvas.fitted = false;
        if animate { canvas.fly_to(target, motion::SLOW.into()) } else { canvas.jump_to(target) }
    }

    pub fn go_to(&mut self, lo: V2, hi: V2, animate: bool) {
        self.frame_on(lo, hi, GO_TO_SHARE, GO_TO_KEEP, animate);
    }

    pub(super) fn frame_on(&mut self, lo: V2, hi: V2, share: f64, keep: f64, animate: bool) {
        if hi.x < lo.x || hi.y < lo.y || self.canvases[self.ui.view.canvas()].pinned() {
            return;
        }
        let insets = self.panel_insets(self.ui.view);
        let context = if self.ui.view == View::Schematic { GO_TO_CONTEXT_NM / super::SCH_IU_NM } else { GO_TO_CONTEXT_NM };
        let canvas = &mut self.canvases[self.ui.view.canvas()];
        let [width, height] = canvas.viewport();
        let [free_x, free_y] = [(width - insets[0] - insets[2]).max(1.0), (height - insets[1] - insets[3]).max(1.0)];
        let [width, height] = [f64::from((hi.x - lo.x).max(1)), f64::from((hi.y - lo.y).max(1))];
        let framed = (free_x / (share * width)).min(free_y / (share * height));
        let target = framed.min(free_x.min(free_y) / f64::from(context));
        let now = canvas.points_per_nm;
        let scale = if now <= target && now >= target / keep { now } else { target };
        let target = (canvas.centring(lo, hi, insets, scale), scale);
        canvas.fitted = false;
        if animate { canvas.fly_to(target, motion::SLOW.into()) } else { canvas.jump_to(target) }
    }

    pub(super) fn panel_insets(&self, _view: View) -> Insets {
        let [left, fit_top, right, fit_bottom] = fit_margins();
        let top = f64::from(fit_top.max(super::agentbar::covered_above(self)));
        let bottom = f64::from(fit_bottom.max(super::agentbar::covered_below(self) + super::frame::PALETTE_BOTTOM));
        [f64::from(left), top, f64::from(right).max(self.follow_room()), bottom]
    }

    pub fn view_extent(&self, view: View) -> Option<(V2, V2)> {
        match (view, &self.sheets, &self.pcb) {
            (View::Schematic, Some(sheets), _) => Some((V2::ZERO, sheets.page_size)),
            (View::Board, _, Some(pcb)) => Some(pcb.extent),
            (View::Gerber, _, _) => self.gerber_fit_extent(),
            (View::Footprint, _, _) => {
                let pcb = self.footprint_editor.pcb.as_ref()?;
                let single = self.footprint_editor.board.as_ref().is_some_and(|b| b.footprints.len() == 1);
                if single { pcb.footprint_box(0, true).or(Some(pcb.extent)) } else { Some(pcb.extent) }
            }
            (View::Symbol, _, _) => self.symbol_editor.extent,
            _ => None,
        }
    }

    fn gerber_fit_extent(&self) -> Option<(V2, V2)> {
        let (lo, hi) = self.gerber_bounds()?;
        if !self.gerbview.page_sheet {
            return Some((lo, hi));
        }
        let page = PageInfo::standard(self.gerbview.page_size, false);
        let iu = |mils: f64| (mils * IU_PER_MM * 0.0254).round() as i32;
        let (x0, y0) = (lo.x.max(0), lo.y.max(0));
        let (x1, y1) = (hi.x.min(iu(page.width_mils)), hi.y.min(iu(page.height_mils)));
        if x0 < x1 && y0 < y1 { Some((V2::new(x0, y0), V2::new(x1, y1))) } else { Some((lo, hi)) }
    }

    pub fn fit(&mut self, view: View, animate: bool) {
        let document = self.pcb.as_ref().filter(|_| view == View::Board).map(|pcb| pcb.zoom_to_fit_extent());
        let Some(extent) = document.or_else(|| self.view_extent(view)) else { return };
        self.frame(view.canvas(), extent.0, extent.1, animate);
        self.canvases[view.canvas()].fitted = true;
    }

    pub fn objects_extent(&self) -> Option<(V2, V2)> {
        let sheets = self.sheets.as_ref().filter(|_| self.ui.view == View::Schematic)?;
        sheets.bounds(&self.canvases[SHEET].scene, &sheets.items.iter().map(|i| i.uuid).collect())
    }

    pub fn zoom_to_objects(&mut self, animate: bool) {
        match self.objects_extent() {
            Some((lo, hi)) => self.frame(SHEET, lo, hi, animate),
            None => self.fit(self.ui.view, animate),
        }
    }

    pub fn zoom_to_area(&mut self, lo: V2, hi: V2) {
        self.frame(self.ui.view.canvas(), lo, hi, true);
    }

    pub fn zoom_to_screen_rect(&mut self, from: [f32; 2], to: [f32; 2]) {
        let insets = self.panel_insets(self.ui.view);
        let canvas = &mut self.canvases[self.ui.view.canvas()];
        if canvas.pinned() {
            return;
        }
        let [width, height] = canvas.viewport();
        let free = [(width - insets[0] - insets[2]).max(1.0), (height - insets[1] - insets[3]).max(1.0)];
        let drawn = [f64::from((to[0] - from[0]).abs()).max(1.0), f64::from((to[1] - from[1]).abs()).max(1.0)];
        let [x, y] = canvas.world_at([f64::from(from[0] + to[0]) / 2.0, f64::from(from[1] + to[1]) / 2.0]);
        let scale = canvas.points_per_nm * (free[0] / drawn[0]).min(free[1] / drawn[1]);
        let middle = V2::new(x.round() as i32, y.round() as i32);
        let target = (canvas.centring(middle, middle, insets, scale), scale);
        canvas.fitted = false;
        canvas.fly_to(target, motion::SLOW.into());
    }

    fn frame(&mut self, index: usize, lo: V2, hi: V2, animate: bool) {
        if self.canvases[index].pinned() {
            return;
        }
        let insets = self.panel_insets([View::Board, View::Schematic, View::Gerber, View::Footprint, View::Symbol][index]);
        let canvas = &mut self.canvases[index];
        canvas.fitted = false;
        if animate && canvas.viewport()[0] > 0.0 {
            let target = canvas.framing(lo, hi, insets);
            canvas.fly_to(target, motion::SLOW.into());
        } else {
            canvas.fit(lo, hi, insets);
        }
    }
}

pub(super) fn auto_pan_wanted(s: &State) -> bool {
    s.ui.common.input_auto_pan && s.ui.focused && tools::gesture_active(s)
}

pub(super) fn step_auto_pan(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    if !auto_pan_wanted(s) {
        s.ui.pan_pointer = None;
        s.canvases.iter_mut().for_each(|canvas| canvas.set_auto_pan([0.0; 2], 0));
    }
    let mut panned = false;
    for canvas in &mut s.canvases {
        panned |= canvas.auto_pan_step(now);
    }
    if !panned {
        return false;
    }
    if let Some(point) = s.ui.pan_pointer {
        tools::follow_pan(s, point, tx);
    }
    tx.wake_after(std::time::Duration::ZERO);
    true
}

pub(super) fn auto_pan(s: &mut State, index: usize, point: [f32; 2]) {
    let panning = auto_pan_wanted(s);
    let acceleration = s.ui.common.input_auto_pan_acceleration;
    let canvas = &mut s.canvases[index];
    let direction = if panning { canvas::auto_pan_vector(point.map(f64::from), canvas.viewport()) } else { [0.0; 2] };
    canvas.set_auto_pan(direction, acceleration);
    s.ui.pan_pointer = panning.then_some(point);
}

pub(super) fn hold_at_edge(s: &mut State, index: usize) -> bool {
    let Some(last) = s.ui.pan_pointer.filter(|_| auto_pan_wanted(s)) else { return false };
    let Some(edge) = canvas::edge_hold(last.map(f64::from), s.canvases[index].viewport()) else { return false };
    auto_pan(s, index, edge.map(|v| v as f32));
    true
}

pub(super) fn window_focus(s: &mut State, focused: bool, _: &mut Tx) {
    s.ui.focused = focused;
    if !focused {
        s.palette.alt_down = None;
        s.palette.menu.take_if(|menu| menu.anchor == Some(super::palette::menubar::BUTTON));
        s.ui.pan_pointer = None;
        s.canvases.iter_mut().for_each(Canvas::cancel_navigation);
        tools::touched(s, canvas::Touch::PanEnd);
    }
}

pub(super) fn beside_dialog(s: &mut State, x: f32, y: f32, tx: &mut Tx, apply: impl FnOnce(&mut Canvas, f32, f32)) -> bool {
    let index = match s.ui.view {
        View::Board if s.board_drawn() => BOARD,
        View::Schematic if s.sheets.is_some() => SHEET,
        _ => return false,
    };
    let [left, top, width, height] = Frame::of(s, s.ui.window_size).focus_rect(s);
    let (x, y) = (x - left, y - top);
    if s.palette.form.is_none() || !(0.0..width).contains(&x) || !(0.0..height).contains(&y) { return false; }
    apply(&mut s.canvases[index], x, y);
    if !tools::touched(s, canvas::Touch::Zoom) { tx.live_only(); }
    true
}

pub(super) fn scroll(s: &State) -> canvas::Scroll {
    let common = &s.ui.common;
    canvas::Scroll {
        zoom: canvas::ZoomController::from_settings(common.input_zoom_speed_auto, common.input_zoom_acceleration, common.input_zoom_speed),
        zoom_speed: f64::from(common.input_zoom_speed),
        middle_drag: canvas::DragAction::from_setting(common.input_mouse_middle),
        right_drag: canvas::DragAction::from_setting(common.input_mouse_right),
        zoom_modifier: common.input_scroll_modifier_zoom,
        pan_horizontal_modifier: common.input_scroll_modifier_pan_h,
        reverse_zoom: common.input_reverse_scroll_zoom,
        reverse_pan_horizontal: common.input_reverse_scroll_pan_h,
        horizontal_pan: common.input_horizontal_pan,
        touchpad_pans: s.ui.habits.two_finger_pans,
        steady: s.ui.habits.steady_zoom.then(|| if common.input_zoom_speed_auto { 1.0 } else { f64::from(common.input_zoom_speed) / canvas::NEUTRAL_ZOOM_SPEED }),
    }
}

pub(super) fn menu_on_press(s: &State) -> bool {
    canvas::DragAction::from_setting(s.ui.common.input_mouse_right) == canvas::DragAction::Nothing
}

pub(crate) fn slot(s: &State, index: usize) -> El {
    slot_with_cursor(index, tools::cursor_shape(s))
}

fn primary_for(index: usize) -> fn(&mut State, &rune::Drag, &mut Tx) {
    match index {
        BOARD => super::workspace::split::primary_at::<BOARD>,
        SHEET => super::workspace::split::primary_at::<SHEET>,
        _ => tools::primary,
    }
}

fn slot_with_cursor(index: usize, cursor: Cursor) -> El {
    canvas::slot_scrolling(index, canvases, primary_for(index), scroll, tools::touched)
        .key(format!("canvas{index}"))
        .on_smart_magnify(move |s: &mut State, _, _, _| {
            let view = [View::Board, View::Schematic, View::Gerber, View::Footprint, View::Symbol][index];
            super::workspace::split::focus(s, view);
            if s.ui.view != view {
                return false;
            }
            s.zoom_to_objects(false);
            true
        })
        .label("Canvas")
        .focusable(true)
        .tab_index(5)
        .on_key(|s: &mut State, ev: &rune::KeyEvent, tx: &mut Tx| super::on_key(s, ev, tx) || !matches!(ev.key, rune::Key::Tab | rune::Key::Function(6)))
        .cursor(cursor)
        .transition(motion::at_once())
        .on_pointer_move_local(move |s: &mut State, e: PointerEvent, tx: &mut Tx| {
            if let Some(last) = s.ui.pointer.filter(|_| canvas::modifier_held(s.ui.common.input_motion_pan_modifier, &tx.mods())) {
                canvases(s)[index].pan_by(f64::from(e.x - last[0]), f64::from(e.y - last[1]));
            }
            if !super::workspace::split::takes_pointer(s, index) {
                tx.live_only();
                return;
            }
            let window = e.window();
            let at = if !s.bots.shown && s.tools.active.is_none() && s.tools.select.at_rest() && matches!(s.ui.view, View::Board | View::Schematic) {
                let [x, y, ..] = super::frame::Frame::of(s, s.ui.window_size).focus_rect(s);
                [window.x - x, window.y - y]
            } else {
                [e.x, e.y]
            };
            auto_pan(s, index, at);
            s.ui.pointer_window = Some([window.x, window.y]);
            tools::moved(s, at, tx)
        })
        .on_secondary_press_local(move |s: &mut State, e: PointerEvent, tx: &mut Tx| super::workspace::split::secondary_at(s, index, e, tx))
        .on_hover_change(move |s: &mut State, inside, tx| {
            if !inside {
                let changed = tools::hover::clear(s);
                s.ui.pointer = None;
                s.ui.pointer_window = None;
                if !hold_at_edge(s, index) {
                    s.canvases[index].set_auto_pan([0.0; 2], 0);
                    s.ui.pan_pointer = None;
                }
                if changed { return; }
            }
            tx.live_only();
        })
}

const GO_TO_CONTEXT_NM: i32 = 10_000_000;
pub(super) const GO_TO_SHARE: f64 = 3.0;
pub(super) const GO_TO_KEEP: f64 = 2.0;

pub(super) fn notice(s: &State, key: &str, title: String, detail: String, busy: bool) -> El {
    let c = &s.theme.c;
    let title = text(title).font(ty::BODY_STRONG).color(c.ink);
    let title = if busy { title.role("status") } else { title };
    col().key(key)
        .max_w(440.0)
        .gap(6.0)
        .items_center()
        .transition(motion::fade(motion::MODERATE, motion::FAST_EXIT))
        .child(title)
        .child(text(detail).font(ty::LABEL).color(c.ink_muted).wrap().align(Align::Center))
}

fn contains([x0, y0, x1, y1]: [f64; 4], [x, y]: [f64; 2]) -> bool {
    (x0..=x1).contains(&x) && (y0..=y1).contains(&y)
}

fn poly_rect([x0, y0, x1, y1]: [f64; 4]) -> ShapePolySet {
    let mut set = ShapePolySet::new();
    set.new_outline();
    for (x, y) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
        set.append(V2::new(x as i32, y as i32), -1, -1);
    }
    set.outline_mut(0).set_closed(true);
    set
}

pub(super) fn unobscured_centre(screen: [f64; 4], obscuring: &[[f64; 4]]) -> [f64; 2] {
    let mut centre = [(screen[0] + screen[2]) / 2.0, (screen[1] + screen[3]) / 2.0];
    if obscuring.is_empty() {
        return centre;
    }
    let mut free = poly_rect(screen);
    for rect in obscuring {
        free.boolean_subtract(&poly_rect(*rect));
    }
    let bbox = free.bbox(0);
    let step = ((bbox.width().min(bbox.height()) / 10) as i32).max(20);
    while !free.is_empty() {
        let middle = free.bbox(0).centre();
        centre = [f64::from(middle.x), f64::from(middle.y)];
        free.deflate(step, CornerStrategy::AllowAcuteCorners, ARC_LOW_DEF);
    }
    centre
}

fn marquee(s: &State, rect: [f32; 4]) -> El {
    let c = &s.theme.c;
    let touching = rect[2] < rect[0];
    let (x, y) = (rect[0].min(rect[2]), rect[1].min(rect[3]));
    el().key("marquee")
        .pin(Some(x), Some(y), None, None)
        .size((rect[2] - rect[0]).abs(), (rect[3] - rect[1]).abs())
        .radius(radius::INSET / 2.0)
        .fill(c.accent.alpha(if touching { 0.04 } else { 0.08 }))
        .border(1.0, c.accent.alpha(if touching { 0.5 } else { 0.9 }))
}

fn slow_opening(s: &State, path: &std::path::Path, elapsed: f64) -> El {
    let c = &s.theme.c;
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    col().key("open-slow")
        .items_center()
        .gap(space::BUTTON_GAP)
        .px(space::DIALOG_PAD)
        .py(space::EDGE)
        .radius(radius::PANEL)
        .fill(c.ground)
        .role("status")
        .child(text(format!("Opening {stem}\u{2026}")).font(ty::BODY_STRONG).color(c.ink).max_lines(2).align(Align::Center))
        .child(text(crate::receipt::format_ms((elapsed * 1000.0).round() as u64)).font(ty::FIGURE).color(c.ink))
        .children((elapsed >= 10.0).then(|| {
            super::chrome::button(&s.theme.kit, "open-cancel", "Cancel", super::chrome::Weight::Secondary)
                .label("Cancel opening")
                .on_press(crate::receipt::cancel_open)
        }))
}

pub(super) fn slow_scene(s: &mut State, seconds: f64) {
    s.switch_project(None);
    s.manager.files = None;
    s.manager.shown = false;
    let (_, result) = std::sync::mpsc::channel();
    s.opening = Opening::Loading { path: "sensor-hub.kicad_pro".into(), result, gpu: None, picture: Default::default(), clock: super::open::Clock::Staged(seconds) };
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

pub fn view(s: &State, frame: &Frame, scale: f32) -> El {
    let [free_x, free_y, free_w, free_h] = frame.free();
    let fits = |shown: &super::first_picture::Shown| shown.fits([free_w, free_h], scale, s.adapter);
    let area = el()
        .key("canvas")
        .instant_changes()
        .pin(Some(free_x), Some(free_y), Some(frame.inspector), Some(frame.dock + frame.rail))
        .fill(s.theme.c.ground)
        .clip_rounded(0.0);
    let revealing = super::tour::reveal_stage(s, frame, scale);
    let content = match (&s.opening, s.ui.view) {
        (Opening::Ready, View::Board | View::Schematic) if revealing.is_some() => revealing.expect("checked in the guard"),
        (_, View::Gerber) => gerbview::stage(s),
        (Opening::Ready, View::Board | View::Schematic | View::Board3d) if super::workspace::split::active(s) => super::workspace::split::view(s, frame),
        (Opening::Ready, View::Board3d) => viewer3d::stage(s),
        (Opening::Ready, View::Footprint) => footprint_editor::stage(s),
        (Opening::Ready, View::Symbol) => symbol_editor::stage(s),
        (Opening::Ready, View::Schematic) if s.sheets.is_some() => slot(s, SHEET).secondary_on_down(menu_on_press(s)),
        (Opening::Ready, View::Schematic) => notice(s, "notice", "This project has no schematic".into(), "Switch to Board at the top.".into(), false),
        (Opening::Ready, View::Board) if s.board_drawn() => slot(s, BOARD).secondary_on_down(menu_on_press(s)),
        (Opening::Ready, View::Board) => notice(s, "notice", "This project has no board".into(), "Switch to Schematic at the top.".into(), false),
        (Opening::Loading { path, picture, clock, .. }, view) => {
            let elapsed = clock.elapsed(s.ui.now);
            let [x, y, width, height] = frame.board_slot(s);
            let cached = picture.shown.as_ref().filter(|shown| view == View::Board && shown.fits([width, height], scale, s.adapter));
            let status = || slow_opening(s, path, elapsed).max_w(free_w - space::DIALOG_PAD * 2.0);
            match cached {
                Some(shown) => el().w_full().h_full()
                    .child(shown.view().pin(Some(x - free_x), Some(y - free_y), None, None))
                    .children((elapsed >= 1.0).then(|| col().pin(Some(0.0), None, Some(0.0), Some(space::EDGE)).items_center().child(status()))),
                None if elapsed >= 1.0 => status(),
                None => notice(s, "notice", format!("Opening {}", file_name(path)), "The schematic and board load in the background.".into(), true),
            }
        }
        (Opening::Failed { path, message }, _) => notice(s, "notice", format!("{} did not open", file_name(path)), message.clone(), false),
        (Opening::Empty, _) => notice(s, "notice", "No project is open".into(), s.keymap.caps(super::keymap::Action::OpenProject).first().map_or_else(|| "Open one from the menu.".to_owned(), |open| format!("Open one with {open}.")), false),
    };
    let centered = !matches!((&s.opening, s.ui.view), (_, View::Gerber) | (Opening::Ready, View::Board3d | View::Footprint | View::Symbol)) && (!matches!(&s.opening, Opening::Ready) || !matches!((s.ui.view, s.sheets.is_some(), s.board_drawn()), (View::Schematic, true, _) | (View::Board, _, true)));
    let area = if centered { area.center().child(content) } else { area.child(content) };
    let cover = s.cover_picture.as_ref().filter(|_| matches!((&s.opening, s.ui.view), (Opening::Ready, View::Board)));
    let area = area.children(cover.map(|(shown, _)| el().key("cover-picture").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).center().inert().transition(motion::at_once()).children(fits(shown).then(|| shown.view()))));
    let canvas_shown = match (&s.opening, s.ui.view) {
        (_, View::Gerber) => s.gerbview.loaded() > 0,
        (Opening::Ready, View::Board3d | View::Footprint | View::Symbol) => true,
        (Opening::Ready, View::Schematic) => s.sheets.is_some(),
        (Opening::Ready, View::Board) => s.board_drawn(),
        _ => false,
    };
    if super::workspace::split::active(s) {
        return area;
    }
    area.children(canvas_overlays(s, canvas_shown))
}

pub(super) fn empty_scene(s: &mut State, schematic: bool) {
    use kelvin_engine::project::{create, env_vars::Environment};

    let folder = std::env::temp_dir().join(format!("kelvin-empty-{}", std::process::id()));
    let project = folder.join("New board.kicad_pro");
    create::create_new_project(&project, schematic, &Environment::new()).expect("empty project");
    if !schematic {
        std::fs::write(project.with_extension("kicad_pcb"), create::stub_board()).expect("empty board");
    }
    s.install(super::open::open(&project, s.look(), None).expect("open the empty project"));
    s.manager.shown = false;
    s.set_view(View::Board);
}

fn empty_board(s: &State) -> Option<El> {
    use super::chrome::{Weight, button_caps};
    use super::keymap::Action::UpdatePcbFromSchematic;

    if s.ui.view != View::Board || !matches!(s.opening, Opening::Ready) || s.tools.active.is_some() || s.first_run.is_some() {
        return None;
    }
    let board = s.board()?;
    if !board.footprints.is_empty() || !board.tracks.is_empty() || !board.drawings.is_empty() || !board.zones.is_empty() || !board.points.is_empty() {
        return None;
    }
    let content = if s.sheets.is_some() {
        let update = button_caps(&s.theme.kit, &s.theme.c, "empty-update", "Update PCB from Schematic", s.keymap.caps(UpdatePcbFromSchematic), Weight::Secondary)
            .on_press(|s: &mut State| s.run(UpdatePcbFromSchematic));
        notice(s, "empty-board", "This board has no footprints yet.".into(), "Update PCB from Schematic adds the parts of your schematic.".into(), false).child(update.mt(crate::theme::step::S1H))
    } else {
        notice(s, "empty-board", "This board is empty.".into(), String::new(), false)
    };
    Some(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).center().child(content))
}

pub(super) fn canvas_overlays(s: &State, canvas_shown: bool) -> Vec<El> {
    let mut out: Vec<El> = tools::grid(s).into_iter().filter(|_| !s.tour_revealing()).collect();
    if canvas_shown {
        out.extend(super::plan::overlay(s));
        out.extend(empty_board(s));
    }
    out.extend(tools::cursor(s).filter(|_| canvas_shown));
    out.extend(s.ui.marquee.map(|m| marquee(s, m)));
    if let Some((at, started)) = s.ui.ring {
        let t = ((s.ui.now - started) / f64::from(motion::RING_SECS)) as f32;
        if t < 1.0 {
            out.push(super::chrome::ring(&s.theme.c, at, t.clamp(0.0, 1.0)));
        }
    }
    out.extend(crate::embed::rings(s));
    out.extend(crate::embed::agents_marks(s));
    out.extend(crate::embed::both_versions(s));
    out.extend(crate::embed::collision_bar(s));
    out.extend(tools::overlay(s));
    out.extend(s.tour_slip_ring());
    out.extend(super::checks::measurement_tag(s));
    out.extend(super::xray::overlay(s));
    out.extend(super::versions::overlay(s));
    out.extend(super::crosstalk::overlay(s));
    out.extend(super::find_bar::match_ring(s));
    out.extend(super::history::outline(s).filter(|_| canvas_shown));
    out.extend(super::autoplace::overlay(s));
    out.extend(super::plugins::overlay(s));
    out
}

