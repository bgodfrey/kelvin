// Port of KiCad 10.0.8 pcbnew/tools/pcb_selection_tool.cpp: SelectMultiple with the touching and window rules of a zone,
// selectAllItemsOnNet and the leaving of an entered group.

use super::*;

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
    let held = |painted: Painted| match painted {
        Painted::Zone(z) => shown(painted).is_some_and(|b| zone_taken(area, &board.zones[z].outline, |p| mirror(s, p), b)),
        Painted::FpZone(f, z) => shown(painted).is_some_and(|b| zone_taken(area, &board.footprints[f].zones[z].outline, |p| mirror(s, p), b)),
        _ => shown(painted).is_some_and(|b| area.takes(b)),
    };
    let mut taken = Vec::new();
    if host.footprint_editor {
        let visible = |item: Painted| pcb.handles(item).iter().any(|&handle| scene.handle_shown(handle));
        for (f, fp) in board.footprints.iter().enumerate() {
            let fields = (0..fp.fields.len()).map(move |k| Painted::FpField(f, k));
            for painted in footprint_parts(board, f).skip(1).chain(fields) {
                if let Some(item) = engine_item(painted)
                    && visible(painted)
                    && held(painted)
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
            && area.takes(b)
            && filter.board_passes(BOARD, board, ItemId::Footprint(f as u32), true)
        {
            taken.push(fp.uuid);
            continue;
        }
        for p in 0..fp.pads.len() {
            let item = ItemId::Pad { footprint: f as u32, pad: p as u32 };
            if shown(Painted::FpPad(f, p)).is_some_and(|b| area.takes(b)) && filter.board_passes(BOARD, board, item, true) {
                pads.push(item.uuid(board));
            }
        }
    }
    let loose = (0..board.tracks.len()).map(Painted::Track).chain((0..board.drawings.len()).map(Painted::Drawing)).chain((0..board.zones.len()).map(Painted::Zone)).chain((0..board.points.len()).map(Painted::Point));
    for painted in loose {
        let Some(item) = engine_item(painted) else { continue };
        if held(painted) && filter.board_passes(BOARD, board, item, true) {
            taken.push(item.uuid(board));
        }
    }
    if taken.is_empty() { pads } else { taken }
}

fn zone_taken(area: &Area, outline: &[LineChain], seen: impl Fn(V2) -> V2, bounds: (V2, V2)) -> bool {
    let shown: Vec<Vec<V2>> = outline.iter().filter(|chain| !chain.points.is_empty()).map(|chain| chain.points.iter().map(|&p| seen(p)).collect()).collect();
    let chains = || shown.iter().map(Vec::as_slice);
    match area {
        Area::Rect { touching: false, .. } => area.takes(bounds),
        Area::Rect { lo, hi, touching: true } => {
            let all: Vec<V2> = chains().flatten().copied().collect();
            let held = |p: V2| p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y;
            let sides = [*lo, V2::new(hi.x, lo.y), *hi, V2::new(lo.x, hi.y)];
            let meets = |a: V2, b: V2| held(a) || held(b) || (0..4).any(|k| select::crosses(a, b, sides[k], sides[(k + 1) % 4]));
            area.takes(bounds) && (0..all.len()).any(|i| held(all[i]) || meets(all[i], all[(i + 1) % all.len()]))
        }
        Area::Lasso { points, touching } => {
            let mut segments = chains().flat_map(|c| (0..c.len()).map(move |i| (c[i], c[(i + 1) % c.len()])));
            let crosses = |(a, b): (V2, V2)| select::edges(points).any(|(p, q)| select::crosses(a, b, p, q));
            if *touching {
                segments.any(|s| select::inside(points, s.0) || crosses(s))
            } else {
                chains().next().is_some_and(|c| select::inside(points, c[0])) && !segments.any(crosses)
            }
        }
    }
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
