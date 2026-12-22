// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/backplane_comment.cpp, common/backplane_embed_comment.cpp,
// pcbnew/backplane_comment_pcb.cpp, eeschema/backplane_comment_sch.cpp and handleCommentSelection.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::time::{SystemTime, UNIX_EPOCH};

use kelvin_api::kiapi::backplane::embed::{self as pb, EventType, FrameKind};
use kelvin_api::kiapi::common::ApiStatusCode;
use kelvin_api::server::{status, unhandled};
use kelvin_engine::core::pcb_item_reads::{item_bounding_box, with_expr_board};
use kelvin_engine::core::sch_edit::item_boxes;
use kelvin_engine::core::sch_item;
use kelvin_engine::geom::V2;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::drc::describe::item_position;
use kelvin_engine::pcb::expr::ExprBoard;
use kelvin_engine::pcb::expr::item::ItemId;
use kelvin_engine::properties::{ItemRef, class_of};
use kelvin_engine::sch::connectivity::design::Design;
use kelvin_engine::sch::hierarchy::Schematic;
use kelvin_engine::sch::label::LabelKind;
use kelvin_engine::sch::lib_symbol::LibItem;
use kelvin_engine::sch::plot::transform_coordinate;
use kelvin_engine::sch::screen::SchItem;
use kelvin_render::sch::connected_items;
use kelvin_render::{Camera, Headless, Scene};
use rune::{Key, KeyEvent};

use super::commands::Answer;
use super::selection::{board_names, sheet_names};
use super::{SESSION, Session, dialog_open, flipped};
use crate::shell::keymap::Action;
use crate::shell::palette::Target;
use crate::shell::palette::menu::{Pick, Row};
use crate::shell::{State, View};

pub const COMMENT: &str = "common.Control.backplaneComment";
const KEYSYM: u32 = 0x3b;
const KEY_INDEX: u32 = 63;
const MOST_ITEMS: usize = 500;
const LONG_SIDE: f64 = 800.0;
const KEPT: usize = 32;
const BOARD_UNITS: f64 = 1e6;
const SHEET_UNITS: f64 = 1e4;

static SHOTS: AtomicU32 = AtomicU32::new(0);

type Bounds = [f64; 4];

struct Shot {
    scene: Scene,
    region: Bounds,
    flipped: bool,
    units: f64,
}

fn commented(s: &State) -> bool {
    SESSION.get().is_some() && matches!(s.ui.view, View::Board | View::Schematic)
}

pub fn ask_the_host() {
    if let Some(Err(error)) = SESSION.get().map(|session| session.windows.send_key(KEYSYM, KEY_INDEX)) {
        eprintln!("kelvin embed: the comment key was not handed over: {error}");
    }
}

pub fn key(s: &State, event: &KeyEvent) -> bool {
    let mods = event.mods;
    let own = matches!(&event.key, Key::Text(key) if key.as_str() == ";") && !mods.ctrl && !mods.alt && !mods.cmd && commented(s);
    if own {
        ask_the_host();
    }
    own
}

pub fn with_comment(s: &State, mut rows: Vec<Row>) -> Vec<Row> {
    if commented(s) {
        rows.push(Row::Separator);
        let pick = Pick::Run(Target::Command(Action::Command(COMMENT)));
        rows.push(Row::Item { label: "Comment to Backplane...".to_owned(), keys: vec![";".to_owned()], pick, disabled: None, checked: None });
    }
    rows
}

fn bounds(of: &Box2I) -> Bounds {
    let (from, to) = (of.origin(), of.end());
    [f64::from(from.x), f64::from(from.y), f64::from(to.x), f64::from(to.y)]
}

fn join(a: Bounds, b: Bounds) -> Bounds {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

fn mm(of: Bounds, units: f64) -> pb::BoxMm {
    let [x_min, y_min, x_max, y_max] = of.map(|side| side / units);
    pb::BoxMm { x_min, y_min, x_max, y_max }
}

fn placed(item: pb::CommentItem, at: V2, of: Bounds, units: f64) -> (pb::CommentItem, Bounds) {
    (pb::CommentItem { x_mm: f64::from(at.x) / units, y_mm: f64::from(at.y) / units, bbox: Some(mm(of, units)), ..item }, of)
}

fn chosen(s: &State) -> impl Iterator<Item = Kiid> + '_ {
    s.selection_order.iter().copied().filter(|id| s.selected.contains(id))
}

fn on_board(board: &Board, expr: &ExprBoard, id: Kiid, item: ItemId) -> (pb::CommentItem, Bounds) {
    let view = item.view(board);
    let mut out = pb::CommentItem { kind: class_of(view.kind()).map_or("", |class| class.name).to_owned(), id: id.to_string(), ..pb::CommentItem::default() };
    if let Some(footprint) = item.parent_footprint() {
        board.footprints[footprint].reference().clone_into(&mut out.reference);
    }
    let first = |layers: kelvin_engine::pcb::layer::Lset| layers.seq().into_iter().next();
    let (layer, net) = match &view {
        ItemRef::Footprint(footprint) => {
            footprint.reference().clone_into(&mut out.reference);
            footprint.value().clone_into(&mut out.value);
            (Some(footprint.layer), 0)
        }
        ItemRef::Pad(pad) => {
            out.pin = format!("{}.{}", out.reference, pad.number);
            (first(pad.padstack.layer_set), pad.net)
        }
        ItemRef::Track(track) => (Some(track.layer), track.net),
        ItemRef::Via(via) => (Some(via.padstack.drill.start), via.net),
        ItemRef::Zone(zone) => (first(zone.layers).filter(|_| zone.layers.count() == 1), zone.net),
        ItemRef::PcbShape(shape) => (Some(shape.layer), shape.net),
        ItemRef::PcbText(text) => (Some(text.layer), 0),
        ItemRef::PcbField(field) => (Some(field.text.layer), 0),
        ItemRef::PcbTextBox(text) => (Some(text.layer), 0),
        ItemRef::PcbTable(table) => (Some(table.layer), 0),
        ItemRef::Barcode(barcode) => (Some(barcode.layer), 0),
        _ => (None, 0),
    };
    out.layer = layer.map_or_else(|| "undefined".to_owned(), |layer| board.layer_name(layer));
    if net > 0 {
        board.net_name(net).clone_into(&mut out.net);
    }
    placed(out, item_position(expr, item), bounds(&item_bounding_box(expr, item, false)), BOARD_UNITS)
}

fn board_items(s: &State, board: &Board) -> Vec<(pb::CommentItem, Bounds)> {
    let Some(engine) = s.engine.as_ref() else { return Vec::new() };
    let listed = with_expr_board(engine, |expr, _| chosen(s).filter_map(|id| Some(on_board(board, expr, id, expr.item_by_uuid(&id)?))).collect());
    listed.unwrap_or_default()
}

fn sheet_class(item: &SchItem) -> &'static str {
    match item {
        SchItem::Symbol(_) => "SCH_SYMBOL",
        SchItem::Sheet(_) => "SCH_SHEET",
        SchItem::Bitmap(_) => "SCH_BITMAP",
        SchItem::Junction(_) => "SCH_JUNCTION",
        SchItem::NoConnect(_) => "SCH_NO_CONNECT",
        SchItem::BusEntry(_) => "SCH_BUS_WIRE_ENTRY",
        SchItem::Line(_) => "SCH_LINE",
        SchItem::Shape(_) => "SCH_SHAPE",
        SchItem::RuleArea(_) => "SCH_RULE_AREA",
        SchItem::Text(_) => "SCH_TEXT",
        SchItem::Label(label) => match label.kind {
            LabelKind::Local => "SCH_LABEL",
            LabelKind::Global => "SCH_GLOBALLABEL",
            LabelKind::Hierarchical => "SCH_HIERLABEL",
            LabelKind::Directive => "SCH_DIRECTIVE_LABEL",
        },
        SchItem::TextBox(_) => "SCH_TEXTBOX",
        SchItem::Table(_) => "SCH_TABLE",
        SchItem::Group(_) => "SCH_GROUP",
    }
}

struct Sheet<'a> {
    s: &'a State,
    schematic: &'a Schematic,
    names: Design<'a>,
    nets: HashMap<Kiid, String>,
    boxes: HashMap<Kiid, Box2I>,
    path: String,
    current: usize,
}

impl Sheet<'_> {
    fn component(&self, symbol: Kiid) -> (String, String) {
        let here = |component: &&crate::shell::model::ComponentEntry| component.symbols.iter().any(|own| own.id == symbol && own.sheet == self.current);
        self.s.doc.components.iter().find(here).map(|component| (component.reference.clone(), component.value.clone())).unwrap_or_default()
    }

    fn part(&self, id: Kiid) -> Option<(pb::CommentItem, V2)> {
        let mut out = pb::CommentItem::default();
        let screen = self.schematic.hierarchy.get(self.current)?.screen;
        for item in &self.schematic.screens.get(screen)?.screen.items {
            match item {
                _ if item.uuid() == id => {
                    sheet_class(item).clone_into(&mut out.kind);
                    if matches!(item, SchItem::Symbol(_)) {
                        (out.reference, out.value) = self.component(id);
                    }
                    return Some((out, sch_item::position(item).unwrap_or(V2::ZERO)));
                }
                SchItem::Symbol(symbol) => {
                    if let Some(pin) = symbol.pins.iter().find(|pin| pin.uuid == id) {
                        let own = pin.lib_pin.and_then(|index| self.names.lib_symbol(screen, symbol)?.items.get(index));
                        let at = if let Some(LibItem::Pin(own)) = own { transform_coordinate(&symbol.transform, own.position) } else { V2::ZERO };
                        out.kind = "SCH_PIN".to_owned();
                        out.reference = self.component(symbol.uuid).0;
                        out.pin = format!("{}.{}", out.reference, pin.number);
                        return Some((out, at + symbol.position));
                    }
                    let field = symbol.fields.iter().enumerate().find(|(index, _)| kelvin_engine::sch::field::symbol_field_item_id(symbol.uuid, *index) == id);
                    if let Some((_, field)) = field {
                        out.kind = "SCH_FIELD".to_owned();
                        out.reference = self.component(symbol.uuid).0;
                        return Some((out, field.text.pos));
                    }
                }
                SchItem::Sheet(sheet) => {
                    if let Some(pin) = sheet.pins.iter().find(|pin| pin.uuid == id) {
                        out.kind = "SCH_SHEET_PIN".to_owned();
                        return Some((out, pin.text.pos));
                    }
                }
                _ => {}
            }
        }
        None
    }

    fn item(&self, id: Kiid) -> Option<(pb::CommentItem, Bounds)> {
        let (mut out, at) = self.part(id)?;
        out.id = id.to_string();
        out.sheet_path.clone_from(&self.path);
        if out.kind != "SCH_SYMBOL" {
            out.net = self.nets.get(&id).cloned().unwrap_or_default();
        }
        let around = self.boxes.get(&id).map_or([at.x, at.y, at.x, at.y].map(f64::from), bounds);
        Some(placed(out, at, around, SHEET_UNITS))
    }
}

fn sheet_items(s: &State, schematic: &Schematic) -> (Vec<(pb::CommentItem, Bounds)>, String) {
    let (Some(sheets), Some(engine)) = (s.sheets.as_ref(), s.engine.as_ref()) else { return Default::default() };
    let names = Design::new(schematic, Vec::new(), std::collections::BTreeMap::new());
    let path = names.path_human_readable_with_file_name(sheets.current);
    let nets = connected_items(schematic, &sheets.settings).into_iter().nth(sheets.current).unwrap_or_default();
    let nets = nets.into_iter().map(|item| (item.id, item.net)).collect();
    let boxes = item_boxes(engine.design(), sheets.current, &s.selected);
    let sheet = Sheet { s, schematic, names, nets, boxes, path: path.clone(), current: sheets.current };
    (chosen(s).filter_map(|id| sheet.item(id)).collect(), path)
}

fn in_view(s: &State, view: View) -> Bounds {
    let canvas = &s.canvases[view.canvas()];
    let [width, height] = canvas.viewport();
    let (a, b) = (canvas.world_at([0.0, 0.0]), canvas.world_at([width, height]));
    let shown = [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])];
    if flipped(s, view) { mirrored(shown) } else { shown }
}

fn mirrored([x0, y0, x1, y1]: Bounds) -> Bounds {
    [-x1, y0, -x0, y1]
}

fn padded(of: Bounds, units: f64) -> Bounds {
    let more = ((of[2] - of[0]).max(of[3] - of[1]) * 0.1).max(2.0 * units);
    [of[0] - more, of[1] - more, of[2] + more, of[3] + more]
}

fn build(s: &State, session: &Session, request: &pb::CommentSelection) -> Answer<(FrameKind, pb::Comment, Option<Shot>)> {
    let (kind, view, units) = match FrameKind::try_from(request.kind) {
        Ok(FrameKind::FkPcb) => (FrameKind::FkPcb, View::Board, BOARD_UNITS),
        Ok(FrameKind::FkSch) => (FrameKind::FkSch, View::Schematic, SHEET_UNITS),
        _ => return Err(unhandled()),
    };
    let frame = session.link.frame(kind).ok_or_else(unhandled)?;
    if dialog_open(s) {
        return Err(status(ApiStatusCode::AsBusy, "a dialog is open"));
    }
    let design = s.engine.as_ref().map(|engine| engine.design());
    let (mut names, items, sheet_path) = match (kind, design.and_then(|design| design.board.as_ref()), design.and_then(|design| design.schematic.as_ref())) {
        (FrameKind::FkPcb, Some((_, board)), _) => (board_names(s, board), board_items(s, board), String::new()),
        (FrameKind::FkSch, _, Some(schematic)) => {
            let (items, path) = sheet_items(s, schematic);
            (sheet_names(s, schematic), items, path)
        }
        _ => return Err(unhandled()),
    };
    for (item, _) in items.iter().filter(|(item, _)| !item.net.is_empty()) {
        if !names.nets.contains(&item.net) {
            names.nets.push(item.net.clone());
        }
    }
    let whole = items.iter().map(|(_, of)| *of).reduce(join);
    let area = whole.unwrap_or_else(|| in_view(s, view));
    let comment = pb::Comment {
        note: if request.capture_only { String::new() } else { request.note.clone() },
        names: Some(names),
        truncated: items.len() > MOST_ITEMS,
        items: items.into_iter().take(MOST_ITEMS).map(|(item, _)| item).collect(),
        bbox: Some(mm(area, units)),
        empty_selection: whole.is_none(),
        sheet_path,
        from_api: true,
        ..pb::Comment::default()
    };
    let region = if whole.is_some() { padded(area, units) } else { area };
    let shot = frame.shown.then(|| Shot { scene: s.canvases[view.canvas()].scene.clone(), region, flipped: flipped(s, view), units });
    Ok((kind, comment, shot))
}

fn new_picture(socket: &Path) -> std::io::Result<PathBuf> {
    let folder = socket.with_file_name("backplane-comments");
    std::fs::create_dir_all(&folder)?;
    let own = |entry: std::io::Result<std::fs::DirEntry>| {
        let entry = entry.ok()?;
        let name = entry.file_name().into_string().ok()?;
        (name.starts_with("comment-") && name.ends_with(".png")).then_some(())?;
        Some((entry.metadata().ok()?.modified().ok()?, entry.path()))
    };
    let mut old: Vec<_> = std::fs::read_dir(&folder)?.filter_map(own).collect();
    old.sort();
    for (_, path) in old.iter().take((old.len() + 1).saturating_sub(KEPT)) {
        std::fs::remove_file(path)?;
    }
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    Ok(folder.join(format!("comment-{}-{ms}-{}.png", std::process::id(), SHOTS.fetch_add(1, Ordering::Relaxed))))
}

fn picture_size([x0, y0, x1, y1]: Bounds) -> (Camera, (u32, u32)) {
    let (width, height) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
    let scale = LONG_SIDE / width.max(height);
    let side = |length: f64| (length * scale).round().max(1.0) as u32;
    (Camera { center: [(x0 + x1) / 2.0, (y0 + y1) / 2.0], pixels_per_nm: scale }, (side(width), side(height)))
}

fn take(mut shot: Shot, socket: &Path, comment: &mut pb::Comment) -> Result<(), String> {
    let (camera, size) = picture_size(if shot.flipped { mirrored(shot.region) } else { shot.region });
    let png = Headless::new()?.png(&mut shot.scene, &camera, size);
    let path = new_picture(socket).map_err(|error| error.to_string())?;
    std::fs::write(&path, png).map_err(|error| error.to_string())?;
    comment.screenshot = path.display().to_string();
    comment.screenshot_region = Some(mm(shot.region, shot.units));
    (comment.screenshot_width, comment.screenshot_height) = (size.0 as i32, size.1 as i32);
    Ok(())
}

pub(super) fn answer(s: &State, session: &'static Session, request: &pb::CommentSelection, reply: Sender<Vec<u8>>) {
    let (kind, mut comment, shot) = match build(s, session, request) {
        Ok(built) => built,
        Err(error) => {
            let _ = reply.send(session.link.answer::<pb::CommentSelectionResponse>(Err(error)));
            return;
        }
    };
    let quiet = request.capture_only;
    let work = move || {
        if let Some(Err(error)) = shot.map(|shot| take(shot, &session.socket, &mut comment)) {
            eprintln!("kelvin embed: the comment has no picture: {error}");
        }
        let seq = if quiet { 0 } else { tell(session, kind, &comment) };
        let _ = reply.send(session.link.answer(Ok(pb::CommentSelectionResponse { seq, comment: Some(comment) })));
    };
    if let Err(error) = std::thread::Builder::new().name("kelvin-comment".into()).spawn(work) {
        eprintln!("kelvin embed: the comment was not made: {error}");
    }
}

fn tell(session: &Session, kind: FrameKind, comment: &pb::Comment) -> u64 {
    session.link.push(pb::Event {
        r#type: EventType::EtComment as i32,
        frame: session.link.frame(kind),
        detail: comment.note.clone(),
        selection: comment.names.clone(),
        comment: Some(comment.clone()),
        ..pb::Event::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_is_padded_by_a_tenth_or_two_millimetres_and_800_pixels_long() {
        assert_eq!(padded([0.0, 0.0, 1e6, 1e6], BOARD_UNITS), [-2e6, -2e6, 3e6, 3e6]);
        let wide = padded([0.0, 0.0, 100e6, 20e6], BOARD_UNITS);
        assert_eq!(wide, [-10e6, -10e6, 110e6, 30e6]);
        let (camera, size) = picture_size(wide);
        assert_eq!((camera.center, size), ([50e6, 10e6], (800, 267)));
    }

    #[test]
    fn only_the_newest_pictures_are_kept_and_other_files_stay() {
        let folder = crate::test_ref::scratch("comment-pictures");
        let socket = folder.join("k.sock");
        for _ in 0..KEPT + 3 {
            std::fs::write(new_picture(&socket).unwrap(), "png").unwrap();
        }
        let kept = folder.join("backplane-comments");
        std::fs::write(kept.join("notes.txt"), "mine").unwrap();
        new_picture(&socket).unwrap();
        assert_eq!(std::fs::read_dir(&kept).unwrap().count(), KEPT);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
