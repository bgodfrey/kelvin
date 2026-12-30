use super::*;
use crate::core::pcb_route_field as field;
use crate::core::pcb_route_verify::is_clean;
use crate::pcb::design_settings::BoardDesignSettings;

struct Run {
    slot: usize,
    line: Track,
    ids: BTreeSet<Kiid>,
}

fn runs(pass: &Pass, log: &[Entry], board: &Board, minimum: f64) -> Vec<Run> {
    let replaced: BTreeSet<_> = log.iter().flat_map(|e| &e.changes).filter_map(replaced).collect();
    let mut by_end = BTreeMap::<_, Vec<_>>::new();
    let mut vias = BTreeSet::new();
    let mut tracks = Vec::new();
    for (slot, entry) in log.iter().enumerate() {
        for change in &entry.changes {
            let BoardChange::Add { item, group: None } = change else { continue };
            if replaced.contains(&item.uuid()) || pass.plan.protect.kept(board, item) {
                continue;
            }
            match item {
                BoardTrack::Via(v) if !v.locked && v.layer_pair() == (F_CU, B_CU) => {
                    vias.insert((v.net, v.pos));
                }
                BoardTrack::Track(t) if !t.locked && t.mid.is_none() && !t.has_solder_mask && matches!(t.layer, F_CU | B_CU) => {
                    for p in [t.start, t.end] {
                        by_end.entry((t.net, t.layer, p)).or_default().push((slot, t));
                    }
                    tracks.push((slot, t));
                }
                _ => {}
            }
        }
    }
    let mut result = Vec::new();
    for (slot, t) in tracks {
        for start in [t.start, t.end] {
            if !vias.contains(&(t.net, start)) || !pass.eligible_run(t.net) || pass.plan.plane_nets.contains(&t.net) {
                continue;
            }
            let mut ids = BTreeSet::new();
            let mut at = start;
            let mut next = t;
            loop {
                if !ids.insert(next.uuid) {
                    break;
                }
                at = if next.start == at { next.end } else { next.start };
                if vias.contains(&(t.net, at)) {
                    if start < at && apart(start, at) >= minimum {
                        result.push(Run {
                            slot,
                            line: Track { start, end: at, ..t.clone() },
                            ids,
                        });
                    }
                    break;
                }
                let Some([a, b]) = by_end.get(&(t.net, t.layer, at)).map(Vec::as_slice) else {
                    break;
                };
                let (other, u) = if a.1.uuid == next.uuid { *b } else { *a };
                if other != slot {
                    break;
                }
                next = u;
            }
        }
    }
    let data = crate::pcb::connectivity::ConnectivityData::build(&mut board.clone());
    let items = &data.algo.list.items;
    let mut contacts = BTreeMap::new();
    for item in items.iter().filter(|i| i.valid() && matches!(i.parent, ItemRef::Track(_))) {
        contacts.insert(board.item_uuid(item.parent), item.connected_items());
    }
    result.retain(|r| {
        r.ids.iter().all(|id| {
            contacts.get(id).is_some_and(|links| {
                links.iter().all(|&i| {
                    let other = items[i].parent;
                    match board.item(other) {
                        Item::Via(v) => v.pos == r.line.start || v.pos == r.line.end,
                        Item::Track(_) => r.ids.contains(&board.item_uuid(other)),
                        _ => false,
                    }
                })
            })
        })
    });

    result.sort_by_key(|r| apart(r.line.start, r.line.end) as i64);
    result
}

fn route(pass: &Pass, board: &Board, track: &Track, outer: bool, ids: &mut CopperIds) -> Result<Option<Vec<BoardChange>>, CommandError> {
    let plan = pass.plan;
    let Track {
        net,
        start: from,
        end: to,
        width,
        layer,
        ..
    } = *track;
    let design = BoardDesignSettings::load(pass.inputs.project_file(), board);
    let mut spec = pass.rules.borrow_mut();
    let mut sizes = spec.sizes(net, layer, from);
    let drill = design.min_through_drill;
    let diameter = design.vias_min_size.max(drill.saturating_add(design.vias_min_annular_width.saturating_mul(2)));
    if outer && (drill <= 0 || diameter <= drill || diameter > sizes.via_diameter) {
        return Ok(None);
    }
    sizes.via_diameter = diameter;
    sizes.via_drill = drill;
    let layers: Vec<_> = plan
        .searched
        .iter()
        .copied()
        .filter(|&l| {
            matches!(l, F_CU | B_CU) == outer
                && plan.allows(net, l)
                && spec.allows_track(net, l, from)
                && (outer
                    || !board.tracks.iter().any(
                        |item| matches!(item, BoardTrack::Track(t) if t.net == net && t.layer == l && [t.start, t.end].iter().any(|&p| p == from || p == to)),
                    ))
        })
        .collect();
    if layers.is_empty() || outer && !layers.contains(&layer) {
        return Ok(None);
    }
    let paired = spec.net(net).is_some_and(|net| net.partner.is_some());
    let mut tool = pass.inputs.build(board)?;
    tool.use_command_settings();
    let mut ban = ViaBan::of(board, &[], diameter, drill, tool.hole_to_hole_min());
    ban.approach(&[net].into(), drill);
    let ends = if outer { vec![layer] } else { layers.clone() };
    let request = field::Request {
        job: pass.job,
        keepouts: plan.dfm.then_some(&plan.keepouts),
        experiment: plan.experiment,
        directions: (!paired).then_some(&plan.directions),
        plane: plan.map.penalty(plan, net, false, None),
        no_via: &|p| !ban.clear(p),
        net: net_handle(net),
        partner: None,
        from,
        to,
        source: ends.clone(),
        target: ends,
        layers,
        width,
        diameter,
        drill,
        vias: outer,
        via_cost: if paired { plan.pair_via_cost } else { plan.via_cost }.max(i64::from(width) * 30),
        retry_max: plan.retry_max,
        at_end: &|p| p == from || p == to,
        own: None,
        area: None,
        allows: None,
        bias: None,
        guard: None,
    };
    let mut store = field::TileStore::default();
    store.sync(board, &[], tool.clearances_read_only_item_classes());
    let Ok(found) = field::search(&mut tool, &request, true, &[], &mut store) else {
        return Ok(None);
    };
    let mut changes = Vec::new();
    let mut face = found.start_layer;
    let mut start = from;
    for (end, next) in found.points.iter().map(|p| (p.at, p.via_to)).chain([(to, None)]) {
        if start != end {
            if !tool.segment_free(start, end, face, net_handle(net), width) {
                return Ok(None);
            }
            add(
                ids,
                &mut changes,
                BoardTrack::Track(Track {
                    start,
                    end,
                    layer: face,
                    ..track.clone()
                }),
            );
        }
        if let Some(other) = next {
            if !ban.clear(end) || !spec.permits_via(net, end, diameter, drill) || !tool.via_free(end, net_handle(net), diameter, drill) {
                return Ok(None);
            }
            add(ids, &mut changes, through(net, end, &sizes));
            face = other;
        }
        start = end;
    }
    Ok(changes
        .iter()
        .filter_map(written)
        .all(|item| !plan.protect.kept(board, item))
        .then_some(changes))
}

fn bridge(pass: &Pass, board: &Board, before: &Joins, joins: &Joins, pad: ItemRef, ids: &mut CopperIds) -> Result<Option<Entry>, CommandError> {
    let Item::Pad(p) = board.item(pad) else { return Ok(None) };
    let net = board.item_net(pad);
    if !pass.eligible_run(net) {
        return Ok(None);
    }
    let groups: BTreeSet<_> = before
        .pads()
        .find(|pads| pads.contains(&pad))
        .into_iter()
        .flatten()
        .filter_map(|r| joins.group_of(r))
        .collect();
    let (low, high): (Vec<_>, Vec<_>) = joins
        .fills(net)
        .filter(|(g, ..)| groups.contains(g))
        .map(|(g, _, fill)| (g, fill))
        .partition(|(g, _)| Some(*g) == joins.group_of(pad));

    if low.is_empty() || high.is_empty() {
        return Ok(None);
    }
    let design = BoardDesignSettings::load(pass.inputs.project_file(), board);
    let drill = design.min_through_drill;
    let diameter = design.vias_min_size.max(drill + 2 * design.vias_min_annular_width);
    if drill <= 0 || diameter <= drill {
        return Ok(None);
    }
    let mut sizes = pass.rules.borrow_mut().sizes(net, F_CU, p.pos);
    sizes.via_diameter = diameter;
    sizes.via_drill = drill;
    let mut tool = pass.inputs.build(board)?;
    tool.use_command_settings();
    let ban = ViaBan::of(board, &[], diameter, drill, tool.hole_to_hole_min());
    let mut sites = Vec::new();
    for x in -100..=100 {
        for y in -100..=100 {
            sites.push((x * x + y * y, x, y));
        }
    }
    sites.sort_unstable();
    for (_, x, y) in sites {
        if pass.job.cancelled() {
            break;
        }
        let (Some(px), Some(py)) = (p.pos.x.checked_add(x * 50_000), p.pos.y.checked_add(y * 50_000)) else {
            continue;
        };
        let at = V2::new(px, py);
        if low
            .iter()
            .any(|(_, a)| a.contains_point(at) && high.iter().any(|(_, b)| b.layer != a.layer && b.contains_point(at)))
            && ban.clear(at)
            && pass.rules.borrow_mut().permits_via(net, at, diameter, drill)
            && tool.via_free(at, net_handle(net), diameter, drill)
        {
            let mut changes = Vec::new();
            let via = through(net, at, &sizes);
            if pass.plan.protect.kept(board, &via) {
                continue;
            }
            add(ids, &mut changes, via);

            return Ok(Some(Entry {
                of: Vec::new(),
                changes,
                narrowed: None,
            }));
        }
    }
    Ok(None)
}

fn attempt(pass: &mut Pass, log: &[Entry], board: &Board, pair: [(usize, Track); 2]) -> Result<Option<Vec<Entry>>, CommandError> {
    let track = &pair[0].1;
    let runs = runs(pass, log, board, f64::from(track.width) * 80.);
    if runs.is_empty() {
        return Ok(None);
    }
    let mut ids = CopperIds::new(board, []);
    let mut trial = log.to_vec();
    let cut: BTreeSet<_> = runs.iter().flat_map(|r| r.ids.iter().copied()).collect();
    for entry in &mut trial {
        entry.changes.retain(|c| written(c).is_none_or(|t| !cut.contains(&t.uuid())));
    }
    let stripped = board_with(pass.base, &trial);
    let mut routed = stripped.clone();
    let mut actual = log.to_vec();
    for (index, t) in &pair {
        let Some(changes) = route(pass, &routed, t, true, &mut ids)? else {
            return Ok(None);
        };
        crate::core::pcb_route_limits::apply_to_board(&mut routed, &changes);
        actual.push(Entry {
            of: vec![*index],
            changes,
            narrowed: None,
        });
    }
    let mut pending = Vec::new();
    let mut tool = pass.inputs.build(&stripped)?;
    tool.use_command_settings();
    let mut after = pass.inputs.build(&routed)?;
    after.use_command_settings();
    for run in runs {
        if log[run.slot].changes.iter().filter_map(written).any(|item| {
            matches!(item, BoardTrack::Track(t) if run.ids.contains(&t.uuid)
                && !after.segment_free(t.start, t.end, t.layer, net_handle(t.net), t.width)
                && tool.segment_free(t.start, t.end, t.layer, net_handle(t.net), t.width))
        }) {
            actual[run.slot].changes.retain(|c| written(c).is_none_or(|t| !run.ids.contains(&t.uuid())));
            pending.push(run);
        }
    }

    for run in pending {
        if pass.job.cancelled() {
            return Ok(None);
        }
        let current = board_with(pass.base, &actual);
        let Some(changes) = route(pass, &current, &run.line, false, &mut ids)? else {
            return Ok(None);
        };
        actual[run.slot].changes.extend(changes);
    }
    let before = Joins::new(board);
    for count in 0..=4 {
        let mut filled = board_with(pass.base, &actual);
        if planes::refill(&mut filled, pass.inputs, pass.job, true).is_err() {
            break;
        }
        let joins = Joins::new(&filled);
        let lost = before.split_off(&joins);

        let Some(&pad) = lost.first() else {
            if joins.unconnected_nets().any(|n| pair.iter().any(|(_, t)| t.net == n)) {
                break;
            }
            if !is_clean(pass.plan, pass.base, pass.inputs, &actual, pass.fills, pass.job) {
                pass.fills.severed = None;
                break;
            }
            let read = crate::core::pcb_route_check::settle(pass.plan, pass.base, pass.inputs, &mut actual, &mut BTreeMap::new(), pass.job);
            return Ok((read.unjoined == 0 && read.dangling_removed == 0 && !pass.job.cancelled()).then_some(actual));
        };
        if count == 4 {
            break;
        }
        let Some(entry) = bridge(pass, &filled, &before, &joins, pad, &mut ids)? else {
            break;
        };
        actual.push(entry);
    }
    Ok(None)
}

pub(super) fn recover(pass: &mut Pass, log: &mut Vec<Entry>, failed: &mut BTreeMap<usize, String>) -> Result<bool, CommandError> {
    for &index in failed.keys() {
        let c = pass.plan.connections[index];
        let Some(partner) = pass
            .rules
            .borrow()
            .net(c.net)
            .and_then(|n| n.partner.filter(|_| n.skew.is_some() && n.uncoupled_max.is_some()))
        else {
            continue;
        };
        let Some(other) = failed.keys().copied().find(|&i| i > index && pass.plan.connections[i].net == partner) else {
            continue;
        };
        let mut board = board_with(pass.base, log);
        let make = |i: usize| {
            let c = pass.plan.connections[i];
            if pass.job.cancelled() || !pass.plan.layers_for[i].vias || !matches!((c.source, c.target), (ItemRef::Pad { .. }, ItemRef::Pad { .. })) {
                return None;
            }
            let [layer] = layers_of(&board, c.source)[..] else { return None };
            if layers_of(&board, c.target) != [layer] || board.tracks.iter().any(|t| t.net() == c.net) {
                return None;
            }
            let width = pass.rules.borrow_mut().sizes(c.net, layer, c.from).width;
            if width <= 0
                || apart(c.from, c.to) < f64::from(width) * 100.
                || pass.plan.windows.contains_key(&c.net)
                || pass.plan.plane_nets.contains(&c.net)
                || pass
                    .plan
                    .net_intent(c.net)
                    .is_some_and(|i| i.skip || i.protect || i.vias() > 1 || i.min_width_nm.is_some() || i.width_nm.is_some())
                || board
                    .drawings
                    .iter()
                    .any(|d| matches!(d, crate::pcb::item::Drawing::Shape(s) if s.net == c.net))
            {
                return None;
            }
            Some((
                i,
                Track {
                    net: c.net,
                    layer,
                    start: c.from,
                    end: c.to,
                    width,
                    mid: None,
                    uuid: Kiid::NIL,
                    locked: false,
                    has_solder_mask: false,
                    local_solder_mask_margin: None,
                },
            ))
        };
        let (Some(a), Some(b)) = (make(index), make(other)) else { continue };
        if planes::refill(&mut board, pass.inputs, pass.job, true).is_err() {
            break;
        }
        for pair in [[a.clone(), b.clone()], [b, a]] {
            if let Some(trial) = attempt(pass, log, &board, pair)? {
                *log = trial;
                failed.remove(&index);
                failed.remove(&other);
                return Ok(true);
            }
        }
    }
    Ok(false)
}
