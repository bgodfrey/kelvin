use std::collections::{HashMap, HashSet};

use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::generator::Generator;
use crate::pcb::group::Group;
use crate::pcb::item::Drawing;
use crate::pcb::track::BoardTrack;
use crate::sch::common::KiidPath;
use crate::sch::lib_symbol::{LibItem, LibSymbol, SymbolLib};

use super::symbol_view::{Owner, SymbolView};
use crate::sch::screen::{SchItem, Screen};

use super::effects::{self, Effect, Sink};
use super::item::{Cx, GeneratorView, ItemMut, MemberTrack, NetStyle};

pub fn drawing(drawing: &mut Drawing) -> ItemMut<'_> {
    match drawing {
        Drawing::Shape(s) => ItemMut::PcbShape(s),
        Drawing::Text(t) => ItemMut::PcbText(t),
        Drawing::Dimension(d) => ItemMut::Dimension(d),
        Drawing::Target(t) => ItemMut::Target(t),
        Drawing::TextBox(t) => ItemMut::PcbTextBox(t),
        Drawing::ReferenceImage(i) => ItemMut::ReferenceImage(i),
        Drawing::Table(t) => ItemMut::PcbTable(t),
        Drawing::Barcode(b) => ItemMut::Barcode(b),
    }
}

pub fn walk_drawing(item: &mut Drawing, cx: &Cx, visit: &mut impl FnMut(ItemMut, &Cx)) {
    if let Drawing::Table(table) = item {
        let columns = usize::try_from(table.col_count).unwrap_or(0).max(1);
        for index in 0..table.cells.len() {
            let cell_cx = Cx { cell_column_width: table.col_width(index % columns), cell_row_height: table.row_height(index / columns), ..*cx };
            visit(ItemMut::PcbTableCell(&mut table.cells[index]), &cell_cx);
            let Some(sink) = cx.effects else { continue };
            let changes = effects::take_table(sink);
            for effect in &changes {
                match effect {
                    Effect::ColumnWidth(width) => table.set_col_width(index % columns, *width),
                    Effect::RowHeight(height) => table.set_row_height(index / columns, *height),
                    _ => {}
                }
            }
            if !changes.is_empty() {
                table.normalize();
            }
        }
    }
    visit(drawing(item), cx);
}

pub(super) fn locked_by_group(groups: &[Group], others: &[Group]) -> HashSet<Kiid> {
    let mut locked: HashSet<Kiid> = HashSet::new();
    let all = || groups.iter().chain(others);
    loop {
        let before = locked.len();
        for group in all() {
            if group.locked || locked.contains(&group.uuid) {
                locked.extend(group.members.iter().copied());
            }
        }
        if locked.len() == before {
            return locked;
        }
    }
}

pub(super) fn member_tracks(board: &Board) -> HashMap<Kiid, (Option<MemberTrack>, i32)> {
    board
        .tracks
        .iter()
        .map(|item| match item {
            BoardTrack::Track(t) => (
                t.uuid,
                (
                    Some(MemberTrack {
                        layer: t.layer,
                        width: t.width,
                        has_solder_mask: t.has_solder_mask,
                        solder_mask_margin: t.local_solder_mask_margin,
                    }),
                    t.net,
                ),
            ),
            BoardTrack::Via(v) => (v.uuid, (None, v.net)),
        })
        .collect()
}

pub(super) fn generator_view(generator: &Generator, members: &HashMap<Kiid, (Option<MemberTrack>, i32)>) -> GeneratorView {
    let found = |id: &Kiid| members.get(id);
    GeneratorView {
        track: generator.members.iter().find_map(|id| found(id).and_then(|m| m.0)),
        net: generator.members.iter().find_map(|id| found(id).map(|m| m.1)).unwrap_or(0),
    }
}

struct BoardCx<'a> {
    cx: Cx<'a>,
    locked: HashSet<Kiid>,
}

impl<'a> BoardCx<'a> {
    fn of(&self, uuid: Kiid) -> Cx<'a> {
        Cx { in_locked_group: self.locked.contains(&uuid), ..self.cx }
    }
}

fn footprint(board: &BoardCx, footprint: &mut Footprint, visit: &mut impl FnMut(ItemMut, &Cx)) {
    let reference = footprint.reference().to_string();
    let child = Cx { in_footprint: true, parent: &reference, ..board.cx };
    for field in &mut footprint.fields {
        let cx = Cx { in_locked_group: board.locked.contains(&field.text.uuid), ..child };
        visit(ItemMut::PcbField(field), &cx);
    }
    for pad in &mut footprint.pads {
        let cx = Cx { in_locked_group: board.locked.contains(&pad.uuid), ..child };
        visit(ItemMut::Pad(pad), &cx);
    }
    for item in &mut footprint.drawings {
        let cx = Cx { in_locked_group: board.locked.contains(&item.uuid()), ..child };
        walk_drawing(item, &cx, visit);
    }
    for zone in &mut footprint.zones {
        let cx = Cx { in_locked_group: board.locked.contains(&zone.uuid), ..child };
        visit(ItemMut::Zone(zone), &cx);
    }
    for group in &mut footprint.groups {
        let cx = Cx { in_locked_group: board.locked.contains(&group.uuid), ..child };
        visit(ItemMut::PcbGroup(group), &cx);
    }
    for point in &mut footprint.points {
        let cx = Cx { in_locked_group: board.locked.contains(&point.uuid), ..child };
        visit(ItemMut::Point(point), &cx);
    }
    { let cx = board.of(footprint.uuid); visit(ItemMut::Footprint(footprint), &cx) };
}

pub fn walk_footprint(cx: &Cx, locked: &HashSet<Kiid>, item: &mut Footprint, visit: &mut impl FnMut(ItemMut, &Cx)) {
    footprint(&BoardCx { cx: *cx, locked: locked.clone() }, item, visit);
}

pub fn walk_board_with(board: &mut Board, net_classes: &[String], mut visit: impl FnMut(ItemMut, &Cx)) {
    let nets = board.nets.clone();
    let legacy = board.legacy.clone();
    let members = member_tracks(board);
    let mut locked = locked_by_group(&board.groups, &[]);
    for fp in &board.footprints {
        locked.extend(locked_by_group(&fp.groups, &board.groups));
    }
    let parent = Kiid::default().to_string();
    let sink = Sink::default();
    let board_cx = BoardCx {
        cx: Cx {
            effects: Some(&sink),
            nets: &nets,
            legacy: Some(&legacy),
            has_board: true,
            legacy_teardrops: board.legacy_teardrops,
            parent: &parent,
            net_classes,
            copper_layer_count: board.copper_layer_count,
            enabled_layers: board.enabled_layers,
            ..Cx::default()
        },
        locked,
    };
    for fp in &mut board.footprints {
        footprint(&board_cx, fp, &mut visit);
    }
    for item in &mut board.drawings {
        let cx = board_cx.of(item.uuid());
        walk_drawing(item, &cx, &mut visit);
    }
    for track in &mut board.tracks {
        match track {
            BoardTrack::Track(t) => { let cx = board_cx.of(t.uuid); visit(ItemMut::Track(t), &cx) },
            BoardTrack::Via(v) => { let cx = board_cx.of(v.uuid); visit(ItemMut::Via(v), &cx) },
        }
    }
    for zone in &mut board.zones {
        { let cx = board_cx.of(zone.uuid); visit(ItemMut::Zone(zone), &cx) };
    }
    for group in &mut board.groups {
        { let cx = board_cx.of(group.uuid); visit(ItemMut::PcbGroup(group), &cx) };
    }
    for generator in &mut board.generators {
        let view = generator_view(generator, &members);
        let cx = Cx { generator: view, ..board_cx.of(generator.uuid) };
        visit(ItemMut::TuningPattern(generator), &cx);
        let changes = sink.take();
        for effect in changes.iter().filter(|effect| effects::is_member_effect(effect)) {
            for track in board.tracks.iter_mut().filter(|track| generator.members.contains(&track.uuid())) {
                effects::apply_to_member(track, effect, nets.len());
            }
        }
    }
    for point in &mut board.points {
        { let cx = board_cx.of(point.uuid); visit(ItemMut::Point(point), &cx) };
    }
}

pub fn walk_lib_symbol(symbol: &mut LibSymbol, cx: &Cx, visit: &mut impl FnMut(ItemMut, &Cx)) {
    let view = SymbolView::of(symbol);
    let library_cx = Cx {
        symbol: Some(&view),
        library_editor: true,
        in_symbol: true,
        parent_multi_unit: symbol.unit_count > 1,
        parent_multi_body_style: symbol.is_multi_body_style(),
        ..*cx
    };
    for field in &mut symbol.fields {
        visit(ItemMut::SchField(field), &library_cx);
    }
    for item in &mut symbol.items {
        match item {
            LibItem::Shape(s) => visit(ItemMut::SchShape(s), &library_cx),
            LibItem::Text(t) => visit(ItemMut::SchText(t), &library_cx),
            LibItem::TextBox(t) => visit(ItemMut::SchTextBox(t), &library_cx),
            LibItem::Pin(p) => visit(ItemMut::SchPin(p), &library_cx),
        }
    }
    visit(ItemMut::LibSymbol(symbol), &library_cx);
}

pub fn walk_symbol_lib(lib: &mut SymbolLib, mut visit: impl FnMut(ItemMut, &Cx)) {
    let cx = Cx::default();
    for symbol in &mut lib.symbols {
        walk_lib_symbol(symbol, &cx, &mut visit);
    }
}

pub fn walk_sch_item(item: &mut SchItem, lib: Option<&LibSymbol>, cx: &Cx, visit: &mut impl FnMut(ItemMut, &Cx)) {
    match item {
        SchItem::Symbol(symbol) => {
            let view = lib.map(SymbolView::of);
            let cx = Cx {
                symbol: view.as_ref(),
                part: lib,
                owner: Owner { position: symbol.position, transform: symbol.transform },
                has_lib_part: lib.is_some(),
                parent_multi_unit: lib.is_some_and(|l| l.unit_count > 1),
                parent_multi_body_style: lib.is_some_and(|l| l.is_multi_body_style()),
                ..*cx
            };
            for field in &mut symbol.fields {
                visit(ItemMut::SchField(field), &cx);
            }
            for pin in &mut symbol.pins {
                visit(ItemMut::SchSymbolPin(pin), &cx);
            }
            visit(ItemMut::SchSymbol(symbol), &cx);
        }
        SchItem::Bitmap(i) => visit(ItemMut::SchBitmap(i), cx),
        SchItem::Sheet(sheet) => {
            let field_cx = Cx { owner: Owner { position: sheet.position, ..Owner::default() }, ..*cx };
            for field in &mut sheet.fields {
                visit(ItemMut::SchField(field), &field_cx);
            }
            for pin in &mut sheet.pins {
                visit(ItemMut::SchSheetPin(pin), cx);
                if let Some(sink) = cx.effects {
                    effects::tag_sheet(sink, sheet.uuid);
                }
            }
            visit(ItemMut::SchSheet(sheet), cx);
        }
        SchItem::Junction(i) => visit(ItemMut::SchJunction(i), cx),
        SchItem::NoConnect(i) => visit(ItemMut::SchNoConnect(i), cx),
        SchItem::BusEntry(i) => visit(ItemMut::SchBusEntry(i), cx),
        SchItem::Line(i) => visit(ItemMut::SchLine(i), cx),
        SchItem::Shape(i) => visit(ItemMut::SchShape(i), cx),
        SchItem::RuleArea(i) => visit(ItemMut::SchRuleArea(i), cx),
        SchItem::Text(i) => visit(ItemMut::SchText(i), cx),
        SchItem::Label(label) => {
            let field_cx = Cx { owner: Owner { position: label.text.pos, ..Owner::default() }, ..*cx };
            for field in &mut label.fields {
                visit(ItemMut::SchField(field), &field_cx);
            }
            visit(ItemMut::SchLabel(label), cx);
        }
        SchItem::TextBox(i) => visit(ItemMut::SchTextBox(i), cx),
        SchItem::Table(table) => {
            let columns = usize::try_from(table.column_count).unwrap_or(0).max(1);
            for index in 0..table.cells.len() {
                let (column, row) = ((index % columns) as i32, (index / columns) as i32);
                let cell_cx = Cx { cell_column_width: table.column_width(column), cell_row_height: table.row_height(row), ..*cx };
                visit(ItemMut::SchTextBox(&mut table.cells[index]), &cell_cx);
                let Some(sink) = cx.effects else { continue };
                let changes = effects::take_table(sink);
                for effect in &changes {
                    match effect {
                        Effect::ColumnWidth(width) => {
                            table.column_widths.insert(column, *width);
                        }
                        Effect::RowHeight(height) => {
                            table.row_heights.insert(row, *height);
                        }
                        _ => {}
                    }
                }
                if !changes.is_empty() {
                    table.normalize();
                }
            }
            visit(ItemMut::SchTable(table), cx);
        }
        SchItem::Group(i) => visit(ItemMut::SchGroup(i), cx),
    }
}

pub fn walk_screen(screen: &mut Screen, sheet_path: &KiidPath, visit: impl FnMut(ItemMut, &Cx)) {
    walk_screen_styled(screen, sheet_path, &HashMap::new(), visit);
}

pub fn walk_screen_styled(screen: &mut Screen, sheet_path: &KiidPath, styles: &HashMap<Kiid, NetStyle>, mut visit: impl FnMut(ItemMut, &Cx)) {
    let sink = Sink::default();
    let cx = Cx { has_board: false, sheet_path: Some(sheet_path), effects: Some(&sink), ..Cx::default() };
    for index in 0..screen.items.len() {
        let item = &mut screen.items[index];
        let lib = match item {
            SchItem::Symbol(symbol) => screen.lib_symbols.get(&symbol.sch_symbol_library_name()),
            _ => None,
        };
        let item_cx = match item {
            SchItem::BusEntry(entry) => Cx { net_style: styles.get(&entry.uuid).copied(), ..cx },
            _ => cx,
        };
        walk_sch_item(item, lib, &item_cx, &mut visit);
        let changes = sink.take();
        effects::apply_to_screen(screen, &changes);
    }
    for symbol in screen.lib_symbols.values_mut() {
        walk_lib_symbol(symbol, &cx, &mut visit);
    }
}
