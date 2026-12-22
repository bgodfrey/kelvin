use std::collections::{HashMap, HashSet};

use kelvin_engine::core::sch_drag::DragFrame;
use kelvin_engine::core::sch_edit::group_boxes;
use kelvin_engine::core::{Call, Design, DocId};
use kelvin_engine::geom::V2;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::project::Project;
use kelvin_engine::project::drawing_sheet::DrawingSheet;
use kelvin_engine::project::read_drawing_sheet;
use kelvin_engine::sch::bounding_box::text_box_bbox;
use kelvin_engine::sch::field::{FieldId, symbol_field_item_id};
use kelvin_engine::sch::hierarchy::{Schematic, compare_page_num};
use kelvin_engine::sch::label::LabelKind;
use kelvin_engine::sch::lib_symbol::LibItem;
use kelvin_engine::sch::screen::{SchItem, Screen};
use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::settings::eeschema_settings::EeschemaSettings;
use kelvin_render::sch::{
    Connectivity, Dangling, FIELD_PART_BASE, ItemHandles, NetHighlight, OperatingOverlay, PartHandles, SchRenderSettings, SchematicSettings, ScreenMarker, SheetContext, SheetLayers, SheetNets,
    SheetPaint, SheetPatch, SheetScene, build_sheet_scene, cross_probe_connection, net_highlights, nets_highlights, operating_point_overlay, paint_items, repainted, sheet_nets,
};
use kelvin_render::{Emphasis, Handle, Scene};

mod visited;

use visited::Visits;

use super::groups::Groups;
use super::{State, View};
use super::keymap::Action;

const FIT_PIXELS: f64 = 1400.0;
pub(super) const REPAINT_ZOOM_STEP: f64 = 0.05;
pub(super) const ZOOM_SETTLE: f64 = 0.15;

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct SheetEntry {
    pub name: String,
    pub page: String,
    pub depth: usize,
    pub path: String,
}

#[derive(Clone)]
pub struct SubItem {
    pub id: Kiid,
    pub kind: &'static str,
    pub label: String,
    pub handles: Vec<Handle>,
    pub cell: Option<(V2, V2)>,
    pub owner: usize,
}

pub struct DragPaint {
    paint: SheetPaint,
    wanted: HashSet<Kiid>,
    render: SchRenderSettings,
}

#[cfg(test)]
thread_local! {
    pub(super) static SCENES_OF_HERE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

fn only<T: Clone + Default>(sheets: &[T], current: usize) -> Vec<T> {
    sheets.iter().enumerate().map(|(at, sheet)| if at == current { sheet.clone() } else { T::default() }).collect()
}

pub struct Sheets {
    pub override_item_colors: bool,
    pub settings: SchematicSettings,
    pub drawing_sheet: DrawingSheet,
    pub drawing_sheet_file: Option<std::path::PathBuf>,
    pub entries: Vec<SheetEntry>,
    pub current: usize,
    pub back: Vec<usize>,
    pub forward: Vec<usize>,
    pub items: Vec<ItemHandles>,
    pub subs: Vec<SubItem>,
    pub page_size: V2,
    pub groups: Groups,
    pub entered: Option<Kiid>,
    owner: HashMap<u32, usize>,
    layers: SheetLayers,
    backgrounds: HashSet<Handle>,
    nets: Vec<SheetNets>,
    pub markers: Vec<ScreenMarker>,
    pub highlighted: String,
    pub status_text: Option<String>,
    pub bus_members: bool,
    highlights: Vec<NetHighlight>,
    pub op_values: HashMap<String, f64>,
    operating: Vec<OperatingOverlay>,
    pub zoom: f64,
    pub pixels_per_point: f64,
    pub views: HashMap<std::path::PathBuf, ([f64; 2], f64)>,
    pub(super) displaced: bool,
    pub zoom_seen: f64,
    pub zoom_moved_at: f64,
    pub emphasis_stale: bool,
    hover_dangling: std::sync::Mutex<Option<(u64, usize, std::sync::Arc<Dangling>)>>,
    visits: Visits,
}

impl Sheets {
    pub fn set_drawing_sheet(&mut self, drawing_sheet: DrawingSheet) {
        self.drawing_sheet = drawing_sheet;
    }

    pub fn new(schematic: &Schematic, project: Option<&Project>) -> Sheets {
        let settings = project.map_or_else(SchematicSettings::default, |p| SchematicSettings::from_project(&p.file));
        let drawing_sheet = read_drawing_sheet(project.and_then(|p| p.schematic_drawing_sheet_file.as_deref()))
            .unwrap_or_else(|_| DrawingSheet::default_sheet());
        let entries: Vec<SheetEntry> = (0..schematic.hierarchy.len())
            .map(|index| {
                let context = SheetContext::new(schematic, index, &settings.text_vars);
                SheetEntry {
                    name: context.sheet_names.last().cloned().unwrap_or_else(|| "Root".to_owned()),
                    page: context.page_number().to_owned(),
                    depth: schematic.hierarchy[index].path.0.len().saturating_sub(1),
                    path: schematic.hierarchy[index].path.as_string(),
                }
            })
            .collect();
        let nets = sheet_nets(schematic, project.map(|p| &p.file), &settings);
        Sheets {
            override_item_colors: super::layers_panel::colors::load_override_item_colors(),
            settings,
            drawing_sheet,
            drawing_sheet_file: project.and_then(|p| p.schematic_drawing_sheet_file.clone()),
            entries,
            current: 0,
            back: Vec::new(),
            forward: Vec::new(),
            items: Vec::new(),
            subs: Vec::new(),
            page_size: V2::ZERO,
            groups: Groups::default(),
            entered: None,
            owner: HashMap::new(),
            layers: SheetLayers::default(),
            backgrounds: HashSet::new(),
            nets,
            markers: Vec::new(),
            highlighted: String::new(),
            status_text: None,
            bus_members: false,
            highlights: Vec::new(),
            op_values: HashMap::new(),
            operating: Vec::new(),
            zoom: 0.0,
            pixels_per_point: 1.0,
            views: HashMap::new(),
            displaced: false,
            zoom_seen: 0.0,
            zoom_moved_at: 0.0,
            emphasis_stale: false,
            hover_dangling: std::sync::Mutex::default(),
            visits: Visits::default(),
        }
    }

    pub fn dangling_at(&self, revision: u64, schematic: &Schematic) -> std::sync::Arc<Dangling> {
        let mut cached = self.hover_dangling.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((built_at, sheet, dangling)) = cached.as_ref()
            && *built_at == revision
            && *sheet == self.current
        {
            return dangling.clone();
        }
        let dangling = std::sync::Arc::new(Dangling::compute(&SheetContext::new(schematic, self.current, &self.settings.text_vars)));
        *cached = Some((revision, self.current, dangling.clone()));
        dangling
    }

    pub fn zoom_dependent(&self, schematic: &Schematic) -> bool {
        !self.operating.is_empty() || self.highlights.get(self.current).is_some_and(|highlight| !highlight.items.is_empty()) || self.screen(schematic).items.iter().any(|item| matches!(item, SchItem::Group(group) if !group.name.is_empty()))
    }

    pub fn build(&mut self, design: &Design, colors: Vec<(i32, Color4d)>, cfg: &EeschemaSettings) -> Scene {
        let schematic = design.schematic.as_ref().expect("a sheet scene is built for a loaded schematic");
        self.groups = Groups::of(self.screen(schematic));
        if self.entered.is_some_and(|group| !self.groups.is_group(group)) {
            self.entered = None;
        }
        let boxes: HashMap<Kiid, Box2I> = group_boxes(design, self.current).into_iter().collect();
        self.groups.boxes = boxes.iter().map(|(&id, b)| (id, (b.origin(), b.end()))).collect();
        let built = self.scene_with(schematic, colors, cfg, boxes);
        self.owner = built.items.iter().enumerate().flat_map(|(k, item)| item.handles.iter().map(move |h| (h.0, k))).collect();
        self.subs = sub_items(self.screen(schematic), built.parts);
        self.items = built.items;
        self.page_size = built.page_size;
        self.backgrounds = built.backgrounds;
        self.layers = built.layers;
        built.scene
    }

    pub(super) fn before_nets(&self, schematic: &Schematic) -> Option<Sheets> {
        let path = schematic.hierarchy.get(self.current)?.path.as_string();
        let same = schematic.hierarchy.len() == self.entries.len() && self.entries[self.current].path == path;
        same.then(|| Sheets { entered: self.entered, ..self.detached() })
    }

    pub(super) fn detached(&self) -> Sheets {
        Sheets {
            override_item_colors: self.override_item_colors,
            settings: self.settings.clone(),
            drawing_sheet: self.drawing_sheet.clone(),
            drawing_sheet_file: None,
            entries: Vec::new(),
            current: self.current,
            back: Vec::new(),
            forward: Vec::new(),
            items: Vec::new(),
            subs: Vec::new(),
            page_size: V2::ZERO,
            groups: Groups::default(),
            entered: None,
            owner: HashMap::new(),
            layers: SheetLayers::default(),
            backgrounds: HashSet::new(),
            nets: only(&self.nets, self.current),
            markers: self.markers.clone(),
            highlighted: String::new(),
            status_text: None,
            bus_members: false,
            highlights: only(&self.highlights, self.current),
            op_values: HashMap::new(),
            operating: only(&self.operating, self.current),
            zoom: self.zoom,
            pixels_per_point: self.pixels_per_point,
            views: HashMap::new(),
            displaced: false,
            zoom_seen: 0.0,
            zoom_moved_at: 0.0,
            emphasis_stale: false,
            hover_dangling: std::sync::Mutex::default(),
            visits: Visits::default(),
        }
    }

    pub fn scene_of(&self, schematic: &Schematic, colors: Vec<(i32, Color4d)>, cfg: &EeschemaSettings) -> SheetScene {
        #[cfg(test)]
        SCENES_OF_HERE.set(SCENES_OF_HERE.get() + 1);
        self.scene_with(schematic, colors, cfg, HashMap::new())
    }

    pub fn render_settings(&self, cfg: &EeschemaSettings) -> SchRenderSettings {
        let mut render = SchRenderSettings::editor(&self.settings);
        render.apply_appearance(cfg);
        render.override_item_colors = self.override_item_colors;
        render.tag_pins = true;
        render
    }

    fn context<'a>(&self, schematic: &'a Schematic) -> SheetContext<'a> {
        let mut context = SheetContext::new(schematic, self.current, &self.settings.text_vars);
        context.drawing_sheet = self.drawing_sheet.clone();
        context
    }

    fn colored_settings(&self, context: &SheetContext, colors: Vec<(i32, Color4d)>, cfg: &EeschemaSettings) -> SchRenderSettings {
        let mut render = self.render_settings(cfg);
        render.layer_colors = colors.into_iter().collect();
        let whole_page = f64::from(context.page_size().x) / FIT_PIXELS;
        render.world_per_pixel = if self.zoom > 0.0 { 1.0 / (self.zoom * self.pixels_per_point) } else { whole_page };
        render.halo_limit = whole_page;
        render
    }

    fn connectivity(&self, schematic: &Schematic, cfg: &EeschemaSettings, boxes: HashMap<Kiid, Box2I>) -> Connectivity {
        let mut connectivity = Connectivity::defaults(&self.settings);
        connectivity.group_boxes = boxes;
        if let Some(nets) = self.nets.get(self.current) {
            nets.apply(&mut connectivity);
        }
        if let Some(highlight) = self.highlights.get(self.current) {
            highlight.apply(&mut connectivity);
        }
        if let Some(overlay) = self.operating.get(self.current) {
            if cfg.appearance_show_op_voltages {
                connectivity.operating_points.extend(overlay.voltages.clone());
            }
            if cfg.appearance_show_op_currents {
                connectivity.operating_points.extend(overlay.currents.clone());
            }
        }
        let screen = schematic.hierarchy[self.current].screen;
        connectivity.markers = self.markers.iter().filter(|m| m.on_sheet(self.current, screen)).map(|m| m.marker.clone()).collect();
        connectivity
    }

    fn scene_with(&self, schematic: &Schematic, colors: Vec<(i32, Color4d)>, cfg: &EeschemaSettings, boxes: HashMap<Kiid, Box2I>) -> SheetScene {
        let context = self.context(schematic);
        let render = self.colored_settings(&context, colors, cfg);
        build_sheet_scene(&context, &render, &self.settings, &self.connectivity(schematic, cfg, boxes))
    }

    pub fn owns(&self, scene: &Scene) -> bool {
        self.layers.belong_to(scene)
    }

    pub fn drag_base(&self, schematic: &Schematic) -> (Vec<SchItem>, Dangling) {
        let context = self.context(schematic);
        (context.items().to_vec(), Dangling::compute(&context))
    }

    pub fn drag_paint(&self, design: &Design, colors: Vec<(i32, Color4d)>, cfg: &EeschemaSettings, before: &[SchItem], was: &Dangling, frame: &DragFrame) -> Option<DragPaint> {
        let schematic = design.schematic.as_ref()?;
        let context = self.context(schematic);
        let now = Dangling::compute(&context);
        let mut wanted = repainted(before, was, &context, &now, &frame.changed, &frame.removed, &self.settings);
        let boxes: HashMap<Kiid, Box2I> = group_boxes(design, self.current).into_iter().collect();
        wanted.extend(boxes.keys().copied());
        let render = self.colored_settings(&context, colors, cfg);
        let mut connectivity = self.connectivity(schematic, cfg, boxes);
        connectivity.on_bus.extend(frame.bus_junctions.iter().copied());
        let paint = paint_items(&context, &render, &self.settings, &connectivity, &now, &wanted);
        Some(DragPaint { paint, wanted, render })
    }

    pub fn drag_patch(&mut self, scene: &mut Scene, paint: DragPaint, frame: &DragFrame) -> SheetPatch {
        let gone = |id: &Kiid| paint.wanted.contains(id) || frame.removed.contains(id);
        let mut looks: HashMap<Kiid, Emphasis> = HashMap::new();
        let mut hidden = Vec::new();
        for item in self.items.iter().filter(|item| gone(&item.uuid)) {
            if let Some(&handle) = item.handles.iter().find(|handle| !self.backgrounds.contains(handle)) {
                looks.insert(item.uuid, scene.emphasis(handle));
            }
            hidden.extend(item.handles.iter().copied());
        }
        SheetPatch::apply(scene, &mut self.layers, &paint.render, hidden, &paint.paint, |id, background| match (frame.changed.contains(&id), background) {
            (true, false) => Emphasis::Highlight,
            (true, true) => Emphasis::Normal,
            (false, _) => looks.get(&id).copied().unwrap_or_default(),
        })
    }

    pub fn set_operating_points(&mut self, schematic: &Schematic, values: HashMap<String, f64>) {
        self.operating = if values.is_empty() { Vec::new() } else { operating_point_overlay(schematic, &self.settings, &values) };
        self.op_values = values;
    }

    pub fn is_background(&self, handle: Handle) -> bool {
        self.backgrounds.contains(&handle)
    }

    pub fn item_of(&self, handle: Handle) -> Option<usize> {
        self.owner.get(&handle.0).copied()
    }

    pub fn highlight(&mut self, schematic: &Schematic, connection: String) {
        self.highlights = if connection.is_empty() { Vec::new() } else { net_highlights(schematic, &self.settings, &connection, self.bus_members) };
        self.highlighted = connection;
    }

    #[cfg(test)]
    pub fn operating_currents(&self) -> Vec<usize> {
        self.operating.iter().map(|sheet| sheet.currents.len()).collect()
    }

    pub fn highlighted_items(&self) -> usize {
        self.highlights.get(self.current).map_or(0, |highlight| highlight.items.len())
    }

    pub fn highlight_matches(&mut self, schematic: &Schematic, names: &[String]) {
        self.highlights = nets_highlights(schematic, &self.settings, names);
    }

    pub fn bounds_of(&self, scene: &Scene, item: usize) -> Option<(V2, V2)> {
        box_of(scene, &self.items[item].handles)
    }

    pub fn bounds(&self, scene: &Scene, ids: &HashSet<Kiid>) -> Option<(V2, V2)> {
        let items = (0..self.items.len())
            .filter(|&k| ids.contains(&self.items[k].uuid) || (!ids.is_empty() && self.entered == Some(self.items[k].uuid)))
            .filter_map(|k| self.bounds_of(scene, k));
        let subs = self.subs.iter().filter(|sub| ids.contains(&sub.id)).filter_map(|sub| sub.cell.or_else(|| box_of(scene, &sub.handles)));
        items.chain(subs).reduce(join)
    }

    pub fn sub_selected(&self, selected: &HashSet<Kiid>) -> Vec<Kiid> {
        self.subs.iter().map(|sub| sub.id).filter(|id| selected.contains(id)).collect()
    }

    pub fn emphasize(&self, scene: &mut Scene, selected: &HashSet<Kiid>, brightened: &[Kiid]) {
        let any = self.items.iter().any(|item| selected.contains(&item.uuid)) || self.subs.iter().any(|sub| selected.contains(&sub.id));
        scene.dim_normal = any;
        let carried: HashSet<Kiid> = selected.iter().filter(|&&id| self.groups.is_group(id)).flat_map(|&id| self.groups.descendants(id)).collect();
        for item in &self.items {
            let id = item.uuid;
            let emphasis = if self.groups.is_group(id) {
                let framed = selected.contains(&id) && !self.groups.parent(id).is_some_and(|parent| selected.contains(&parent)) || self.entered == Some(id);
                if framed { Emphasis::Keep } else { Emphasis::Hidden }
            } else if selected.contains(&id) || carried.contains(&id) || brightened.contains(&id) {
                Emphasis::Highlight
            } else {
                Emphasis::Normal
            };
            for &h in &item.handles {
                scene.set_emphasis(h, if self.backgrounds.contains(&h) && emphasis == Emphasis::Highlight { Emphasis::Normal } else { emphasis });
            }
        }
        for sub in self.subs.iter().filter(|sub| selected.contains(&sub.id) || brightened.contains(&sub.id)) {
            for &h in &sub.handles {
                scene.set_emphasis(h, Emphasis::Highlight);
            }
        }
    }

    pub fn go(&mut self, index: usize) -> bool {
        if index == self.current || index >= self.entries.len() {
            return false;
        }
        self.back.push(self.current);
        self.forward.clear();
        self.current = index;
        self.entered = None;
        true
    }

    pub fn back(&mut self) -> bool {
        let Some(index) = self.back.pop() else { return false };
        self.forward.push(self.current);
        self.current = index;
        self.entered = None;
        true
    }

    pub fn forward(&mut self) -> bool {
        let Some(index) = self.forward.pop() else { return false };
        self.back.push(self.current);
        self.current = index;
        self.entered = None;
        true
    }

    pub fn child(&self, sheet: Kiid) -> Option<usize> {
        let path = format!("{}/{sheet}", self.entries[self.current].path);
        self.entries.iter().position(|e| e.path == path)
    }

    pub fn entry_of(&self, sheet: Kiid) -> Option<usize> {
        let tail = format!("/{sheet}");
        self.entries.iter().position(|e| e.path.ends_with(&tail))
    }

    pub fn holder_of(&self, sheet: Kiid) -> Option<usize> {
        let path = &self.entries[self.entry_of(sheet)?].path;
        let parent = &path[..path.rfind('/')?];
        self.entries.iter().position(|e| e.path == parent)
    }

    pub fn parent(&self) -> Option<usize> {
        let path = &self.entries[self.current].path;
        let parent = &path[..path.rfind('/')?];
        self.entries.iter().position(|e| e.path == parent)
    }

    pub fn screen<'a>(&self, schematic: &'a Schematic) -> &'a Screen {
        screen_of(schematic, self.current)
    }

    pub fn holding(&self, schematic: &Schematic, ids: &HashSet<Kiid>) -> Option<usize> {
        let holds = |k: usize| screen_of(schematic, k).items.iter().any(|item| ids.contains(&item.uuid()));
        if holds(self.current) { Some(self.current) } else { (0..self.entries.len()).find(|&k| holds(k)) }
    }

    pub fn first_of(&self, holding: &[usize]) -> Option<usize> {
        if holding.contains(&self.current) { Some(self.current) } else { holding.first().copied() }
    }

    pub fn page_order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.entries.len()).collect();
        order.sort_by(|&a, &b| compare_page_num(&self.entries[a].page, &self.entries[b].page));
        order
    }

    pub fn by_page(&self, step: isize) -> Option<usize> {
        let order = self.page_order();
        let at = order.iter().position(|&k| k == self.current)? as isize + step;
        usize::try_from(at).ok().and_then(|at| order.get(at).copied())
    }
}

fn sub_items(screen: &Screen, parts: Vec<PartHandles>) -> Vec<SubItem> {
    let pins = screen.items.iter().enumerate().filter_map(|(at, item)| match item {
        SchItem::Symbol(symbol) => Some(symbol.pins.iter().enumerate().map(move |(index, pin)| (at, index, pin))),
        _ => None,
    });
    let mut part_handles: HashMap<(usize, usize), &Vec<Handle>> = HashMap::new();
    for part in &parts {
        part_handles.entry((part.item, part.part as usize)).or_insert(&part.handles);
    }
    let pins: Vec<SubItem> = pins
        .flatten()
        .map(|(at, index, pin)| {
            let handles = part_handles.get(&(at, index)).map(|&handles| handles.clone()).unwrap_or_default();
            SubItem { id: pin.uuid, kind: "symbol pin", label: format!("Pin {}", pin.number), handles, cell: None, owner: at }
        })
        .collect();
    parts
        .into_iter()
        .filter_map(|part| {
            let (id, kind, label, cell) = match screen.items.get(part.item)? {
                SchItem::Sheet(sheet) => {
                    let pin = sheet.pins.get(part.part as usize)?;
                    (pin.uuid, "sheet pin", format!("Hierarchical Sheet Pin '{}'", pin.text.text), None)
                }
                SchItem::Table(table) => {
                    let cell = table.cells.get(part.part as usize)?;
                    let bounds = text_box_bbox(cell, 0);
                    (cell.uuid, "table cell", "Table Cell".to_owned(), Some((bounds.origin(), bounds.end())))
                }
                SchItem::Symbol(symbol) => {
                    let index = part.part.checked_sub(FIELD_PART_BASE)? as usize;
                    let field = symbol.fields.get(index)?;
                    (symbol_field_item_id(symbol.uuid, index), "symbol field", format!("Field {} of {}", field.display_name(), symbol.fields.iter().find(|f| f.id == FieldId::Reference).map_or("", |f| f.text.text.as_str())), None)
                }
                _ => return None,
            };
            Some(SubItem { id, kind, label, handles: part.handles, cell, owner: part.item })
        })
        .chain(pins)
        .collect()
}

pub fn box_of<'a>(scene: &Scene, handles: impl IntoIterator<Item = &'a Handle>) -> Option<(V2, V2)> {
    handles.into_iter().filter_map(|&h| scene.bounds(h)).reduce(join)
}

pub fn join((a0, a1): (V2, V2), (b0, b1): (V2, V2)) -> (V2, V2) {
    (V2::new(a0.x.min(b0.x), a0.y.min(b0.y)), V2::new(a1.x.max(b1.x), a1.y.max(b1.y)))
}

pub fn sheets_holding(schematic: &Schematic, ids: &HashSet<Kiid>) -> Vec<usize> {
    (0..schematic.hierarchy.len()).filter(|&k| screen_of(schematic, k).items.iter().any(|item| ids.contains(&item.uuid()))).collect()
}

fn screen_of(schematic: &Schematic, sheet: usize) -> &Screen {
    &schematic.screens[schematic.hierarchy[sheet].screen].screen
}

pub fn sheet_has_undefined_pins(schematic: &Schematic, sheets: &Sheets, id: Kiid) -> bool {
    let Some(sheet) = sheets.screen(schematic).sheets().find(|sheet| sheet.uuid == id) else { return false };
    let mut path = schematic.hierarchy[sheets.current].path.clone();
    path.0.push(id);
    let Some(child) = schematic.hierarchy.iter().position(|sheet_path| sheet_path.path == path) else { return false };
    let labels: Vec<&str> = screen_of(schematic, child)
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Hierarchical => Some(label.text.text.as_str()),
            _ => None,
        })
        .collect();
    sheet.pins.iter().any(|pin| !labels.contains(&pin.text.text.as_str()))
}

pub fn is_sheet(schematic: &Schematic, sheets: &Sheets, id: Kiid) -> bool {
    sheets.screen(schematic).sheets().any(|s| s.uuid == id)
}

impl State {
    pub fn toggle_appearance(&mut self, action: Action) -> bool {
        let cfg = &mut self.ui.eeschema;
        let flag = match action {
            Action::SchShowHiddenPins => &mut cfg.appearance_show_hidden_pins,
            Action::SchShowHiddenFields => &mut cfg.appearance_show_hidden_fields,
            Action::SchShowDirectiveLabels => &mut cfg.appearance_show_directive_labels,
            Action::SchShowErcWarnings => &mut cfg.appearance_show_erc_warnings,
            Action::SchShowErcErrors => &mut cfg.appearance_show_erc_errors,
            Action::SchShowErcExclusions => &mut cfg.appearance_show_erc_exclusions,
            Action::SchShowPinAltIcons => &mut cfg.appearance_show_pin_alt_icons,
            Action::SchShowOpVoltages => &mut cfg.appearance_show_op_voltages,
            Action::SchShowOpCurrents => &mut cfg.appearance_show_op_currents,
            Action::SchMarkSimExclusions => &mut cfg.appearance_mark_sim_exclusions,
            _ => return false,
        };
        *flag = !*flag;
        self.rebuild_sheet();
        true
    }

    pub fn checked(&self, action: Action) -> Option<bool> {
        let cfg = &self.ui.eeschema;
        Some(match action {
            Action::SchShowHiddenPins => cfg.appearance_show_hidden_pins,
            Action::SchShowHiddenFields => cfg.appearance_show_hidden_fields,
            Action::SchShowDirectiveLabels => cfg.appearance_show_directive_labels,
            Action::SchShowErcWarnings => cfg.appearance_show_erc_warnings,
            Action::SchShowErcErrors => cfg.appearance_show_erc_errors,
            Action::SchShowErcExclusions => cfg.appearance_show_erc_exclusions,
            Action::SchShowPinAltIcons => cfg.appearance_show_pin_alt_icons,
            Action::SchShowOpVoltages => cfg.appearance_show_op_voltages,
            Action::SchShowOpCurrents => cfg.appearance_show_op_currents,
            Action::SchMarkSimExclusions => cfg.appearance_mark_sim_exclusions,
            Action::AnnotateAuto => cfg.annotation_automatic,
            Action::LineModeFree => cfg.drawing_line_mode == 0,
            Action::LineMode90 => cfg.drawing_line_mode == 1,
            Action::LineMode45 => cfg.drawing_line_mode == 2,
            _ => return self.gerbview_checked(action).or_else(|| self.viewer3d_checked(action)).or_else(|| self.board_display_checked(action)),
        })
    }

    pub(super) fn cross_probe_net(&mut self) {
        if !self.ui.eeschema.base.params.cross_probing_auto_highlight {
            return;
        }
        let name = self.net.and_then(|code| self.doc.nets.iter().find(|n| n.code == code)).map(|n| n.name.clone()).unwrap_or_default();
        self.highlight_schematic_net(&name);
    }

    pub(super) fn highlight_schematic_net(&mut self, name: &str) {
        let (Some(engine), Some(sheets)) = (&self.engine, self.sheets.as_mut()) else { return };
        let Some(schematic) = engine.design().schematic.as_ref() else { return };
        let connection = if name.is_empty() { String::new() } else { cross_probe_connection(schematic, &sheets.settings, name) };
        if connection == sheets.highlighted {
            return;
        }
        sheets.highlight(schematic, connection);
        self.rebuild_sheet();
    }
}

#[cfg(test)]
pub(super) fn show_sheet_with(s: &mut State, wanted: fn(&Screen, &SchItem) -> bool) {
    s.set_view(View::Schematic);
    let schematic = s.engine.as_ref().and_then(|engine| engine.design().schematic.as_ref());
    let found = schematic.and_then(|schematic| {
        schematic.hierarchy.iter().position(|path| {
            let screen = &schematic.screens[path.screen].screen;
            screen.items.iter().any(|item| wanted(screen, item))
        })
    });
    if let Some(index) = found {
        s.go_to_sheet(index);
    }
}

pub(super) fn directive_scene(s: &mut State, hidden: bool) {
    s.set_view(View::Schematic);
    let Some(document) = super::palette::form::sheet_of(s).0 else {
        eprintln!("kelvin: scene set-up {}: no current sheet document", if hidden { "sheet-directive-hidden" } else { "sheet-directive" });
        return;
    };
    let wire = s.engine.as_ref().and_then(|engine| {
        let design = engine.design();
        let schematic = design.schematic.as_ref()?;
        let sheets = s.sheets.as_ref()?;
        sheets.screen(schematic).items.iter().find_map(|item| match item {
            kelvin_engine::sch::screen::SchItem::Line(line) if line.layer == kelvin_engine::sch::items::LineLayer::Wire => Some((line.start.x, line.start.y)),
            _ => None,
        })
    });
    let Some((x, y)) = wire else {
        eprintln!("kelvin: scene set-up {}: the sheet holds no wire for the directive label", if hidden { "sheet-directive-hidden" } else { "sheet-directive" });
        return;
    };
    s.engine_call(Call { command: "label.add".into(), args: serde_json::json!({ "document": document, "kind": "netclass_flag", "text": "Power", "at": [i64::from(x) * 100, i64::from(y) * 100] }) });
    let seeded = s.engine.as_ref().and_then(|engine| {
        let design = engine.design();
        let schematic = design.schematic.as_ref()?;
        let sheets = s.sheets.as_ref()?;
        let screen = sheets.screen(schematic);
        Some(screen.items.iter().any(|item| directive_label(screen, item)))
    }).unwrap_or(false);
    if !seeded {
        eprintln!("kelvin: scene set-up {}: the directive label was not added", if hidden { "sheet-directive-hidden" } else { "sheet-directive" });
        return;
    }
    s.probe_to(V2::new(x - 120_000, y - 120_000), V2::new(x + 280_000, y + 120_000), false);
    if hidden {
        s.run(Action::SchShowDirectiveLabels);
    }
}

pub(super) fn alt_pins_scene(s: &mut State, shown: bool) {
    s.set_view(View::Schematic);
    let name = if shown { "sheet-alt-icons" } else { "sheet-alt-icons-off" };
    let Some(document) = super::palette::form::sheet_of(s).0 else {
        eprintln!("kelvin: scene set-up {name}: no current sheet document");
        return;
    };
    s.engine_call(Call { command: "symbol.place".into(), args: serde_json::json!({ "document": document, "lib_id": "Analog_ADC:AD7380-4", "at": [15_000_000, 12_700_000], "annotate": false }) });
    let at = s.engine.as_ref().and_then(|engine| {
        let design = engine.design();
        let schematic = design.schematic.as_ref()?;
        let sheets = s.sheets.as_ref()?;
        sheets.screen(schematic).items.iter().find_map(|item| match item {
            kelvin_engine::sch::screen::SchItem::Symbol(symbol) if symbol.lib_id.format() == "Analog_ADC:AD7380-4" => Some(symbol.position),
            _ => None,
        })
    });
    match at {
        Some(position) => s.probe_to(V2::new(position.x - 200_000, position.y - 200_000), V2::new(position.x + 400_000, position.y + 300_000), false),
        None => eprintln!("kelvin: scene set-up {name}: the AD7380-4 symbol was not placed"),
    }
    let seeded = s.engine.as_ref().and_then(|engine| {
        let design = engine.design();
        let schematic = design.schematic.as_ref()?;
        let sheets = s.sheets.as_ref()?;
        let screen = sheets.screen(schematic);
        Some(screen.items.iter().any(|item| alternate_pins(screen, item)))
    }).unwrap_or(false);
    if !seeded {
        eprintln!("kelvin: scene set-up {name}: no symbol with alternate pins is on the sheet");
    }
    if s.ui.eeschema.appearance_show_pin_alt_icons != shown {
        s.run(Action::SchShowPinAltIcons);
    }
}

pub(super) fn directive_label(_: &Screen, item: &SchItem) -> bool {
    matches!(item, SchItem::Label(label) if label.kind == LabelKind::Directive)
}

pub(super) fn alternate_pins(screen: &Screen, item: &SchItem) -> bool {
    let SchItem::Symbol(symbol) = item else { return false };
    let lib = screen.lib_symbols.get(&symbol.sch_symbol_library_name());
    lib.is_some_and(|lib| lib.items.iter().any(|lib_item| matches!(lib_item, LibItem::Pin(pin) if !pin.alternates.is_empty())))
}

pub(super) fn sim_exclusion_scene(s: &mut State, marked: bool) {
    s.set_view(View::Schematic);
    if !marked {
        s.run(Action::SchMarkSimExclusions);
    }
    let Some(sheets) = s.sheets.as_ref() else { return };
    let shown: HashSet<Kiid> = sheets.items.iter().map(|item| item.uuid).collect();
    let mut groups: Vec<(&kelvin_engine::sch::common::LibId, Vec<Kiid>)> = Vec::new();
    let Some(design) = s.engine.as_ref().map(|engine| engine.design()) else { return };
    for doc in design.documents().into_iter().filter(|doc| matches!(doc, DocId::Screen(_))) {
        for item in &design.screen(doc).items {
            let SchItem::Symbol(symbol) = item else { continue };
            if !symbol.excluded_from_sim || !shown.contains(&symbol.uuid) {
                continue;
            }
            match groups.iter_mut().find(|(lib_id, _)| **lib_id == symbol.lib_id) {
                Some((_, ids)) => ids.push(symbol.uuid),
                None => groups.push((&symbol.lib_id, vec![symbol.uuid])),
            }
        }
    }
    let Some(ids) = groups.into_iter().map(|(_, ids)| ids).reduce(|best, next| if next.len() > best.len() { next } else { best }) else { return };
    s.set_selection(ids.into_iter().collect());
    if let Some((lo, hi)) = s.selection_bounds() {
        let margin = (hi.x - lo.x).max(hi.y - lo.y) / 4;
        s.probe_to(V2::new(lo.x - margin, lo.y - margin), V2::new(hi.x + margin, hi.y + margin), false);
    }
    s.set_selection(HashSet::new());
}

pub fn scene_inside(s: &mut State, cell: bool) {
    use kelvin_engine::core::Call;
    use serde_json::json;
    s.set_view(View::Schematic);
    let Some(document) = s.engine.as_ref().and_then(|engine| {
        let schematic = engine.design().schematic();
        let current = schematic.hierarchy.first()?.screen;
        Some(schematic.screens[current].file.file_name()?.to_string_lossy().into_owned())
    }) else {
        return;
    };
    s.engine_call(Call {
        command: "sheet.add".into(),
        args: json!({ "document": document, "name": "Power", "file": "power.kicad_sch", "at": [12_700_000, 12_700_000], "size": [25_400_000, 25_400_000] }),
    });
    let Some(sheet) = s.engine.as_ref().and_then(|engine| {
        engine.design().schematic().screens.iter().flat_map(|loaded| loaded.screen.items.iter()).find_map(|item| match item {
            SchItem::Sheet(sheet) if sheet.name() == "Power" => Some(sheet.uuid),
            _ => None,
        })
    }) else {
        return;
    };
    for (name, shape) in [("VIN", "input"), ("VOUT", "output")] {
        s.engine_call(Call { command: "sheet_pin.add".into(), args: json!({ "sheet": sheet.to_string(), "name": name, "side": "left", "shape": shape }) });
    }
    s.engine_call(Call {
        command: "table.add".into(),
        args: json!({ "document": document, "start": [50_800_000, 76_200_000], "end": [101_600_000, 101_600_000], "cells": ["Rail", "Volts", "VIN", "12", "VOUT", "5"] }),
    });
    let picked = s.sheets.as_ref().and_then(|sheets| {
        let screen = sheets.screen(s.engine.as_ref()?.design().schematic());
        let id = if cell {
            screen.items.iter().find_map(|item| if let SchItem::Table(table) = item { table.cells.get(4).map(|cell| cell.uuid) } else { None })
        } else {
            screen.items.iter().find_map(|item| if let SchItem::Sheet(sheet) = item { sheet.pins.first().map(|pin| pin.uuid) } else { None })
        };
        id
    });
    if let Some(id) = picked {
        s.set_selection(std::iter::once(id).collect());
        s.zoom_to_selection(false);
    }
    s.ui.toasts.clear();
}
