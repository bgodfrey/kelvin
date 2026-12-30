mod joint;

use super::*;
use crate::pcb::layer::PcbLayerId;

struct Branch {
    via: Via,
    face: Track,
    inner: Track,
    slot: usize,
    cut: BTreeSet<Kiid>,
}

fn branch(via: &Via, slot: usize, tracks: &[&Track], face: PcbLayerId) -> Option<Branch> {
    let mut cut = BTreeSet::from([via.uuid]);
    let mut legs = Vec::new();
    for &t in tracks.iter().filter(|t| t.net == via.net && (t.start == via.pos || t.end == via.pos)) {
        let mut leg = t.clone();
        leg.start = via.pos;
        leg.end = if t.start == via.pos { t.end } else { t.start };
        cut.insert(t.uuid);
        loop {
            let mut next = tracks
                .iter()
                .filter(|u| u.net == via.net && u.layer == t.layer && !cut.contains(&u.uuid) && (u.start == leg.end || u.end == leg.end));
            let Some(u) = next.next() else { break };
            if next.next().is_some() || u.width != t.width {
                return None;
            }
            cut.insert(u.uuid);
            leg.end = if leg.end == u.start { u.end } else { u.start };
        }
        legs.push(leg);
    }
    legs.sort_by_key(|t| t.layer != face);
    let [outer, inner] = legs.as_slice() else {
        return None;
    };
    (outer.layer == face && !matches!(inner.layer, F_CU | B_CU)).then(|| Branch {
        via: via.clone(),
        face: outer.clone(),
        inner: inner.clone(),
        slot,
        cut,
    })
}

impl Pass<'_> {
    pub(super) fn chain(&mut self, log: &[Entry], board: &Board, index: usize, stub: &Track, sizes: &Sizes, pending: &BTreeMap<usize, String>) -> Result<Option<Vec<Entry>>, CommandError> {
        let face = if stub.layer == F_CU { B_CU } else { F_CU };
        let diameter = sizes.via_diameter;
        let d = f64::from(diameter);
        let replaced: BTreeSet<_> = log.iter().flat_map(|e| &e.changes).filter_map(replaced).collect();
        let mut vias = Vec::new();
        let mut tracks = Vec::new();
        for (slot, e) in log.iter().enumerate() {
            if e.narrowed.is_some() {
                continue;
            }
            for change in &e.changes {
                let BoardChange::Add { item, group: None } = change else {
                    continue;
                };
                if replaced.contains(&item.uuid()) || self.plan.protect.kept(board, item) {
                    continue;
                }
                match item {
                    BoardTrack::Track(t) if !t.locked && t.mid.is_none() && !t.has_solder_mask => tracks.push(t),
                    BoardTrack::Via(v) if !v.locked && v.layer_pair() == (F_CU, B_CU) => vias.push((slot, v)),
                    _ => {}
                }
            }
        }
        let Some(target) = vias
            .iter()
            .filter(|(_, v)| v.net == stub.net && apart(v.pos, stub.end) < d * 4.)
            .map(|(_, v)| v.pos)
            .min_by_key(|&p| apart(p, stub.end) as i64)
        else {
            return Ok(None);
        };
        let mut branches: Vec<_> = vias
            .iter()
            .filter(|(_, v)| {
                v.net != stub.net
                    && apart(v.pos, stub.start) < d * 13.
                    && v.padstack.drill.size.x == sizes.via_drill
                    && v.padstack.copper_layer(F_CU).shape.size.x == diameter
                    && self.eligible_run(v.net)
                    && !self.plan.plane_nets.contains(&v.net)
            })
            .filter_map(|&(slot, v)| branch(v, slot, &tracks, face))
            .collect();
        branches.sort_by_key(|b| apart(b.via.pos, stub.start) as i64);
        let mut budget = 6;
        for first in &branches {
            if apart(first.via.pos, stub.start) > 7. * d || apart(first.face.end, first.via.pos) > 2. * d {
                continue;
            }
            for second in &branches {
                if second.via.net == first.via.net || apart(first.via.pos, second.via.pos) > 2. * d || apart(second.face.end, second.via.pos) < 3. * d {
                    continue;
                }
                for last in &branches {
                    if [first.via.net, second.via.net].contains(&last.via.net) || apart(second.via.pos, last.via.pos) > 4. * d {
                        continue;
                    }
                    let alt = vias
                        .iter()
                        .filter(|(_, v)| {
                            v.net == last.via.net
                                && v.pos != last.via.pos
                                && v.pos != last.inner.end
                                && tracks.iter().any(|t| t.net == v.net && t.layer == face && (t.start == v.pos || t.end == v.pos))
                        })
                        .min_by_key(|(_, v)| apart(v.pos, last.face.end) as i64);
                    let Some((alt_slot, v)) = alt else { continue };
                    if budget == 0 || self.job.cancelled() {
                        return Ok(None);
                    }
                    budget -= 1;
                    if pending.len() > 1
                        && let Some(other) = branch(v, *alt_slot, &tracks, face)
                        && let Some(ok) = self.joint(log, board, index, stub, sizes, pending, &vias, &tracks, [first, second, last, &other], target)?
                    {
                        return Ok(Some(ok));
                    }
                    let mut trial = log.to_vec();
                    for e in &mut trial {
                        e.changes
                            .retain(|ch| written(ch).is_none_or(|t| ![first, second, last].iter().any(|relocated| relocated.cut.contains(&t.uuid()))));
                    }
                    let mut ids = CopperIds::new(board, &[]);
                    trial.push(Entry {
                        of: vec![index],
                        changes: Vec::new(),
                        narrowed: None,
                    });
                    let slot = trial.len() - 1;
                    let bridge = Track {
                        start: v.pos,
                        ..last.inner.clone()
                    };
                    if !self.link(&mut trial, last.slot, &bridge, &mut ids, false)? {
                        continue;
                    }
                    let Some(exit) = self.site(&trial, stub.net, first.via.pos, sizes, diameter / 2, 2 * PAD_ERROR, 0)? else {
                        continue;
                    };
                    add(&mut ids, &mut trial[slot].changes, through(stub.net, exit, sizes));
                    let feed = Track { end: exit, ..stub.clone() };
                    if !self.link(&mut trial, slot, &feed, &mut ids, false)? {
                        continue;
                    }
                    let Some(shifted) = self.site(&trial, first.via.net, second.via.pos, sizes, diameter / 3, 2 * PAD_ERROR, 0)? else {
                        continue;
                    };
                    add(&mut ids, &mut trial[first.slot].changes, through(first.via.net, shifted, sizes));
                    if !self.reconnect(&mut trial, first, shifted, &mut ids, false)? {
                        continue;
                    }
                    let middle = Track {
                        start: exit,
                        end: target,
                        layer: first.inner.layer,
                        ..stub.clone()
                    };
                    if !self.link(&mut trial, slot, &middle, &mut ids, true)? {
                        continue;
                    }
                    for skip in [0, diameter * 2] {
                        let Some(relocated) = self.site(&trial, second.via.net, last.via.pos, sizes, diameter * 4, stub.width.max(50_000) / 2, skip)? else {
                            continue;
                        };
                        let mut next = trial.clone();
                        add(&mut ids, &mut next[second.slot].changes, through(second.via.net, relocated, sizes));
                        if !self.reconnect(&mut next, second, relocated, &mut ids, true)? {
                            continue;
                        }
                        if let Some(ok) = self.settled(next)? {
                            let mut after = board_with(self.base, &ok);
                            if planes::refill(&mut after, self.inputs, self.job, true).is_err() {
                                continue;
                            }
                            let joins = Joins::new(&after);
                            let conn = self.plan.connections[index];
                            if joins.joined(conn.source, conn.target) && Joins::new(board).lost_pad(&joins).is_none() {
                                return Ok(Some(ok));
                            }
                        }
                    }
                }
            }
        }
        Ok(None)
    }

    #[allow(clippy::too_many_arguments)]
    fn sites(&self, board: &Board, net: i32, center: V2, sizes: &Sizes, range: std::ops::RangeInclusive<i32>, step: i32, approach: bool) -> Result<BTreeSet<V2>, CommandError> {
        let mut tool = self.inputs.build(board)?;
        tool.use_command_settings();
        let (d, h) = (sizes.via_diameter, sizes.via_drill);
        let mut ban = ViaBan::of(board, &[], d, h, tool.hole_to_hole_min());
        if approach {
            ban.approach(&BTreeSet::from([net]), h);
        }
        let n = (range.end() / step).min(if approach { 150 } else { 50 });
        let mut points = BTreeSet::new();
        for x in -n..=n {
            if self.job.cancelled() {
                return Ok(BTreeSet::new());
            }
            for y in -n..=n {
                let p = center + V2::new(x, y) * step;
                let distance = apart(p, center) as i32;
                if range.contains(&distance)
                    && ban.clear(p)
                    && tool.via_free(p, net_handle(net), d, h)
                    && !self.plan.protect.kept(board, &through(net, p, sizes))
                    && self.rules.borrow_mut().permits_via(net, p, d, h)
                {
                    points.insert(p);
                }
            }
        }
        Ok(points)
    }

    #[allow(clippy::too_many_arguments)]
    fn site(&self, log: &[Entry], net: i32, center: V2, sizes: &Sizes, radius: i32, step: i32, skip: i32) -> Result<Option<V2>, CommandError> {
        let board = board_with(self.base, log);
        let points = self.sites(&board, net, center, sizes, skip..=radius, step, false)?;
        let site = points.iter().copied().min_by_key(|&p| {
            let neighbors = (-3..=3)
                .flat_map(|x| (-3..=3).map(move |y| (x, y)))
                .filter(|&(x, y)| x * x + y * y <= 9 && points.contains(&(p + V2::new(x, y) * step)))
                .count();
            (Reverse(neighbors), apart(p, center) as i64)
        });
        Ok(site)
    }

    fn reconnect(&self, log: &mut [Entry], branch: &Branch, site: V2, ids: &mut CopperIds, change_layer: bool) -> Result<bool, CommandError> {
        let face = Track {
            start: branch.face.end,
            end: site,
            ..branch.face.clone()
        };
        let inner = Track {
            start: site,
            ..branch.inner.clone()
        };
        Ok(self.link(log, branch.slot, &face, ids, false)? && self.link(log, branch.slot, &inner, ids, change_layer)?)
    }

    fn link(&self, log: &mut [Entry], slot: usize, track: &Track, ids: &mut CopperIds, inner: bool) -> Result<bool, CommandError> {
        let board = board_with(self.base, log);
        let mut tool = self.inputs.build(&board)?;
        tool.use_command_settings();
        let layers = std::iter::once(track.layer).chain(
            self.plan
                .searched_layers()
                .iter()
                .copied()
                .filter(|l| inner && *l != track.layer && !matches!(*l, F_CU | B_CU)),
        );
        for layer in layers {
            if !self.plan.allows(track.net, layer) || (inner && !self.plan.searched_layers().contains(&layer)) {
                continue;
            }
            let t = Track { layer, ..track.clone() };
            if let Some(points) = (!matches!(t.layer, F_CU | B_CU))
                .then(|| search(&mut tool, self.job, &t, None, t.width.max(25_000)))
                .flatten()
                .or_else(|| path(&mut tool, self.job, &t, None))
                .or_else(|| search(&mut tool, self.job, &t, None, (t.width / 4).max(15_000)))
            {
                let changes = &mut log[slot].changes;
                let start = changes.len();
                trace(ids, changes, &t, &points);
                if changes[start..].iter().filter_map(written).all(|item| !self.plan.protect.kept(&board, item)) {
                    return Ok(true);
                }
                changes.truncate(start);
                return Ok(false);
            }
        }
        Ok(false)
    }
}
