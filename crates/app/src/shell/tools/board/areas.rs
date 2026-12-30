// Port of KiCad 10.0.8 pcbnew/tools/pcb_selection_tool.cpp: SelectMultiple with the touching and window rules of a zone,
// selectAllItemsOnNet and the leaving of an entered group.

use super::*;
use kelvin_engine::core::SelectionArea;
use kelvin_engine::pcb::item_hit;

pub fn area(s: &State, area: &Area) -> Vec<Kiid> {
    let Some(host) = host(s) else { return Vec::new() };
    let taken = area_items(s, area);
    let groups = Groups::of_board(host.board);
    let entered = s.tools.select.entered;
    let mut owners: HashMap<Kiid, Kiid> = HashMap::new();
    if !host.footprint_editor {
        for fp in &host.board.footprints {
            for pad in &fp.pads {
                owners.entry(pad.uuid).or_insert(fp.uuid);
            }
        }
    }
    let mut kept: Vec<Kiid> = Vec::new();
    let mut seen: HashSet<Kiid> = HashSet::new();
    for id in taken {
        let start = owners.get(&id).copied().unwrap_or(id);
        if entered.is_some_and(|scope| !groups.within_scope(start, scope)) {
            continue;
        }
        let promoted = match groups.top_level(start, entered) {
            Some(top) if top != id => top,
            _ => id,
        };
        if seen.insert(promoted) {
            kept.push(promoted);
        }
    }
    kept
}

pub fn leave_group_outside(s: &mut State, at: V2) {
    let Some(entered) = s.entered_group() else { return };
    let Some(host) = host(s) else { return };
    let scene = &s.canvases[host.canvas].scene;
    let held = host.pcb.bounds(scene, &HashSet::from([entered]));
    if held.is_some_and(|(lo, hi)| at.x < lo.x || at.x > hi.x || at.y < lo.y || at.y > hi.y) {
        s.leave_group(false);
    }
}

fn area_items(s: &State, area: &Area) -> Vec<Kiid> {
    let Some(host) = host(s) else { return Vec::new() };
    let (pcb, board) = (host.pcb, host.board);
    let scene = &s.canvases[host.canvas].scene;
    let filter = &s.tools.select.filter;
    let shown = |item: Painted| box_of(scene, pcb.handles(item));
    let mut bounds = Box2I::default();
    let poly;
    let test = match area {
        Area::Rect { lo, hi, touching } => {
            bounds.compute(&[*lo, *hi]);
            let mut rect = Box2I::default();
            rect.compute(&[mirror(s, *lo), mirror(s, *hi)]);
            SelectionArea::Rect(item_hit::Area { rect, contained: !touching })
        }
        Area::Lasso { points, touching } => {
            bounds.compute(points);
            let corners: Vec<_> = points.iter().map(|&p| mirror(s, p)).collect();
            poly = ShapeLineChain::from_points(&corners, true);
            SelectionArea::Lasso(&poly, !touching)
        }
    };
    let connections = s.engine.as_ref().filter(|_| !host.footprint_editor).and_then(|engine| engine.design().connectivity());
    let hit = test.on_board(board, connections);
    let held = |item: ItemId, (lo, hi): (V2, V2)| {
        bounds.intersects(&Box2I::by_corners(lo, hi)) && hit(item).unwrap_or_else(|| area.takes((lo, hi)))
    };
    let mut taken = Vec::new();
    if host.footprint_editor {
        let visible = |item: Painted| pcb.handles(item).iter().any(|&handle| scene.handle_shown(handle));
        for (f, fp) in board.footprints.iter().enumerate() {
            let fields = (0..fp.fields.len()).map(move |k| Painted::FpField(f, k));
            for painted in footprint_parts(board, f).skip(1).chain(fields) {
                if let Some(item) = engine_item(painted)
                    && visible(painted)
                    && shown(painted).is_some_and(|b| held(item, b))
                    && filter.board_passes(host.canvas, board, item, true)
                {
                    taken.push(item.uuid(board));
                }
            }
        }
        return taken;
    }
    let mut pads = Vec::new();
    for (f, fp) in board.footprints.iter().enumerate().filter(|&(f, _)| footprint_shown(&host, f)) {
        if let Some(b) = pcb.footprint_box(f, true)
            && held(ItemId::Footprint(f as u32), b)
            && filter.board_passes(BOARD, board, ItemId::Footprint(f as u32), true)
        {
            taken.push(fp.uuid);
            continue;
        }
        for p in 0..fp.pads.len() {
            let item = ItemId::Pad { footprint: f as u32, pad: p as u32 };
            if shown(Painted::FpPad(f, p)).is_some_and(|b| held(item, b)) && filter.board_passes(BOARD, board, item, true) {
                pads.push(item.uuid(board));
            }
        }
    }
    let loose = (0..board.tracks.len()).map(Painted::Track).chain((0..board.drawings.len()).map(Painted::Drawing)).chain((0..board.zones.len()).map(Painted::Zone)).chain((0..board.points.len()).map(Painted::Point));
    for painted in loose {
        let Some(item) = engine_item(painted) else { continue };
        if shown(painted).is_some_and(|b| held(item, b)) && filter.board_passes(BOARD, board, item, true) {
            taken.push(item.uuid(board));
        }
    }
    if taken.is_empty() { pads } else { taken }
}

pub fn net_items(s: &State) -> Vec<Kiid> {
    let Some(board) = s.board() else { return Vec::new() };
    let mut nets: HashSet<i32> = HashSet::new();
    let mut each = |item: ItemId| {
        if s.selected.contains(&item.uuid(board))
            && let Some(net) = item.net(board).filter(|&n| n > 0)
        {
            nets.insert(net);
        }
    };
    (0..board.tracks.len() as u32).for_each(|i| each(ItemId::Track(i)));
    (0..board.zones.len() as u32).for_each(|i| each(ItemId::Zone(i)));
    (0..board.drawings.len() as u32).for_each(|i| each(ItemId::Drawing(i)));
    for (f, fp) in board.footprints.iter().enumerate() {
        (0..fp.pads.len() as u32).for_each(|p| each(ItemId::Pad { footprint: f as u32, pad: p }));
    }
    items_on_nets(s, &nets)
}

pub fn items_on_nets(s: &State, nets: &HashSet<i32>) -> Vec<Kiid> {
    let Some(board) = s.board() else { return Vec::new() };
    let filter = &s.tools.select.filter;
    let on_net = |item: ItemId| item.net(board).is_some_and(|n| nets.contains(&n)) && filter.board_passes(BOARD, board, item, true);
    let tracks = (0..board.tracks.len() as u32).map(ItemId::Track);
    let shapes = (0..board.drawings.len() as u32).map(ItemId::Drawing).filter(|&i| i.kicad_type(board) == PCB_SHAPE_T);
    tracks.chain(shapes).filter(|&i| on_net(i)).map(|i| i.uuid(board)).collect()
}
