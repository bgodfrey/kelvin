// Port of KiCad 10.0.8 eeschema/tools/sch_edit_tool.cpp (Rotate, Mirror, AutoplaceFields), with
// AUTOPLACER::getDrawableArea and getPossibleCollisions (eeschema/autoplace_fields.cpp), with EDA_DRAW_FRAME::GetNearestHalfGridPosition
// (common/eda_draw_frame.cpp), SELECTION::GetCenter and GetBoundingBox (common/tool/selection.cpp), SCH_GROUP::Rotate,
// MirrorHorizontally, MirrorVertically, Move and GetBoundingBox (eeschema/sch_group.cpp), SCH_TABLE::GetCenter and Move
// (eeschema/sch_table.cpp), and SCH_SHEET::GetNoConnects and GetRotationCenter (eeschema/sch_sheet.cpp).

use std::collections::{HashMap, HashSet};

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::shape::FlipDirection;
use crate::geom::util::ki_round;
use crate::geom::V2L;
use crate::kiid::Kiid;
use crate::sch::LibSymbol;
use crate::drawing_sheet::PageInfo;
use crate::sch::autoplace_fields::{AutoplaceAlgo, AutoplaceOptions, ScreenItemBox, autoplace_fields};
use crate::sch::bounding_box::{self as bbox, DrawingSettings};
use crate::sch::common::unescape_string;
use crate::sch::connectivity::design::Design as TextResolver;
use crate::sch::field::{Field, symbol_field_item_id};
use crate::sch::format::{IU_PER_MILS, IU_PER_MM, mils_to_iu};
use crate::sch::items::{NoConnect, Table};
use crate::sch::label::Label;
use crate::sch::lib_symbol::LibItem;
use crate::sch::screen::{SchItem, Screen};
use crate::sch::sheet::Sheet;
use crate::sch::symbol::{SYM_MIRROR_X, SYM_MIRROR_Y, Symbol};
use crate::sch::transform as tf;
use crate::sch::wires;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::{CommandError, sch_create, sch_item, sch_wire};

pub(super) const ITEM_ROTATE: CommandDef = CommandDef {
    name: "item.rotate",
    effects: &[],
    title: "Rotate items",
    description: "Rotates schematic items by 90 degrees as KiCad's rotate does: one symbol, wire, or junction turns \
                  about its anchor, one text or label turns in place, one sheet pin moves around its sheet, and any \
                  other single item, or several items, turn about the half-grid point nearest their centre. Symbols \
                  with autoplaced fields get them placed again, no-connect flags follow their sheet pins, wires that \
                  an item now shorts are trimmed, junctions are added, and the wires are cleaned up. An image turns its pixels with it; KiCad's Rotate action hands the image the direction as its counterclockwise flag, so a clockwise turn of one image is counterclockwise.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The items or sheet pins to rotate, all on one sheet.").required(),
        ArgDef::new("clockwise", ArgKind::Bool, "Turn clockwise; false turns counterclockwise.").default("false"),
        ArgDef::new("autoplace_fields", ArgKind::Bool, "Re-place fields of turned symbols that have autoplaced fields; false leaves them where the turn put them.").default("true"),
        ArgDef::new("center", ArgKind::Point, "Point [x, y] in nanometres, a multiple of 100, to turn about: used by symbols, junctions, no-connects, bus entries, shapes, rule areas, text boxes, images and multi-item selections. A single text, label, line, sheet, sheet pin, table or group ignores it. Omitted: a single connectable item turns about its anchor, anything else about the half-grid point nearest the centre."),
    ],
    kicad_actions: &["eeschema.InteractiveEdit.rotateCCW", "eeschema.InteractiveEdit.rotateCW"],
    run: item_rotate,
};

pub(super) const ITEM_MIRROR: CommandDef = CommandDef {
    name: "item.mirror",
    effects: &[],
    title: "Mirror items",
    description: "Mirrors schematic items as KiCad's mirror does: one symbol gets the mirrored orientation in place, \
                  one text or label flips its justification, one sheet pin moves to the other side of its sheet, one \
                  sheet flips about the half-grid point nearest its centre, and any other single item flips about its \
                  own position; several items flip about the half-grid point nearest their centre. A table does not \
                  change. When a connectable item moved, wires are trimmed, junctions added, and wires cleaned up. \
                  An image mirrors its pixels.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The items or sheet pins to mirror, all on one sheet.").required(),
        ArgDef::new("flip", ArgKind::Text, "left_right mirrors the X coordinates; top_bottom mirrors the Y coordinates.")
            .values(&["left_right", "top_bottom"])
            .required(),
    ],
    kicad_actions: &["eeschema.InteractiveEdit.mirrorH", "eeschema.InteractiveEdit.mirrorV"],
    run: item_mirror,
};

pub(super) const ITEM_AUTOPLACE_FIELDS: CommandDef = CommandDef {
    name: "item.autoplace_fields",
    effects: &[],
    title: "Autoplace fields",
    description: "Places the fields of symbols, sheets, and labels again, as KiCad's Autoplace Fields command (key O)                   does. A symbol's fields go to the side of its body that collides with no item of the sheet and stays                   inside the drawing sheet's border, else to the side with the fewest pins, and fit between horizontal                   wires; a sheet's name goes above it and its file name below; a label's fields go along it. A sheet                   pin stands for its sheet. Other items are ignored. The fields stay autoplaced after later edits.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The symbols, sheets, labels, and sheet pins, all on one sheet.").required(),
        ArgDef::new("allow_rejustify", ArgKind::Bool, "Allow placement to change symbol field justification; affects symbols only.").default("true"),
        ArgDef::new("align_to_grid", ArgKind::Bool, "Snap autoplaced symbol fields to the 50 mil (1270000 nm) grid; affects symbols only.").default("true"),
    ],
    kicad_actions: &["eeschema.InteractiveEdit.autoplaceFields"],
    run: item_autoplace_fields,
};

pub(super) fn grid() -> i32 {
    mils_to_iu(50.0)
}

pub(super) fn nearest_half_grid(point: V2) -> V2 {
    let size = f64::from(grid()) / 2.0;
    let x = ki_round(f64::from(point.x) / size);
    let y = ki_round(f64::from(point.y) / size);
    V2::new(ki_round(f64::from(x) * size), ki_round(f64::from(y) * size))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    Item(Kiid),
    SheetPin { sheet: Kiid, pin: Kiid },
}

pub(super) fn selection(commit: &Commit, ids: &[Kiid]) -> Result<(DocId, Vec<Target>), CommandError> {
    selection_in(commit.design(), ids)
}

pub(super) fn selection_in(design: &Design, ids: &[Kiid]) -> Result<(DocId, Vec<Target>), CommandError> {
    let mut doc = None;
    let mut targets: Vec<Target> = Vec::new();
    for &id in ids {
        let (found, target) = match design.find_one(id) {
            Ok((found, _)) => (found, Target::Item(id)),
            Err(CommandError::InsideItem { parent, .. }) => {
                let (found, _) = design.find_one(parent)?;
                let is_pin = matches!(found, DocId::Screen(_))
                    && matches!(screen_item(design.screen(found), parent), Some(SchItem::Sheet(sheet)) if sheet.pins.iter().any(|pin| pin.uuid == id));
                if !is_pin {
                    return Err(CommandError::InsideItem { id, parent });
                }
                (found, Target::SheetPin { sheet: parent, pin: id })
            }
            Err(error) => return Err(error),
        };
        if !matches!(found, DocId::Screen(_)) {
            return Err(CommandError::argument("ids", format!("{id} is not a schematic item; use a board command, or a footprint_item command for a library footprint")));
        }
        if doc.is_some_and(|doc| doc != found) {
            return Err(CommandError::bad_argument("ids", "the items are on more than one sheet"));
        }
        doc = Some(found);
        if !targets.contains(&target) {
            targets.push(target);
        }
    }
    let doc = doc.ok_or_else(|| CommandError::bad_argument("ids", "no item is given"))?;
    let in_selected_group = |mut id: Kiid| {
        while let Some(group) = design.parent_group(doc, id) {
            if targets.contains(&Target::Item(group)) {
                return true;
            }
            id = group;
        }
        false
    };
    let kept = targets.iter().copied().filter(|target| !matches!(target, Target::Item(id) if in_selected_group(*id))).collect();
    Ok((doc, kept))
}

fn screen_item(screen: &Screen, id: Kiid) -> Option<&SchItem> {
    screen.items.iter().find(|item| item.uuid() == id)
}

pub fn group_boxes(design: &Design, sheet: usize) -> Vec<(Kiid, Box2I)> {
    let work = Work::on_sheet(design, sheet);
    work.screen().items.iter().filter(|item| matches!(item, SchItem::Group(_))).map(|group| (group.uuid(), work.bbox(group))).collect()
}

pub fn item_boxes(design: &Design, sheet: usize, ids: &HashSet<Kiid>) -> HashMap<Kiid, Box2I> {
    let work = Work::on_sheet(design, sheet);
    let mut boxes = HashMap::new();
    for item in &work.screen().items {
        if ids.contains(&item.uuid()) {
            boxes.insert(item.uuid(), work.bbox(item));
        }
        match item {
            SchItem::Symbol(symbol) => {
                let lib = work.lib(symbol);
                for pin in symbol.pins.iter().filter(|pin| ids.contains(&pin.uuid)) {
                    if let Some((lib, own)) = lib.and_then(|lib| Some((lib, lib.items.get(pin.lib_pin?)?)))
                        && let LibItem::Pin(own) = own
                    {
                        boxes.insert(pin.uuid, bbox::symbol_pin_bbox(symbol, lib, own));
                    }
                }
                for (index, field) in symbol.fields.iter().enumerate() {
                    let id = symbol_field_item_id(symbol.uuid, index);
                    if ids.contains(&id) {
                        boxes.insert(id, bbox::symbol_field_bbox(symbol, field, &work.symbol_field(symbol, field)));
                    }
                }
            }
            SchItem::Sheet(sheet) => {
                let mut whole = bbox::sheet_body_bbox(sheet, work.settings());
                for field in sheet.fields.iter().filter(|field| field.text.visible) {
                    whole.merge(&bbox::sheet_field_bbox(sheet, field, &work.field(field)));
                }
                for pin in &sheet.pins {
                    let own = bbox::sheet_pin_bbox(pin, work.settings());
                    whole.merge(&own);
                    if ids.contains(&pin.uuid) {
                        boxes.insert(pin.uuid, own);
                    }
                }
                if ids.contains(&sheet.uuid) {
                    boxes.insert(sheet.uuid, whole);
                }
            }
            _ => {}
        }
    }
    boxes
}

fn resolved_text(texts: &TextResolver, sheet: Option<usize>, text: &str) -> String {
    let text = unescape_string(text);
    match sheet {
        Some(sheet) => texts.field_shown_text(&text, sheet),
        None => text,
    }
}

pub(super) fn label_bbox(texts: &TextResolver, sheet: Option<usize>, label: &Label, settings: &DrawingSettings) -> Box2I {
    let text = |value: &str| resolved_text(texts, sheet, value);
    bbox::label_bbox(label, &text(&label.text.text), settings, &|field| bbox::field_shown_text(field, &text(&field.text.text)))
}

pub(super) struct Work<'a> {
    design: &'a Design,
    doc: DocId,
    screen_index: usize,
    texts: TextResolver<'a>,
    sheet: Option<usize>,
    pub(super) edited: Vec<SchItem>,
}

impl<'a> Work<'a> {
    pub(super) fn new(design: &'a Design, doc: DocId) -> Work<'a> {
        let DocId::Screen(screen_index) = doc else { unreachable!("a selection is on a screen") };
        let sheet = design.schematic().hierarchy.iter().position(|path| path.screen == screen_index);
        Work::at(design, screen_index, sheet)
    }

    pub(super) fn on_sheet(design: &'a Design, sheet: usize) -> Work<'a> {
        let screen_index = design.schematic().hierarchy[sheet].screen;
        Work::at(design, screen_index, Some(sheet))
    }

    fn at(design: &'a Design, screen_index: usize, sheet: Option<usize>) -> Work<'a> {
        let texts = TextResolver::new(design.schematic(), Vec::new(), design.text_vars.clone());
        Work { design, doc: DocId::Screen(screen_index), screen_index, texts, sheet, edited: Vec::new() }
    }

    fn screen(&self) -> &'a Screen {
        self.design.screen(self.doc)
    }

    fn settings(&self) -> &'a DrawingSettings {
        &self.design.drawing
    }

    pub(super) fn get(&self, id: Kiid) -> Option<SchItem> {
        self.edited.iter().find(|item| item.uuid() == id).or_else(|| screen_item(self.screen(), id)).cloned()
    }

    pub(super) fn put(&mut self, item: SchItem) {
        match self.edited.iter_mut().find(|edited| edited.uuid() == item.uuid()) {
            Some(edited) => *edited = item,
            None => self.edited.push(item),
        }
    }

    fn lib(&self, symbol: &Symbol) -> Option<&'a LibSymbol> {
        self.screen().lib_symbols.get(&symbol.sch_symbol_library_name())
    }

    pub(super) fn text(&self, text: &str) -> String {
        resolved_text(&self.texts, self.sheet, text)
    }

    fn field(&self, field: &Field) -> String {
        bbox::field_shown_text(field, &self.text(&field.text.text))
    }

    fn symbol_field(&self, symbol: &Symbol, field: &Field) -> String {
        let resolved = match self.sheet {
            Some(sheet) => self.texts.symbol_field_text(self.screen_index, symbol, field, sheet),
            None => field.text.text.clone(),
        };
        bbox::field_shown_text(field, &resolved)
    }

    pub(super) fn bbox(&self, item: &SchItem) -> Box2I {
        let settings = self.settings();
        let max_error = settings.max_error;
        match item {
            SchItem::Symbol(symbol) => bbox::symbol_bbox(symbol, self.lib(symbol), max_error, &|field| self.symbol_field(symbol, field)),
            SchItem::Bitmap(bitmap) => bbox::bitmap_bbox(bitmap),
            SchItem::Sheet(sheet) => bbox::sheet_bbox(sheet, settings, &|field| self.field(field)),
            SchItem::Junction(junction) => bbox::junction_bbox(junction, settings),
            SchItem::NoConnect(no_connect) => bbox::no_connect_bbox(no_connect, settings),
            SchItem::BusEntry(entry) => bbox::bus_entry_bbox(entry, settings),
            SchItem::Line(line) => bbox::line_bbox(line, settings),
            SchItem::Shape(shape) => bbox::shape_bbox(shape, max_error),
            SchItem::RuleArea(area) => bbox::shape_bbox(&area.polyline, max_error),
            SchItem::Text(text) => bbox::text_bbox(&text.text, &self.text(&text.text.text)),
            SchItem::Label(label) => label_bbox(&self.texts, self.sheet, label, settings),
            SchItem::TextBox(text_box) => bbox::text_box_bbox(text_box, max_error),
            SchItem::Table(table) => bbox::table_bbox(table, max_error),
            SchItem::Group(group) => {
                let mut bbox = Box2I::default();
                for member in group.members.iter().filter_map(|&member| self.get(member)) {
                    bbox.merge(&self.bbox(&member));
                }
                let margin = mils_to_iu(10.0);
                bbox.inflate(margin, margin);
                bbox
            }
        }
    }

    fn target_bbox(&self, target: Target) -> Box2I {
        match target {
            Target::Item(id) => self.get(id).map_or_else(Box2I::default, |item| self.bbox(&item)),
            Target::SheetPin { sheet, pin } => match self.get(sheet) {
                Some(SchItem::Sheet(sheet)) => sheet.pins.iter().find(|p| p.uuid == pin).map_or_else(Box2I::default, |pin| bbox::sheet_pin_bbox(pin, self.settings())),
                _ => Box2I::default(),
            },
        }
    }

    fn sheet(&self, id: Kiid) -> Sheet {
        match self.get(id) {
            Some(SchItem::Sheet(sheet)) => sheet,
            _ => unreachable!("a selected sheet pin belongs to a sheet"),
        }
    }

    fn no_connects_at(&self, point: V2) -> Vec<Kiid> {
        let probe = Box2I::new(point, V2L::new(0, 0));
        self.screen()
            .items
            .iter()
            .filter_map(|item| match item {
                SchItem::NoConnect(no_connect) if bbox::no_connect_bbox(no_connect, self.settings()).intersects(&probe) => Some(no_connect.uuid),
                _ => None,
            })
            .collect()
    }

    fn sheet_no_connects(&self, sheet: &Sheet) -> Vec<(Kiid, Kiid, Kiid)> {
        let mut found = Vec::new();
        for pin in &sheet.pins {
            for no_connect in self.no_connects_at(pin.text.pos) {
                insert_no_connect(&mut found, (sheet.uuid, pin.uuid, no_connect));
            }
        }
        found
    }

    fn pin_no_connects(&self, sheet: Kiid, pin: Kiid, found: &mut Vec<(Kiid, Kiid, Kiid)>) {
        let at = self.sheet(sheet).pins.iter().find(|p| p.uuid == pin).map(|p| p.text.pos);
        for no_connect in at.map(|at| self.no_connects_at(at)).unwrap_or_default() {
            insert_no_connect(found, (sheet, pin, no_connect));
        }
    }
}

fn insert_no_connect(found: &mut Vec<(Kiid, Kiid, Kiid)>, entry: (Kiid, Kiid, Kiid)) {
    match found.iter_mut().find(|(_, pin, _)| *pin == entry.1) {
        Some(slot) => *slot = entry,
        None => found.push(entry),
    }
}

fn bitmap_refused() -> CommandError {
    CommandError::Refused("the pixels of the image cannot be read".to_string())
}

fn rotate(work: &mut Work, id: Kiid, centre: V2, ccw: bool) -> Result<(), CommandError> {
    let Some(mut item) = work.get(id) else { return Ok(()) };
    let settings = work.settings();
    match &mut item {
        SchItem::Symbol(symbol) => tf::symbol_rotate(symbol, centre, ccw),
        SchItem::Bitmap(bitmap) => {
            if !bitmap.rotate(centre, ccw) {
                return Err(bitmap_refused());
            }
        }
        SchItem::Sheet(sheet) => tf::sheet_rotate(sheet, centre, ccw, settings),
        SchItem::Junction(junction) => tf::point_rotate(&mut junction.position, centre, ccw),
        SchItem::NoConnect(no_connect) => tf::point_rotate(&mut no_connect.position, centre, ccw),
        SchItem::BusEntry(entry) => tf::bus_entry_rotate(entry, centre, ccw),
        SchItem::Line(line) => tf::line_rotate(line, centre, ccw, true, true),
        SchItem::Shape(shape) => tf::shape_rotate(shape, centre, ccw),
        SchItem::RuleArea(area) => tf::shape_rotate(&mut area.polyline, centre, ccw),
        SchItem::Text(text) => tf::text_rotate(&mut text.text, centre, ccw),
        SchItem::Label(label) => {
            let shown = work.text(&label.text.text);
            tf::label_rotate(label, centre, ccw, &shown, settings);
        }
        SchItem::TextBox(text_box) => tf::text_box_rotate(text_box, centre, ccw),
        SchItem::Table(table) => tf::table_rotate(table, centre, ccw),
        SchItem::Group(group) => {
            for member in group.members.clone() {
                rotate(work, member, centre, ccw)?;
            }
            return Ok(());
        }
    }
    work.put(item);
    Ok(())
}

fn mirror(work: &mut Work, id: Kiid, centre: i32, direction: FlipDirection) -> Result<(), CommandError> {
    let Some(mut item) = work.get(id) else { return Ok(()) };
    match &mut item {
        SchItem::Symbol(symbol) => tf::symbol_mirror(symbol, centre, direction),
        SchItem::Bitmap(bitmap) => {
            if !bitmap.mirror(centre, direction) {
                return Err(bitmap_refused());
            }
        }
        SchItem::Sheet(sheet) => tf::sheet_mirror(sheet, centre, direction),
        SchItem::Junction(junction) => tf::point_mirror(&mut junction.position, centre, direction),
        SchItem::NoConnect(no_connect) => tf::point_mirror(&mut no_connect.position, centre, direction),
        SchItem::BusEntry(entry) => tf::bus_entry_mirror(entry, centre, direction),
        SchItem::Line(line) => tf::line_mirror(line, centre, direction, true, true),
        SchItem::Shape(shape) => tf::shape_mirror(shape, centre, direction),
        SchItem::RuleArea(area) => tf::shape_mirror(&mut area.polyline, centre, direction),
        SchItem::Text(text) => tf::text_mirror(&mut text.text, centre, direction),
        SchItem::Label(label) => tf::label_mirror(label, centre, direction),
        SchItem::TextBox(text_box) => tf::text_box_mirror(text_box, centre, direction),
        SchItem::Table(_) => return Ok(()),
        SchItem::Group(group) => {
            for member in group.members.clone() {
                mirror(work, member, centre, direction)?;
            }
            return Ok(());
        }
    }
    work.put(item);
    Ok(())
}

pub(super) fn move_by(work: &mut Work, id: Kiid, delta: V2) {
    let Some(mut item) = work.get(id) else { return };
    if let SchItem::Group(group) = &item {
        for member in group.members.clone() {
            move_by(work, member, delta);
        }
        return;
    }
    sch_item::move_item(&mut item, delta);
    work.put(item);
}

fn table_center(table: &Table) -> V2 {
    let mut bbox = Box2I::default();
    for cell in &table.cells {
        bbox.merge_point(cell.start);
        bbox.merge_point(cell.end);
    }
    bbox.center()
}

fn current_table(work: &Work, id: Kiid) -> Table {
    match work.get(id) {
        Some(SchItem::Table(table)) => table,
        _ => unreachable!("the item is a table"),
    }
}

fn is_text_target(work: &Work, target: Target) -> bool {
    match target {
        Target::SheetPin { .. } => true,
        Target::Item(id) => matches!(work.get(id), Some(SchItem::Text(_) | SchItem::Label(_))),
    }
}

fn selection_center(work: &Work, targets: &[Target]) -> V2 {
    if targets.iter().all(|&target| is_text_target(work, target)) {
        let mut sum = (0i64, 0i64);
        for &target in targets {
            let position = match target {
                Target::SheetPin { sheet, pin } => work.sheet(sheet).pins.iter().find(|p| p.uuid == pin).map_or(V2::ZERO, |p| p.text.pos),
                Target::Item(id) => work.get(id).and_then(|item| sch_item::position(&item)).unwrap_or(V2::ZERO),
            };
            sum.0 += i64::from(position.x);
            sum.1 += i64::from(position.y);
        }
        let count = targets.len() as f64;
        return V2::new(ki_round(sum.0 as f64 / count), ki_round(sum.1 as f64 / count));
    }
    let mut bbox = Box2I::default();
    for &target in targets.iter().filter(|&&target| !is_text_target(work, target)) {
        bbox.merge(&work.target_bbox(target));
    }
    bbox.center()
}

fn selected_symbols(work: &Work, targets: &[Target]) -> Vec<Kiid> {
    fn collect(work: &Work, id: Kiid, out: &mut Vec<Kiid>) {
        match work.get(id) {
            Some(SchItem::Symbol(_)) => out.push(id),
            Some(SchItem::Group(group)) => group.members.iter().for_each(|&member| collect(work, member, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for target in targets {
        if let Target::Item(id) = *target {
            collect(work, id, &mut out);
        }
    }
    out
}

fn autoplace_symbol(work: &mut Work, id: Kiid) {
    let Some(SchItem::Symbol(mut symbol)) = work.get(id) else { return };
    if !symbol.fields_autoplaced {
        return;
    }
    autoplace(work, &mut symbol, AutoplaceAlgo::Auto, work.design.autoplace_options);
    work.put(SchItem::Symbol(symbol));
}

pub(super) fn autoplace_placed_symbol(design: &Design, doc: DocId, symbol: &mut Symbol) {
    autoplace(&Work::new(design, doc), symbol, AutoplaceAlgo::Auto, design.autoplace_options);
}

pub(super) fn autoplace_placed_label(design: &Design, doc: DocId, label: &mut Label) {
    let work = Work::new(design, doc);
    let shown = work.text(&label.text.text);
    tf::label_autoplace_fields(label, &shown, work.settings());
}

fn drawable_area(work: &Work) -> Box2I {
    let page = &work.screen().page;
    let page = PageInfo::new(page.page_type, page.portrait, (page.width_mils, page.height_mils));
    let sheet = &work.design.drawing_sheet;
    let mm = |value: f64| ki_round(value * IU_PER_MM);
    let mut area = Box2I::default();
    area.set_origin(V2::new(mm(sheet.left_margin), mm(sheet.top_margin)));
    area.set_end(V2::new((page.width_mils * IU_PER_MILS) as i32 - mm(sheet.right_margin), (page.height_mils * IU_PER_MILS) as i32 - mm(sheet.bottom_margin)));
    area
}

fn possible_colliders(work: &Work, symbol: &Symbol) -> Vec<ScreenItemBox> {
    let max_error = work.settings().max_error;
    work.screen()
        .items
        .iter()
        .filter(|item| item.uuid() != symbol.uuid)
        .filter_map(|item| work.get(item.uuid()))
        .map(|item| {
            let bbox = work.bbox(&item);
            match &item {
                SchItem::Symbol(other) => ScreenItemBox {
                    bbox,
                    collision_box: bbox::symbol_body_bbox(other, work.lib(other), true, max_error),
                    line: None,
                    field_boxes: other
                        .fields
                        .iter()
                        .filter(|field| field.text.visible && !field.text.text.is_empty())
                        .map(|field| bbox::symbol_field_bbox(other, field, &work.symbol_field(other, field)))
                        .collect(),
                },
                SchItem::Line(line) => ScreenItemBox { bbox, collision_box: bbox, line: Some((line.start, line.end)), field_boxes: Vec::new() },
                _ => ScreenItemBox { bbox, collision_box: bbox, line: None, field_boxes: Vec::new() },
            }
        })
        .collect()
}

fn autoplace(work: &Work, symbol: &mut Symbol, algo: AutoplaceAlgo, options: AutoplaceOptions) {
    let shown: Vec<(Field, String)> = symbol.fields.iter().map(|field| (field.clone(), work.symbol_field(symbol, field))).collect();
    let lookup = |field: &Field| {
        shown.iter().find(|(known, _)| known.id == field.id && known.name == field.name).map_or_else(String::new, |(_, text)| text.clone())
    };
    let is_power = sch_create::shown_reference(work.design, work.doc, symbol).starts_with('#');
    let lib = work.lib(symbol);
    let unit = symbol.unit;
    let (screen, area) = match algo {
        AutoplaceAlgo::Manual => (possible_colliders(work, symbol), drawable_area(work)),
        AutoplaceAlgo::Auto => (Vec::new(), Box2I::default()),
    };
    autoplace_fields(symbol, lib, unit, is_power, algo, &lookup, &screen, area, work.settings(), options);
}

fn item_autoplace_fields(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let (doc, targets) = selection(commit, args.ids("ids"))?;
    let options = AutoplaceOptions { allow_rejustify: args.opt_bool("allow_rejustify").unwrap_or(true), align_to_grid: args.opt_bool("align_to_grid").unwrap_or(true) };
    let mut work = Work::new(commit.design(), doc);
    for target in targets {
        let id = match target {
            Target::Item(id) => id,
            Target::SheetPin { sheet, .. } => sheet,
        };
        match work.get(id) {
            Some(SchItem::Symbol(mut symbol)) => {
                autoplace(&work, &mut symbol, AutoplaceAlgo::Manual, options);
                work.put(SchItem::Symbol(symbol));
            }
            Some(SchItem::Sheet(mut sheet)) => {
                tf::sheet_autoplace_fields(&mut sheet, work.settings());
                work.put(SchItem::Sheet(sheet));
            }
            Some(SchItem::Label(mut label)) => {
                let shown = work.text(&label.text.text);
                tf::label_autoplace_fields(&mut label, &shown, work.settings());
                work.put(SchItem::Label(label));
            }
            _ => {}
        }
    }
    let edited = std::mem::take(&mut work.edited);
    apply(commit, doc, edited)
}

pub(super) fn apply(commit: &mut Commit, doc: DocId, edited: Vec<SchItem>) -> Result<(), CommandError> {
    for item in edited {
        let id = item.uuid();
        commit.modify(doc, id, |slot| *slot = Item::Sch(item))?;
    }
    Ok(())
}

fn follow_sheet_pins(commit: &mut Commit, doc: DocId, no_connects: &[(Kiid, Kiid, Kiid)]) -> Result<(), CommandError> {
    for &(sheet, pin, no_connect) in no_connects {
        let screen = commit.design().screen(doc);
        let Some(SchItem::Sheet(sheet)) = screen_item(screen, sheet) else { continue };
        let Some(at) = sheet.pins.iter().find(|p| p.uuid == pin).map(|p| p.text.pos) else { continue };
        if matches!(screen_item(screen, no_connect), Some(SchItem::NoConnect(flag)) if flag.position != at) {
            commit.modify(doc, no_connect, |item| {
                if let Item::Sch(SchItem::NoConnect(NoConnect { position, .. })) = item {
                    *position = at;
                }
            })?;
        }
    }
    Ok(())
}

pub(super) fn clean_up_selection(commit: &mut Commit, doc: DocId, targets: &[Target]) -> Result<(), CommandError> {
    let screen = commit.design().screen(doc);
    let mut points = Vec::new();
    let mut ids = Vec::new();
    for &target in targets {
        match target {
            Target::Item(id) => {
                ids.push(id);
                if let Some(item) = screen_item(screen, id).filter(|item| wires::is_connectable(item) && !matches!(item, SchItem::Line(_))) {
                    points.push(wires::connection_points(item, &screen.lib_symbols));
                }
            }
            Target::SheetPin { sheet, pin } => {
                ids.push(sheet);
                if let Some(SchItem::Sheet(sheet)) = screen_item(screen, sheet) {
                    points.extend(sheet.pins.iter().filter(|p| p.uuid == pin).map(|p| vec![p.text.pos]));
                }
            }
        }
    }
    sch_create::trim_overlapping_wires(commit, doc, &points)?;
    let with_members: Vec<Kiid> = commit.expand_groups(&ids)?.into_iter().map(|(_, id)| id).collect();
    sch_create::add_junctions_if_needed(commit, doc, &with_members)?;
    sch_wire::clean_up(commit, doc)
}

fn promote_table_cells(commit: &Commit, ids: &[Kiid]) -> Vec<Kiid> {
    let design = commit.design();
    let mut promoted: Vec<Kiid> = Vec::new();
    for &id in ids {
        let table = match design.find_one(id) {
            Err(CommandError::InsideItem { parent, .. }) => commit
                .find(parent)
                .ok()
                .filter(|found| matches!(found, DocId::Screen(_)))
                .filter(|found| matches!(screen_item(design.screen(*found), parent), Some(SchItem::Table(table)) if table.cells.iter().any(|cell| cell.uuid == id)))
                .map(|_| parent),
            _ => None,
        };
        let id = table.unwrap_or(id);
        if !promoted.contains(&id) {
            promoted.push(id);
        }
    }
    promoted
}

fn item_rotate(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let clockwise = args.bool("clockwise");
    let ccw = !clockwise;
    let (ids, fields) = super::sch_field_items::split(commit.design(), args.ids("ids"));
    if !fields.is_empty() {
        super::sch_field_items::rotate(commit, &fields, ids.is_empty(), clockwise)?;
        if ids.is_empty() {
            return Ok(());
        }
    }
    let (doc, targets) = selection(commit, &promote_table_cells(commit, &ids))?;
    let reference = args.opt_point("center").map(|point| sch_create::point_iu("center", point)).transpose()?;
    let mut work = Work::new(commit.design(), doc);
    let mut no_connects = Vec::new();
    let symbols = selected_symbols(&work, &targets);
    if let [target] = targets[..] {
        rotate_single(&mut work, target, clockwise, reference, &mut no_connects)?;
    } else {
        let centre = reference.unwrap_or_else(|| nearest_half_grid(selection_center(&work, &targets)));
        for &target in &targets {
            match target {
                Target::SheetPin { sheet, pin } => {
                    if targets.contains(&Target::Item(sheet)) {
                        continue;
                    }
                    work.pin_no_connects(sheet, pin, &mut no_connects);
                    rotate_sheet_pin(&mut work, sheet, pin, ccw, false);
                }
                Target::Item(id) => match work.get(id) {
                    Some(SchItem::Table(table)) => {
                        let mut before = table_center(&table);
                        rotate(&mut work, id, centre, ccw)?;
                        tf::point_rotate(&mut before, centre, ccw);
                        let after = table_center(&current_table(&work, id));
                        move_by(&mut work, id, before - after);
                    }
                    Some(SchItem::Sheet(sheet)) => {
                        no_connects = work.sheet_no_connects(&sheet);
                        rotate(&mut work, id, centre, ccw)?;
                    }
                    _ => rotate(&mut work, id, centre, ccw)?,
                },
            }
        }
    }
    for symbol in symbols.into_iter().filter(|_| args.bool("autoplace_fields")) {
        autoplace_symbol(&mut work, symbol);
    }
    let edited = std::mem::take(&mut work.edited);
    apply(commit, doc, edited)?;
    follow_sheet_pins(commit, doc, &no_connects)?;
    clean_up_selection(commit, doc, &targets)
}

fn rotate_sheet_pin(work: &mut Work, sheet_id: Kiid, pin_id: Kiid, ccw: bool, whole_box: bool) {
    let mut sheet = work.sheet(sheet_id);
    let item = SchItem::Sheet(sheet.clone());
    let centre = if whole_box { work.bbox(&item).center() } else { bbox::sheet_body_bbox(&sheet, work.settings()).center() };
    let Some(index) = sheet.pins.iter().position(|p| p.uuid == pin_id) else { return };
    let mut pin = sheet.pins[index].clone();
    tf::sheet_pin_rotate(&sheet, &mut pin, centre, ccw);
    sheet.pins[index] = pin;
    work.put(SchItem::Sheet(sheet));
}

fn rotate_single(work: &mut Work, target: Target, clockwise: bool, reference: Option<V2>, no_connects: &mut Vec<(Kiid, Kiid, Kiid)>) -> Result<(), CommandError> {
    let ccw = !clockwise;
    let id = match target {
        Target::SheetPin { sheet, pin } => {
            work.pin_no_connects(sheet, pin, no_connects);
            rotate_sheet_pin(work, sheet, pin, ccw, true);
            return Ok(());
        }
        Target::Item(id) => id,
    };
    let Some(item) = work.get(id) else { return Err(CommandError::UnknownItem(id)) };
    let rot_point = match reference {
        Some(reference) => reference,
        None if wires::is_connectable(&item) => sch_item::position(&item).unwrap_or(V2::ZERO),
        None => nearest_half_grid(work.bbox(&item).center()),
    };
    match item {
        SchItem::Text(mut text) => {
            tf::text_rotate90(&mut text.text, clockwise);
            work.put(SchItem::Text(text));
        }
        SchItem::Label(mut label) => {
            let shown = work.text(&label.text.text);
            tf::label_rotate90(&mut label, clockwise, &shown, work.settings());
            work.put(SchItem::Label(label));
        }
        SchItem::Line(line) => rotate(work, id, line.end, ccw)?,
        group @ SchItem::Group(_) => {
            let rot_point = nearest_half_grid(work.bbox(&group).center());
            rotate(work, id, rot_point, ccw)?;
            let after = work.get(id).map_or(V2::ZERO, |group| nearest_half_grid(work.bbox(&group).center()));
            move_by(work, id, rot_point - after);
        }
        SchItem::Table(table) => {
            let rot_point = nearest_half_grid(table_center(&table));
            rotate(work, id, rot_point, ccw)?;
            let after = nearest_half_grid(table_center(&current_table(work, id)));
            move_by(work, id, rot_point - after);
        }
        SchItem::Bitmap(_) => rotate(work, id, rot_point, clockwise)?,
        SchItem::Sheet(sheet) => {
            *no_connects = work.sheet_no_connects(&sheet);
            let body = Box2I::new(sheet.position, V2L::new(i64::from(sheet.size.x), i64::from(sheet.size.y)));
            rotate(work, id, nearest_half_grid(body.center()), ccw)?;
        }
        SchItem::Symbol(_)
        | SchItem::Junction(_)
        | SchItem::NoConnect(_)
        | SchItem::BusEntry(_)
        | SchItem::Shape(_)
        | SchItem::RuleArea(_)
        | SchItem::TextBox(_) => rotate(work, id, rot_point, ccw)?,
    }
    Ok(())
}

fn item_mirror(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let vertical = args.text("flip") == "top_bottom";
    let direction = if vertical { FlipDirection::TopBottom } else { FlipDirection::LeftRight };
    let axis = |point: V2| if vertical { point.y } else { point.x };
    let (ids, fields) = super::sch_field_items::split(commit.design(), args.ids("ids"));
    if !fields.is_empty() {
        super::sch_field_items::mirror(commit, &fields, vertical)?;
        if ids.is_empty() {
            return Ok(());
        }
    }
    let (doc, targets) = selection(commit, &ids)?;
    let mut work = Work::new(commit.design(), doc);
    let mut no_connects = Vec::new();
    let mut connections = false;
    if let [target] = targets[..] {
        match target {
            Target::SheetPin { sheet, pin } => {
                work.pin_no_connects(sheet, pin, &mut no_connects);
                mirror_sheet_pin(&mut work, sheet, pin, direction, axis);
                connections = true;
            }
            Target::Item(id) => {
                let Some(item) = work.get(id) else { return Err(CommandError::UnknownItem(id)) };
                connections = wires::is_connectable(&item);
                match item {
                    SchItem::Symbol(mut symbol) => {
                        tf::symbol_set_orientation(&mut symbol, if vertical { SYM_MIRROR_X } else { SYM_MIRROR_Y });
                        symbol.fields_autoplaced = false;
                        work.put(SchItem::Symbol(symbol));
                    }
                    SchItem::Text(mut text) => {
                        tf::text_mirror_spin_style(&mut text.text, !vertical);
                        work.put(SchItem::Text(text));
                    }
                    SchItem::Label(mut label) => {
                        tf::label_mirror_spin_style(&mut label, !vertical);
                        work.put(SchItem::Label(label));
                    }
                    sheet @ SchItem::Sheet(_) => {
                        if let SchItem::Sheet(sheet) = &sheet {
                            no_connects = work.sheet_no_connects(sheet);
                        }
                        let centre = nearest_half_grid(work.bbox(&sheet).centre());
                        mirror(&mut work, id, axis(centre), direction)?;
                    }
                    group @ SchItem::Group(_) => {
                        let centre = work.bbox(&group).centre();
                        mirror(&mut work, id, axis(centre), direction)?;
                    }
                    other @ (SchItem::Junction(_)
                    | SchItem::NoConnect(_)
                    | SchItem::BusEntry(_)
                    | SchItem::Line(_)
                    | SchItem::Shape(_)
                    | SchItem::RuleArea(_)
                    | SchItem::TextBox(_)
                    | SchItem::Bitmap(_)
                    | SchItem::Table(_)) => {
                        let position = sch_item::position(&other).unwrap_or(V2::ZERO);
                        mirror(&mut work, id, axis(position), direction)?;
                    }
                }
            }
        }
    } else {
        let centre = axis(nearest_half_grid(selection_center(&work, &targets)));
        for &target in &targets {
            match target {
                Target::SheetPin { sheet, pin } => {
                    if !targets.contains(&Target::Item(sheet)) {
                        mirror_sheet_pin(&mut work, sheet, pin, direction, axis);
                    }
                    connections = true;
                }
                Target::Item(id) => {
                    connections |= work.get(id).is_some_and(|item| wires::is_connectable(&item));
                    mirror(&mut work, id, centre, direction)?;
                }
            }
        }
    }
    let edited = std::mem::take(&mut work.edited);
    apply(commit, doc, edited)?;
    follow_sheet_pins(commit, doc, &no_connects)?;
    if connections {
        clean_up_selection(commit, doc, &targets)?;
    }
    Ok(())
}

fn mirror_sheet_pin(work: &mut Work, sheet_id: Kiid, pin_id: Kiid, direction: FlipDirection, axis: impl Fn(V2) -> i32) {
    let mut sheet = work.sheet(sheet_id);
    let centre = axis(work.bbox(&SchItem::Sheet(sheet.clone())).center());
    let Some(index) = sheet.pins.iter().position(|p| p.uuid == pin_id) else { return };
    let mut pin = sheet.pins[index].clone();
    tf::sheet_pin_mirror(&sheet, &mut pin, centre, direction);
    sheet.pins[index] = pin;
    work.put(SchItem::Sheet(sheet));
}
