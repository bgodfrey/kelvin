use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::sync::mpsc::{Receiver, channel};
use std::thread::JoinHandle;
use std::time::Instant;

use kelvin_app::canvas::fit_scale;
use kelvin_engine::core::{DocId, Engine, PickGeometry};
use kelvin_engine::geom::V2;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::board_bbox::document_extents;
use kelvin_engine::pcb::connectivity::algo::ReadOnly;
use kelvin_engine::pcb::connectivity::{ConnectivityData, UnconnectedEdge};
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::footprint_bbox::BoardVisibility;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::item_bbox::footprint_bbox;
use kelvin_engine::pcb::layer::{B_CU, F_CU, Lset, PcbLayerId};
use kelvin_engine::pcb::text::FieldId;
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::project::drawing_sheet::DrawingSheet;
use kelvin_engine::project::read_drawing_sheet;
use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::settings::layer_ids::{LAYER_DRC_ERROR, LAYER_DRC_EXCLUSION, LAYER_DRC_SHAPES, LAYER_DRC_WARNING, LAYER_MARKER_SHADOWS, LAYER_PCB_BACKGROUND, LAYER_RATSNEST};
use kelvin_render::pcb::paint::board_outline_loops;
use kelvin_render::pcb::{BoardScene, DisplayOptions, HighContrastMode, Inputs, ItemClass, ItemId, Opacities, Paint, Palette, ViewOptions, Visibility, board_item_iter, flash_reads_connectivity, footprint_items};
use kelvin_render::{Emphasis, Handle, LayerId, LayerStyle, Scene, Shape, Stager, fit_margin_px};
use rune::Waker;

use super::POINTS_PER_INCH;
use super::layers_panel::colors::Theme;
use super::model::{LayerRow, Severity};
use super::ratsnest::{self, Edge, Local, NetColorMode, Rules};
use super::sheets::{box_of, join};
use super::tools::engine_item;

mod facts;
pub use facts::Facts;
mod jobs;
mod tables;

pub use jobs::*;
pub use tables::*;

const MARKER_ZOOM_STEP: f64 = 0.05;
pub(super) const MARKER_SHAPE: [(i32, i32); 9] = [(0, 0), (8, 1), (4, 3), (13, 8), (9, 9), (8, 13), (3, 4), (1, 8), (0, 0)];
const MARKER_SCALE_NM: f64 = 162_500.0;
const MARKER_LAYERS: [i32; 3] = [LAYER_MARKER_SHADOWS, LAYER_DRC_WARNING, LAYER_DRC_ERROR];

#[derive(Clone)]
pub struct Pcb {
    builder: BoardScene,
    inputs: Inputs,
    highlighted: Vec<(ItemId, Emphasis)>,
    preview_net: Option<i32>,
    kept: Vec<ItemId>,
    pub dim_to: f32,
    hidden: Vec<ItemId>,
    ratsnest: LayerId,
    ratsnest_shapes: Vec<(Handle, LayerId)>,
    net_color_mode: NetColorMode,
    net_colors: HashMap<i32, [f32; 4]>,
    colored: Vec<(LayerId, [f32; 4])>,
    hidden_nets: HashSet<i32>,
    lit_nets: HashSet<i32>,
    blocked: HashSet<Kiid>,
    pub ratsnest_trim: Vec<(V2, i64)>,
    pub(super) edges: Vec<Edge>,
    rules: Rules,
    local: Local,
    marker_layers: [LayerId; 5],
    markers: Vec<(V2, Severity)>,
    marker_shapes: Vec<Handle>,
    path: Option<((V2, V2), Severity)>,
    path_shapes: Vec<Handle>,
    marker_zoom: f64,
    pub extent: (V2, V2),
    pub facts: Facts,
    tables: Tables,
    fill_stopped: Arc<AtomicBool>,
    pub(super) carried: Vec<super::tools::route::Carried>,
    snapshot: Arc<Board>,
    carried_to: Option<Arc<Board>>,
    fill_waits: bool,
}

impl Pcb {
    pub fn carry(&mut self, board: &Arc<Board>, ids: &[Kiid], scene: &mut Scene) -> Option<Carry> {
        self.preview_net(scene, None);
        let old = &*self.snapshot;
        if ids.is_empty() || !same_lists(old, board) {
            return None;
        }
        let mut footprints = Vec::new();
        for id in ids {
            if let Some(f) = board.footprints.iter().position(|footprint| footprint.uuid == *id) {
                same_footprint_parts(&old.footprints[f], &board.footprints[f]).then(|| footprints.push(f))?;
            } else if let Some(d) = board.drawings.iter().position(|drawing| drawing.uuid() == *id) {
                let kept = old.drawings[d].uuid() == *id && !matches!(board.drawings[d], Drawing::Table(_)) && std::mem::discriminant(&old.drawings[d]) == std::mem::discriminant(&board.drawings[d]);
                kept.then_some(())?;
            } else if let Some(z) = board.zones.iter().position(|zone| zone.uuid == *id) {
                (old.zones[z].uuid == *id && old.zones[z].net == board.zones[z].net).then_some(())?;
            } else if let Some(t) = board.tracks.iter().position(|track| track.uuid() == *id) {
                (old.tracks[t].uuid() == *id).then_some(())?;
            } else {
                return None;
            }
        }
        let renetted: Vec<(ItemId, Option<i32>, Option<i32>)> =
            ids.iter().flat_map(|id| self.painted(id)).map(|&item| (item, net_of(old, item), net_of(board, item))).filter(|(_, was, now)| was != now).collect();
        self.repaint(scene, board, ids);
        let shown_board = self.board().clone();
        let tables = self.tables.get_mut();
        if !renetted.is_empty() {
            let nets = Arc::make_mut(&mut tables.nets);
            for (item, was, now) in renetted {
                if let Some(code) = was
                    && let Some(listed) = nets.get_mut(&code)
                {
                    listed.retain(|&other| other != item);
                    if listed.is_empty() {
                        nets.remove(&code);
                    }
                }
                if let Some(code) = now { nets.entry(code).or_default().push(item); }
            }
        }
        for f in footprints {
            tables.footprint_boxes[f] = (footprint_bbox(board, &board.footprints[f], false), footprint_bbox(board, &board.footprints[f], true));
        }
        let shown_geometry = std::mem::replace(&mut tables.geometry, Arc::new(PickGeometry::new(board)));
        tables.geometry = Arc::new(PickGeometry::carried(shown_geometry, &shown_board, board));
        let carried = tables.clone();
        self.carried_to = Some(board.clone());
        Some(Carry::Picks { picks: carried, shown: self.shown(scene, ids) })
    }

    pub fn hand_over(&mut self, scene: &mut Scene, board: &Board, ids: &[Kiid]) -> Carry {
        self.preview_net(scene, None);
        self.hide_removed(scene, board);
        let added = added_items(&self.snapshot, board);
        let mut early = Vec::new();
        if !added.is_empty() {
            self.with(scene, |b, inputs| early = b.show_items(board, inputs, &added));
        }
        let mut shown = self.shown(scene, ids);
        shown.drawn.extend(early);
        Carry::Shown { geometry: self.tables.get().geometry.clone(), shown }
    }

    fn shown(&self, scene: &Scene, ids: &[Kiid]) -> Shown {
        let mut builder = self.builder.clone();
        builder.scene = scene.clone();
        let drawn = self.ratsnest_shapes.iter().map(|&(h, _)| h).chain(self.marker_shapes.iter().copied()).chain(self.path_shapes.iter().copied()).collect();
        Shown { builder, inputs: self.inputs.clone(), board: self.snapshot.clone(), changed: ids.to_vec(), ratsnest: self.ratsnest, marker_layers: self.marker_layers, colored: self.colored.clone(), drawn }
    }

    fn repaint(&mut self, scene: &mut Scene, board: &Board, ids: &[Kiid]) {
        let items: Vec<ItemId> = ids.iter().flat_map(|id| self.painted(id)).copied().filter(|item| !matches!(item, ItemId::Zone(_) | ItemId::FpZone(..))).collect();
        self.with(scene, |b, inputs| b.update_items(board, inputs, &items));
    }

    pub fn new(snapshot: &Arc<Board>, view: ViewOptions, viewport: [f64; 2]) -> (Pcb, Scene) {
        let (mut pcb, scene) = Pcb::opened(snapshot, view, viewport);
        pcb.start_pick_fill();
        (pcb, scene)
    }

    pub fn opened(snapshot: &Arc<Board>, view: ViewOptions, viewport: [f64; 2]) -> (Pcb, Scene) {
        Pcb::built(snapshot, view, viewport, None, false)
    }

    pub fn rebuilt(snapshot: &Arc<Board>, view: ViewOptions, viewport: [f64; 2], carry: Option<Carry>) -> (Pcb, Scene) {
        let (mut pcb, scene) = Pcb::built(snapshot, view, viewport, carry, true);
        pcb.start_pick_fill();
        (pcb, scene)
    }

    pub fn start_pick_fill(&mut self) {
        if std::mem::take(&mut self.fill_waits) && !self.fill_stopped.load(Ordering::Relaxed) {
            spawn_pick_fill(self.board(), &self.tables, self.fill_stopped.clone());
        }
    }

    fn built(snapshot: &Arc<Board>, view: ViewOptions, viewport: [f64; 2], carry: Option<Carry>, indexed: bool) -> (Pcb, Scene) {
        let board: &Board = snapshot;
        kelvin_engine::trace::mark("Pcb::built: start");
        let outline = outline_box(board);
        let facts = Facts::of(board, outline);
        let zoom = outline.map_or(1e-5, |(lo, hi)| fit_scale(lo, hi, viewport, fit_margin_px(viewport)));
        let outline = outline.map(|(lo, hi)| if view.flipped { (V2::new(-hi.x, lo.y), V2::new(-lo.x, hi.y)) } else { (lo, hi) });
        let fresh = snapshot.clone();
        let (tables, shown) = match carry {
            None => (Tables::Coming(Coming::spawn(move || Carried::fresh(&fresh, Arc::new(PickGeometry::new(&fresh))))), None),
            Some(Carry::Picks { picks, shown }) => (Tables::Ready(picks), Some((shown, true))),
            Some(Carry::Shown { geometry, shown }) => {
                let old = shown.board.clone();
                (Tables::Coming(Coming::spawn(move || Carried::fresh(&fresh, Arc::new(PickGeometry::carried(geometry, &old, &fresh))))), Some((shown, false)))
            }
        };
        let (mut builder, inputs, kept) = match shown.and_then(|(shown, in_place)| shown.patched(board, view.clone(), zoom, in_place)) {
            Some((builder, inputs, layers)) => (builder, inputs, Some(layers)),
            None => (BoardScene::build(board, &Inputs::default(), view, zoom), Inputs::default(), None),
        };
        kelvin_engine::trace::mark("Pcb::built: board scene built");
        let extent = outline.or(builder.bounds()).unwrap_or((V2::ZERO, V2::ZERO));
        let mut scene = std::mem::replace(&mut builder.scene, Scene::new([0.0; 3]));
        let restyle = kept.is_some();
        let (ratsnest, marker_layers, colored) = kept.unwrap_or_else(|| {
            let (ratsnest, marker_layers) = add_view_layers(&builder, &mut scene);
            (ratsnest, marker_layers, Vec::new())
        });
        kelvin_engine::trace::mark("Pcb::built: view layers added");
        if indexed {
            scene.build_hit_index();
        }
        let fill_stopped = Arc::new(AtomicBool::new(false));
        let pcb = Pcb {
            builder,
            inputs,
            highlighted: Vec::new(),
            preview_net: None,
            kept: Vec::new(),
            dim_to: 0.30,
            hidden: Vec::new(),
            ratsnest,
            ratsnest_shapes: Vec::new(),
            net_color_mode: NetColorMode::default(),
            net_colors: HashMap::new(),
            colored,
            hidden_nets: HashSet::new(),
            lit_nets: HashSet::new(),
            blocked: HashSet::new(),
            ratsnest_trim: Vec::new(),
            edges: Vec::new(),
            rules: Rules { global: true, ..Rules::default() },
            local: Local::new(true),
            marker_layers,
            markers: Vec::new(),
            marker_shapes: Vec::new(),
            path: None,
            path_shapes: Vec::new(),
            marker_zoom: zoom,
            extent,
            facts,
            tables,
            fill_stopped,
            carried: Vec::new(),
            snapshot: snapshot.clone(),
            carried_to: None,
            fill_waits: true,
        };
        if restyle {
            pcb.style_view_layers(&mut scene);
        }
        kelvin_engine::trace::mark("Pcb::built: done");
        (pcb, scene)
    }

    pub fn mark(&mut self, scene: &mut Scene, markers: Vec<(V2, Severity)>) {
        self.markers = markers;
        self.draw_markers(scene);
    }

    fn draw_markers(&mut self, scene: &mut Scene) {
        for handle in self.marker_shapes.drain(..) {
            scene.remove(handle);
        }
        self.marker_zoom = self.builder.pixels_per_nm();
        let zoom = self.marker_zoom * 25.4e6 / POINTS_PER_INCH;
        let scale = (MARKER_SCALE_NM / zoom.sqrt()) as i32;
        let [shadow, warning, error, ..] = self.marker_layers;
        let side = self.side();
        let visibility = &self.builder.view().visibility;
        for &(at, severity) in &self.markers {
            let (color_layer, fill) = match severity {
                Severity::Error => (LAYER_DRC_ERROR, Some(error)),
                Severity::Warning => (LAYER_DRC_WARNING, Some(warning)),
                Severity::Exclusion => (LAYER_DRC_EXCLUSION, None),
            };
            if !visibility.is_view_layer_visible(color_layer) {
                continue;
            }
            let outline: Vec<V2> = MARKER_SHAPE.iter().map(|&(x, y)| side(at + V2::new(x * scale, y * scale))).collect();
            self.marker_shapes.push(scene.insert(shadow, &Shape::Polyline { points: outline.clone(), width: scale }));
            if let Some(fill) = fill { self.marker_shapes.push(scene.insert(fill, &Shape::Polygon { outline, holes: Vec::new() })); }
        }
        for &handle in &self.marker_shapes {
            scene.set_emphasis(handle, Emphasis::Keep);
        }
        self.draw_path(scene);
    }

    pub fn show_path(&mut self, scene: &mut Scene, path: Option<((V2, V2), Severity)>) {
        if self.path != path {
            self.path = path;
            self.draw_path(scene);
        }
    }

    fn draw_path(&mut self, scene: &mut Scene) {
        for handle in self.path_shapes.drain(..) {
            scene.remove(handle);
        }
        let Some(((start, end), severity)) = self.path else { return };
        let color_layer = match severity {
            Severity::Error => LAYER_DRC_ERROR,
            Severity::Warning => LAYER_DRC_WARNING,
            Severity::Exclusion => LAYER_DRC_EXCLUSION,
        };
        let visibility = &self.builder.view().visibility;
        if !visibility.is_view_layer_visible(color_layer) || !visibility.is_view_layer_visible(LAYER_DRC_SHAPES) {
            return;
        }
        let [.., shade, hairline] = self.marker_layers;
        let c = self.builder.settings().layer_color(color_layer);
        scene.set_layer_style(shade, LayerStyle { color: [c.r as f32, c.g as f32, c.b as f32], opacity: 0.5, visible: true });
        scene.set_layer_style(hairline, LayerStyle { color: [1.0, 1.0, 1.0], opacity: 1.0, visible: true });
        let zoom = self.marker_zoom * 25.4e6 / POINTS_PER_INCH;
        let scale = MARKER_SCALE_NM / zoom.sqrt();
        let side = self.side();
        let width = (scale / 2.0).round() as i32;
        let reach = 2.5 * scale;
        let mut hairlines = Vec::new();
        if start == end {
            let len = reach.round() as i32;
            hairlines.push((start + V2::new(-len, -len), start + V2::new(len, len)));
            hairlines.push((start + V2::new(-len, len), start + V2::new(len, -len)));
        } else {
            hairlines.push((start, end));
            let (dx, dy) = (f64::from(start.x - end.x), f64::from(start.y - end.y));
            let length = dx.hypot(dy);
            let stop = V2::new((-dy * reach / length).round() as i32, (dx * reach / length).round() as i32);
            hairlines.push((start + stop, start - stop));
            hairlines.push((end + stop, end - stop));
        }
        for (a, b) in hairlines {
            self.path_shapes.push(scene.insert(hairline, &Shape::Segment { a: side(a), b: side(b), width }));
        }
        self.path_shapes.push(scene.insert(shade, &Shape::Segment { a: side(start), b: side(end), width: (10.0 * scale) as i32 }));
        for &handle in &self.path_shapes {
            scene.set_emphasis(handle, Emphasis::Keep);
        }
    }

    pub(super) fn side(&self) -> impl Fn(V2) -> V2 + use<> {
        let flipped = self.builder.view().flipped;
        move |p: V2| if flipped { V2::new(-p.x, p.y) } else { p }
    }

    pub fn connect(&mut self, scene: &mut Scene, board: &Board, connected: Connected) {
        let before = std::mem::replace(&mut self.inputs, connected.inputs);
        let stripped: HashSet<Kiid> = self.inputs.unconnected.symmetric_difference(&before.unconnected).map(|&(uuid, _)| uuid).collect();
        let items: Vec<ItemId> = if stripped.is_empty() {
            Vec::new()
        } else {
            board_item_iter(board).filter(|&item| flashed(board, item).is_some_and(|uuid| stripped.contains(&uuid)) && flash_reads_connectivity(board, item)).collect()
        };
        self.with(scene, |b, inputs| b.update_items(board, inputs, &items));
        self.set_edges(scene, board, &connected.edges);
    }

    pub fn follow_ratsnest(&mut self, scene: &mut Scene, connected: &Connected) {
        self.set_edges(scene, &connected.board, &connected.edges);
    }

    fn set_edges(&mut self, scene: &mut Scene, board: &Board, edges: &[UnconnectedEdge]) {
        self.edges = edges
            .iter()
            .map(|edge| Edge::new(edge, board.item_uuid(edge.source), board.item_uuid(edge.target), board.item_layer_set(edge.source), board.item_layer_set(edge.target)))
            .collect();
        self.draw_ratsnest(scene);
    }

    pub fn has_unconnected(&self, net: i32) -> bool {
        self.edges.iter().any(|edge| edge.net == net)
    }

    fn visible_copper(&self) -> Lset {
        let view = self.builder.view();
        if view.high_contrast == HighContrastMode::Hidden {
            let mut only = Lset::default();
            if view.active_layer >= 0 {
                only.set(PcbLayerId(view.active_layer));
            }
            only
        } else {
            Lset::all_cu().and(view.visibility.layers)
        }
    }

    pub fn ratsnest_width(&self) -> i32 {
        (self.builder.view().display.ratsnest_thickness / self.builder.pixels_per_nm()).round() as i32
    }

    fn draw_ratsnest(&mut self, scene: &mut Scene) {
        for (handle, _) in self.ratsnest_shapes.drain(..) {
            scene.remove(handle);
        }
        let side = self.side();
        let unblocked: Vec<Edge>;
        let edges: &[Edge] = if self.blocked.is_empty() {
            &self.edges
        } else {
            unblocked = self.edges.iter().filter(|e| !self.blocked.contains(&e.source_item) && !self.blocked.contains(&e.target_item)).cloned().collect();
            &unblocked
        };
        let lines = ratsnest::segments(self.rules, edges, &self.hidden_nets, &self.local, self.visible_copper());
        let width = self.ratsnest_width();
        for (net, [a, b]) in lines {
            let kept = if self.ratsnest_trim.is_empty() { vec![a, b] } else { super::tour::trim_into(&[a, b], &self.ratsnest_trim) };
            let (Some(&a), Some(&b)) = (kept.first(), kept.last()) else { continue };
            let layer = self.ratsnest_layer(scene, net);
            let handle = scene.insert(layer, &Shape::Segment { a: side(a), b: side(b), width });
            scene.set_emphasis(handle, Emphasis::Keep);
            self.ratsnest_shapes.push((handle, layer));
        }
    }

    fn ratsnest_color(&self, net: i32) -> ([f32; 4], [f32; 4]) {
        let by_net = self.net_color_mode != NetColorMode::Off;
        let default = view_layer_style(&self.builder, LAYER_RATSNEST);
        let default_color = [default.color[0], default.color[1], default.color[2], default.opacity];
        (self.net_colors.get(&net).filter(|_| by_net).copied().unwrap_or(default_color), default_color)
    }

    fn adjust_ratsnest_color(&self, color: [f32; 4], delta: f64, alpha: f64) -> [f32; 4] {
        let bright_background = self.builder.settings().layer_color(LAYER_PCB_BACKGROUND).get_brightness() >= 0.5;
        let base = Color4d::new(f64::from(color[0]), f64::from(color[1]), f64::from(color[2]), f64::from(color[3]));
        let moved = if bright_background { base.darkened(delta) } else { base.brightened(delta) };
        [moved.r as f32, moved.g as f32, moved.b as f32, alpha.min(1.0) as f32]
    }

    pub fn dynamic_ratsnest_color(&self, net: i32) -> [f32; 4] {
        let (color, _) = self.ratsnest_color(net);
        self.adjust_ratsnest_color(color, 0.5, f64::from(color[3]) + 0.3)
    }

    fn ratsnest_layer(&mut self, scene: &mut Scene, net: i32) -> LayerId {
        let (mut color, default_color) = self.ratsnest_color(net);
        let dim_static = !self.lit_nets.is_empty() || !self.blocked.is_empty();
        if !dim_static {
            return if color == default_color { self.ratsnest } else { self.colored_layer(scene, color) };
        }
        color = self.adjust_ratsnest_color(color, 0.0, f64::from(color[3]) / 2.0);
        if self.lit_nets.contains(&net) {
            color = self.adjust_ratsnest_color(color, 0.8, f64::from(color[3]) + 0.4);
        }
        self.colored_layer(scene, color)
    }

    fn colored_layer(&mut self, scene: &mut Scene, color: [f32; 4]) -> LayerId {
        if let Some(&(layer, _)) = self.colored.iter().find(|(_, known)| *known == color) { return layer; }
        let visible = self.builder.view().visibility.is_view_layer_visible(LAYER_RATSNEST);
        let layer = scene.add_layer(LayerStyle { color: [color[0], color[1], color[2]], opacity: color[3], visible });
        self.colored.push((layer, color));
        layer
    }

    pub fn set_net_colors(&mut self, scene: &mut Scene, board: &Board, mode: NetColorMode, colors: HashMap<i32, [f32; 4]>) {
        if mode == self.net_color_mode && colors == self.net_colors {
            return;
        }
        self.net_color_mode = mode;
        self.net_colors = colors;
        self.paint_net_colors(scene, board);
        self.draw_ratsnest(scene);
    }

    pub(super) fn highlight_layer(&self, net: i32) -> Option<PcbLayerId> {
        (self.lit_nets.len() == 2 && self.lit_nets.contains(&net)).then(|| if self.lit_nets.iter().min() == Some(&net) { F_CU } else { B_CU })
    }

    fn paint_net_colors(&mut self, scene: &mut Scene, board: &Board) {
        let all = self.net_color_mode == NetColorMode::All;
        let mut items: HashMap<i32, Color4d> = if all { self.net_colors.iter().map(|(&net, c)| (net, Color4d::new(f64::from(c[0]), f64::from(c[1]), f64::from(c[2]), f64::from(c[3])))).collect() } else { HashMap::new() };
        for &net in &self.lit_nets {
            if let Some(layer) = self.highlight_layer(net) {
                let mut color = self.layer_color(layer.0);
                color.a = 1.0;
                items.insert(net, color);
            }
        }
        self.with(scene, |b, inputs| b.set_net_colors(board, inputs, &items));
        self.style_view_layers(scene);
        scene.build_hit_index();
    }

    pub fn set_ratsnest_rules(&mut self, scene: &mut Scene, rules: Rules) {
        if rules == self.rules {
            return;
        }
        if rules.global != self.rules.global {
            self.local.reset(rules.global);
        }
        self.rules = rules;
        self.draw_ratsnest(scene);
    }

    pub fn toggle_local_ratsnest(&mut self, scene: &mut Scene, board: &Board, ids: &[Kiid]) {
        let pads = |footprint: &kelvin_engine::pcb::footprint::Footprint| footprint.pads.iter().map(|pad| pad.uuid).collect::<Vec<_>>();
        let pad = board.footprints.iter().flat_map(|footprint| footprint.pads.iter()).find(|pad| ids.contains(&pad.uuid)).map(|pad| pad.uuid);
        let footprint = board.footprints.iter().find(|footprint| ids.contains(&footprint.uuid));
        if let Some(pad) = pad {
            self.local.set(pad, !self.local.visible(pad));
        } else if let Some(footprint) = footprint {
            if let Some(&first) = pads(footprint).first() {
                let enable = !self.local.visible(first);
                for pad in pads(footprint) {
                    self.local.set(pad, enable);
                }
            }
        } else {
            self.local.reset(self.rules.global);
        }
        self.draw_ratsnest(scene);
    }

    pub fn end_local_ratsnest(&mut self, scene: &mut Scene) {
        self.local.reset(self.rules.global);
        self.draw_ratsnest(scene);
    }

    pub fn block_ratsnest(&mut self, scene: &mut Scene, items: HashSet<Kiid>) {
        if items != self.blocked {
            self.blocked = items;
            self.draw_ratsnest(scene);
        }
    }

    pub fn hide_nets(&mut self, scene: &mut Scene, codes: HashSet<i32>) {
        if codes != self.hidden_nets {
            self.hidden_nets = codes;
            self.draw_ratsnest(scene);
        }
    }

    fn with(&mut self, scene: &mut Scene, change: impl FnOnce(&mut BoardScene, &Inputs)) {
        std::mem::swap(scene, &mut self.builder.scene);
        change(&mut self.builder, &self.inputs);
        self.builder.set_emphasis_all(&self.highlighted);
        for &item in &self.hidden {
            self.builder.set_emphasis(item, Emphasis::Hidden);
        }
        std::mem::swap(scene, &mut self.builder.scene);
    }

    pub fn set_zoom(&mut self, scene: &mut Scene, points_per_nm: f64) -> bool {
        if points_per_nm == self.builder.pixels_per_nm() {
            return false;
        }
        self.with(scene, |b, _| b.set_zoom(points_per_nm));
        if (points_per_nm / self.marker_zoom).ln().abs() >= MARKER_ZOOM_STEP {
            self.draw_markers(scene);
            self.draw_ratsnest(scene);
        }
        true
    }

    pub fn show(&mut self, scene: &mut Scene, board: &Board, layers: Lset, active: i32, palette: Palette, theme: Option<Theme>) {
        let recolor = self.lit_nets.len() == 2 && (self.builder.view().palette != palette || self.builder.view().theme != theme);
        self.with(scene, |b, inputs| {
            let mut visibility = b.view().visibility.clone();
            visibility.layers = layers;
            b.set_visibility(board, inputs, visibility);
            b.set_active_layer(board, inputs, active, b.view().high_contrast);
            if b.view().palette != palette || b.view().theme != theme {
                b.set_palette(palette, theme);
            }
        });
        if recolor { self.paint_net_colors(scene, board) } else { self.style_view_layers(scene) }
    }

    fn style_view_layers(&self, scene: &mut Scene) {
        scene.set_layer_style(self.ratsnest, view_layer_style(&self.builder, LAYER_RATSNEST));
        let visible = self.builder.view().visibility.is_view_layer_visible(LAYER_RATSNEST);
        for &(id, color) in &self.colored {
            scene.set_layer_style(id, LayerStyle { color: [color[0], color[1], color[2]], opacity: color[3], visible });
        }
        for (id, layer) in self.marker_layers.into_iter().zip(MARKER_LAYERS) {
            scene.set_layer_style(id, view_layer_style(&self.builder, layer));
        }
    }

    fn restyle(&mut self, scene: &mut Scene, look: Look) {
        let board = self.board().clone();
        self.show(scene, &board, look.layers, look.active, look.palette, look.theme);
        self.appear(scene, &board, &look.hidden, look.opacity, look.mode, look.hi_contrast_factor);
        self.hide_nets(scene, look.hidden_nets);
        self.set_ratsnest_rules(scene, look.rules);
        self.set_net_colors(scene, &board, look.net_color_mode, look.net_colors);
    }

    pub fn appear(&mut self, scene: &mut Scene, board: &Board, hidden: &HashSet<i32>, opacity: Opacities, mode: HighContrastMode, hi_contrast_factor: f64) {
        self.with(scene, |b, inputs| {
            let visibility = Visibility { hidden_elements: hidden.clone(), ..b.view().visibility };
            b.set_visibility(board, inputs, visibility);
            b.set_active_layer(board, inputs, b.view().active_layer, mode);
            if b.view().opacity != opacity {
                b.set_opacity(board, inputs, opacity);
            }
            if b.view().hi_contrast_factor != hi_contrast_factor {
                b.set_hi_contrast_factor(hi_contrast_factor);
            }
        });
        self.style_view_layers(scene);
        self.draw_markers(scene);
    }

    pub fn select_footprints(&mut self, scene: &mut Scene, board: &Board, selected: &HashSet<Kiid>) {
        let previous = &self.builder.view().selected_footprints;
        let labels: Vec<_> = previous.symmetric_difference(selected).filter_map(|id| match self.painted(id) {
            [text @ (ItemId::FpField(..) | ItemId::FpDrawing(..))] => Some(*text),
            _ => None,
        }).collect();
        self.with(scene, |b, inputs| {
            b.set_selected_footprints(board, inputs, selected.clone());
            if !labels.is_empty() { b.update_items(board, inputs, &labels); }
        });
        scene.build_hit_index();
    }

    pub fn display(&mut self, scene: &mut Scene, board: &Board, display: DisplayOptions) {
        let view = ViewOptions { display, ..self.builder.view().clone() };
        let dim = scene.dim_normal;
        self.with(scene, |b, inputs| b.set_view(board, inputs, view));
        scene.dim_normal = dim;
        (self.ratsnest, self.marker_layers) = add_view_layers(&self.builder, scene);
        self.marker_shapes.clear();
        self.path_shapes.clear();
        self.ratsnest_shapes.clear();
        self.colored.clear();
        self.draw_ratsnest(scene);
        self.draw_markers(scene);
        scene.build_hit_index();
    }

    pub fn flip(&mut self, scene: &mut Scene, board: &Board, flipped: bool) {
        let view = ViewOptions { flipped, ..self.builder.view().clone() };
        let dim = scene.dim_normal;
        self.with(scene, |b, inputs| b.set_view(board, inputs, view));
        scene.dim_normal = dim;
        let (lo, hi) = self.extent;
        self.extent = (V2::new(-hi.x, lo.y), V2::new(-lo.x, hi.y));
        (self.ratsnest, self.marker_layers) = add_view_layers(&self.builder, scene);
        self.marker_shapes.clear();
        self.path_shapes.clear();
        self.ratsnest_shapes.clear();
        self.colored.clear();
        self.draw_ratsnest(scene);
        self.draw_markers(scene);
        scene.build_hit_index();
    }

    pub fn zoom_to_fit_extent(&self) -> (V2, V2) {
        let visibility = BoardVisibility { visible_layers: self.builder.view().visibility.layers, ..BoardVisibility::default() };
        let area = document_extents(self.board(), &visibility);
        let side = self.side();
        let (a, c) = (side(V2::new(area.left(), area.top())), side(V2::new(area.right(), area.bottom())));
        (V2::new(a.x.min(c.x), a.y.min(c.y)), V2::new(a.x.max(c.x), a.y.max(c.y)))
    }

    pub fn footprint_box(&self, f: usize, include_text: bool) -> Option<(V2, V2)> {
        let (body, all) = self.tables.get().footprint_boxes[f];
        let b = if include_text { all } else { body }?;
        let side = self.side();
        let (a, c) = (side(V2::new(b.left(), b.top())), side(V2::new(b.right(), b.bottom())));
        Some((V2::new(a.x.min(c.x), a.y.min(c.y)), V2::new(a.x.max(c.x), a.y.max(c.y))))
    }

    pub fn geometry(&self) -> &PickGeometry {
        &self.tables.get().geometry
    }

    pub fn stop_fill(&self) {
        self.fill_stopped.store(true, Ordering::Relaxed);
    }

    pub fn holds(&self, geometry: &Arc<PickGeometry>) -> bool {
        Arc::ptr_eq(&self.tables.get().geometry, geometry)
    }

    pub fn step_layer_alpha(&mut self, scene: &mut Scene, layer: i32, up: bool) -> bool {
        let mut stepped = false;
        self.with(scene, |b, _| stepped = b.step_layer_alpha(layer, up));
        stepped
    }

    pub fn layer_color(&self, layer: i32) -> Color4d {
        self.builder.settings().layer_color(layer)
    }

    pub fn stepped_alphas(&self) -> Arc<HashMap<i32, f64>> {
        self.builder.view().stepped_alphas.clone()
    }

    pub fn item_alpha(&self, layer: i32, class: ItemClass) -> f64 {
        self.builder.settings().get_color(Paint { layer, class, inactive: false, opaque: false, net_color: 0, transparency: 0, tint: 0 }).a
    }

    pub fn element_visible(&self, layer: i32) -> bool {
        self.builder.view().visibility.is_view_layer_visible(layer)
    }

    pub fn item_of(&self, handle: Handle) -> Option<ItemId> {
        self.builder.item_of(handle)
    }

    pub fn handles(&self, item: ItemId) -> &[Handle] {
        self.builder.handles(item)
    }

    fn smallest_at<T>(&self, scene: &Scene, at: V2, slop: i32, of: impl Fn(ItemId) -> Option<T>) -> Option<T> {
        let mut items: Vec<ItemId> = scene.hit_test(at, slop).into_iter().filter_map(|(h, _)| self.builder.item_of(h)).collect();
        items.sort();
        items.dedup();
        items
            .into_iter()
            .filter_map(|item| {
                let (lo, hi) = box_of(scene, self.builder.handles(item))?;
                Some((i128::from(hi.x - lo.x) * i128::from(hi.y - lo.y), of(item)?))
            })
            .min_by_key(|&(area, _)| area)
            .map(|(_, value)| value)
    }

    pub fn holds_board(&self, board: &Board) -> bool {
        std::ptr::eq(&*self.snapshot, board)
    }

    pub fn indexes_board(&self, board: &Board) -> bool {
        self.holds_board(board) || self.carried_to.as_ref().is_some_and(|carried| std::ptr::eq(&**carried, board))
    }

    pub fn board(&self) -> &Arc<Board> {
        self.carried_to.as_ref().unwrap_or(&self.snapshot)
    }

    #[cfg(test)]
    pub fn complete_pick_data(&mut self) {
        let board = self.board().clone();
        let tables = self.tables.get_mut();
        tables.footprint_boxes = board.footprints.iter().map(|fp| (footprint_bbox(&board, fp, false), footprint_bbox(&board, fp, true))).collect();
        tables.geometry = Arc::new(PickGeometry::new(&board));
        tables.geometry.fill(&board, || true);
    }

    #[cfg(test)]
    pub fn drawn_digest(&mut self, scene: &mut Scene) -> (Vec<u64>, usize, usize) {
        let mut board = scene.clone();
        self.ratsnest_shapes.iter().map(|&(h, _)| h).chain(self.marker_shapes.iter().copied()).chain(self.path_shapes.iter().copied()).for_each(|h| board.remove(h));
        std::mem::swap(&mut board, &mut self.builder.scene);
        let digest = self.builder.drawn_digest();
        std::mem::swap(&mut board, &mut self.builder.scene);
        (digest, self.ratsnest_shapes.len(), self.marker_shapes.len())
    }

    #[cfg(test)]
    pub fn ratsnest_boxes(&self, scene: &Scene) -> Vec<(V2, V2)> {
        let mut boxes: Vec<(V2, V2)> = self.ratsnest_shapes.iter().filter_map(|&(h, _)| scene.bounds(h)).collect();
        boxes.sort();
        boxes
    }

    pub fn painted(&self, id: &Kiid) -> &[ItemId] {
        self.tables.get().picks.get(id).map_or(&[], |(_, items)| items)
    }

    fn picked<'a>(&'a self, ids: &'a HashSet<Kiid>) -> impl Iterator<Item = ItemId> + 'a {
        ids.iter().filter_map(|id| self.tables.get().picks.get(id)).flat_map(|(_, items)| items.iter().copied())
    }

    pub fn bounds(&self, scene: &Scene, ids: &HashSet<Kiid>) -> Option<(V2, V2)> {
        self.picked(ids).filter_map(|item| box_of(scene, self.builder.handles(item))).reduce(join)
    }

    pub fn on_board(&self, ids: &Arc<HashSet<Kiid>>) -> Vec<Kiid> {
        self.tables.get().picks.held(ids)
    }

    pub fn net_at(&self, scene: &Scene, board: &Board, at: V2, slop: i32) -> Option<i32> {
        self.smallest_at(scene, at, slop, |item| net_of(board, item).filter(|&n| n > 0))
    }

    pub fn selection_nets(&self, board: &Board, selected: &HashSet<Kiid>) -> std::collections::BTreeSet<i32> {
        self.picked(selected).filter_map(|item| net_of(board, item)).collect()
    }

    pub fn net_bounds(&self, scene: &Scene, code: i32) -> Option<(V2, V2)> {
        self.tables.get().nets.get(&code)?.iter().filter_map(|&item| box_of(scene, self.builder.handles(item))).reduce(join)
    }

    pub(super) fn preview_net(&mut self, scene: &mut Scene, net: Option<i32>) -> bool {
        if net == self.preview_net {
            return false;
        }
        let old = std::mem::replace(&mut self.preview_net, net);
        let table = &self.tables.get().nets;
        let mut changes = Vec::new();
        for (code, mode) in [(old, Emphasis::Normal), (net, Emphasis::Highlight)] {
            if let Some(items) = code.and_then(|code| table.get(&code)) {
                changes.extend(items.iter().map(|&item| (item, mode)));
            }
        }
        self.with(scene, |builder, _| builder.set_emphasis_all(&changes));
        true
    }

    #[cfg(test)]
    pub fn highlighted_count(&self) -> usize {
        self.highlighted.len()
    }

    pub fn keep_references_of(&mut self, pads: &[Kiid]) {
        let board = self.board();
        self.kept = board
            .footprints
            .iter()
            .enumerate()
            .filter(|(_, footprint)| footprint.pads.iter().any(|pad| pads.contains(&pad.uuid)))
            .flat_map(|(f, footprint)| footprint.fields.iter().enumerate().filter(|(_, field)| field.id == FieldId::Reference).map(move |(i, _)| ItemId::FpField(f, i)))
            .collect();
    }

    pub fn emphasize(&mut self, scene: &mut Scene, selected: &HashSet<Kiid>, nets: &[i32], dim: bool) {
        self.preview_net(scene, None);
        let mut on_nets: HashSet<ItemId> = nets.iter().filter_map(|code| self.tables.get().nets.get(code)).flatten().copied().collect();
        on_nets.extend(self.kept.iter().copied());
        let mut lit: Vec<_> = self.picked(selected).filter(|item| !on_nets.contains(item)).map(|item| (item, Emphasis::Highlight)).collect();
        lit.extend(on_nets.into_iter().map(|item| (item, Emphasis::Keep)));
        let any = !lit.is_empty();
        let lit_nets: HashSet<i32> = nets.iter().copied().collect();
        let dark = std::mem::replace(&mut self.highlighted, lit);
        let still_lit: HashSet<ItemId> = if dark.is_empty() { HashSet::new() } else { self.highlighted.iter().map(|&(item, _)| item).collect() };
        let darkened: Vec<(ItemId, Emphasis)> = dark.into_iter().filter(|(item, _)| !still_lit.contains(item)).map(|(item, _)| (item, Emphasis::Normal)).collect();
        self.with(scene, |b, _| b.set_emphasis_all(&darkened));
        scene.dim_normal = any && dim;
        scene.dim_override = (dim && !nets.is_empty()).then_some(self.dim_to);
        if lit_nets != self.lit_nets {
            let recolor = lit_nets.len() == 2 || self.lit_nets.len() == 2;
            self.lit_nets = lit_nets;
            if recolor {
                self.paint_net_colors(scene, &self.board().clone());
            }
            self.draw_ratsnest(scene);
        }
    }

    pub fn hide_removed(&mut self, scene: &mut Scene, board: &Board) {
        let kept: HashSet<Kiid> = top_level_ids(board).collect();
        let removed: Vec<Kiid> = top_level_ids(&self.snapshot).filter(|id| !kept.contains(id)).collect();
        self.hide(scene, &removed);
    }

    pub fn hide(&mut self, scene: &mut Scene, ids: &[Kiid]) {
        let hidden: Vec<ItemId> = ids.iter().flat_map(|id| self.painted(id).to_vec()).collect();
        let shown = std::mem::replace(&mut self.hidden, hidden);
        self.with(scene, |b, _| {
            for item in shown {
                b.set_emphasis(item, Emphasis::Normal);
            }
        });
    }
}

fn view_layer_style(builder: &BoardScene, layer: i32) -> LayerStyle {
    let c = builder.settings().layer_color(layer);
    let visible = builder.view().visibility.is_view_layer_visible(layer);
    LayerStyle { color: [c.r as f32, c.g as f32, c.b as f32], opacity: c.a as f32, visible }
}

fn add_view_layers(builder: &BoardScene, scene: &mut Scene) -> (LayerId, [LayerId; 5]) {
    let ratsnest = scene.add_layer(view_layer_style(builder, LAYER_RATSNEST));
    let [shadow, warning, error] = MARKER_LAYERS.map(|layer| scene.add_layer(view_layer_style(builder, layer)));
    let [shade, hairline] = [(); 2].map(|()| scene.add_layer(view_layer_style(builder, LAYER_DRC_SHAPES)));
    (ratsnest, [shadow, warning, error, shade, hairline])
}

fn net_of(board: &Board, item: ItemId) -> Option<i32> {
    match item {
        ItemId::Track(i) => Some(match &board.tracks[i] {
            BoardTrack::Track(t) => t.net,
            BoardTrack::Via(v) => v.net,
        }),
        ItemId::Zone(i) => Some(board.zones[i].net),
        ItemId::FpPad(f, p) => Some(board.footprints[f].pads[p].net),
        ItemId::FpZone(f, z) => Some(board.footprints[f].zones[z].net),
        _ => None,
    }
}

fn flashed(board: &Board, item: ItemId) -> Option<Kiid> {
    match item {
        ItemId::Track(i) => match &board.tracks[i] {
            BoardTrack::Via(v) => Some(v.uuid),
            BoardTrack::Track(_) => None,
        },
        ItemId::FpPad(f, p) => Some(board.footprints[f].pads[p].uuid),
        _ => None,
    }
}

fn owner(board: &Board, item: ItemId) -> Option<Kiid> {
    match item {
        ItemId::Track(i) => Some(board.tracks[i].uuid()),
        ItemId::Drawing(i) => Some(board.drawings[i].uuid()),
        ItemId::Zone(i) => Some(board.zones[i].uuid),
        ItemId::Point(i) => Some(board.points[i].uuid),
        ItemId::Footprint(f) | ItemId::FpPad(f, _) | ItemId::FpDrawing(f, _) | ItemId::FpField(f, _) | ItemId::FpZone(f, _) | ItemId::FpPoint(f, _) => {
            Some(board.footprints[f].uuid)
        }
        ItemId::BoardOutline => None,
    }
}

fn nets(board: &Board) -> HashMap<i32, Vec<ItemId>> {
    let mut nets: HashMap<i32, Vec<ItemId>> = HashMap::new();
    for item in board_item_iter(board) {
        if let Some(code) = net_of(board, item) {
            nets.entry(code).or_default().push(item);
        }
    }
    nets
}

fn added_items(old: &Board, board: &Board) -> Vec<ItemId> {
    let known: HashSet<Kiid> = top_level_ids(old).collect();
    let new = |uuid: Kiid| !known.contains(&uuid);
    let mut items: Vec<ItemId> = board.tracks.iter().enumerate().filter(|(_, t)| new(t.uuid())).map(|(i, _)| ItemId::Track(i)).collect();
    items.extend(board.drawings.iter().enumerate().filter(|(_, d)| new(d.uuid())).map(|(i, _)| ItemId::Drawing(i)));
    items.extend(board.points.iter().enumerate().filter(|(_, p)| new(p.uuid)).map(|(i, _)| ItemId::Point(i)));
    for f in (0..board.footprints.len()).filter(|&f| new(board.footprints[f].uuid)) {
        items.extend(footprint_items(board, f).filter(|item| !matches!(item, ItemId::FpZone(..))));
    }
    items
}

pub fn top_level(board: &Board, id: Kiid) -> bool {
    top_level_ids(board).any(|top| top == id)
}

fn top_level_ids(board: &Board) -> impl Iterator<Item = Kiid> + '_ {
    let footprints = board.footprints.iter().map(|f| f.uuid);
    let drawings = board.drawings.iter().map(Drawing::uuid);
    let tracks = board.tracks.iter().map(BoardTrack::uuid);
    let zones = board.zones.iter().map(|z| z.uuid);
    let points = board.points.iter().map(|p| p.uuid);
    footprints.chain(drawings).chain(tracks).chain(zones).chain(points)
}

fn outline_box(board: &Board) -> Option<(V2, V2)> {
    board_outline_loops(board, board.design.max_error).into_iter().flatten().map(|p| (p, p)).reduce(join)
}

pub fn visible_layers(rows: &[LayerRow]) -> Lset {
    Lset::of(&rows.iter().filter(|l| l.visible).map(|l| PcbLayerId(i32::from(l.id.0))).collect::<Vec<_>>())
}
