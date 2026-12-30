use super::*;

struct Junction {
    cut: BTreeSet<Kiid>,
    legs: Vec<Track>,
    pad: V2,
}

fn junction(board: &Board, via: &Via, tracks: &[&Track], face: PcbLayerId, diameter: i32) -> Option<Junction> {
    let mut cut = BTreeSet::from([via.uuid]);
    let mut legs = Vec::new();
    for &start in tracks.iter().filter(|t| t.net == via.net && [t.start, t.end].contains(&via.pos)) {
        let mut points = BTreeSet::from([via.pos]);
        let mut ends = BTreeSet::new();
        while let Some(p) = points.pop_first() {
            let mut leaf = true;
            for &t in tracks.iter().filter(|t| t.net == via.net && t.layer == start.layer && [t.start, t.end].contains(&p)) {
                if !cut.insert(t.uuid) {
                    continue;
                }
                if t.width != start.width {
                    return None;
                }
                leaf = false;
                let q = if t.start == p { t.end } else { t.start };
                if t.layer != face && apart(via.pos, q) > f64::from(diameter) * 4. {
                    ends.insert(q);
                } else {
                    points.insert(q);
                }
            }
            if leaf && apart(via.pos, p) > f64::from(diameter) {
                ends.insert(p);
            }
        }
        if ends.len() != 1 {
            return None;
        }
        for t in tracks.iter().filter(|t| t.net == via.net && t.layer == start.layer && t.width == start.width) {
            if [t.start, t.end].into_iter().all(|p| apart(via.pos, p) <= f64::from(diameter) / 2.) {
                cut.insert(t.uuid);
            }
        }
        legs.push(Track { start: via.pos, end: ends.pop_first()?, ..start.clone() });
    }
    legs.sort_by_key(|t| t.layer != face);
    if legs.len() != 3 || legs[0].layer != face {
        return None;
    }
    let pad = board
        .footprints
        .iter()
        .flat_map(|f| &f.pads)
        .filter(|p| p.net == via.net && apart(p.pos, legs[0].end) <= f64::from(legs[0].width))
        .min_by_key(|p| apart(p.pos, legs[0].end) as i64)?
        .pos;
    Some(Junction { cut, legs, pad })
}

impl Pass<'_> {
    fn joint_links(
        &self,
        log: &mut [Entry],
        ids: &mut CopperIds,
        tracks: impl IntoIterator<Item = (usize, Track)>,
        inner: bool,
    ) -> Result<bool, CommandError> {
        for (slot, track) in tracks {
            if !self.link(log, slot, &track, ids, inner)?
                && (!inner || !self.link(log, slot, &Track { start: track.end, end: track.start, ..track.clone() }, ids, inner)?)
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn openings(&self, board: &Board, net: i32, center: V2, sizes: &Sizes, radius: i32, step: i32) -> Result<Vec<V2>, CommandError> {
        let mut sites: Vec<_> = self.sites(board, net, center, sizes, 0..=radius, step, true)?.into_iter().collect();
        sites.sort_by_key(|&p| apart(p, center) as i64);
        Ok(sites)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn joint(
        &mut self,
        log: &[Entry],
        board: &Board,
        index: usize,
        stub: &Track,
        sizes: &Sizes,
        pending: &BTreeMap<usize, String>,
        vias: &[(usize, &Via)],
        tracks: &[&Track],
        branches: [&Branch; 4],
        target: V2,
    ) -> Result<Option<Vec<Entry>>, CommandError> {
        let [first, second, last, other] = branches;
        let d = sizes.via_diameter;
        if apart(last.face.end, other.face.end) > f64::from(stub.width)
            || other.via.padstack.drill.size.x != sizes.via_drill
            || other.via.padstack.copper_layer(F_CU).shape.size.x != d
            || last.face.width != other.face.width
        {
            return Ok(None);
        }
        for &i in pending.keys() {
            let c = self.plan.connections[i];
            if c.net == stub.net
                || branches.iter().any(|br| br.via.net == c.net)
                || !self.eligible_run(c.net)
                || self.plan.plane_nets.contains(&c.net)
                || !self.plan.layers_for[i].vias
                || !self.plan.allows(c.net, stub.layer)
                || ![c.source, c.target].iter().all(|&e| matches!(e, ItemRef::Pad { .. }) && layers_of(board, e) == [stub.layer])
            {
                continue;
            }
            let (a, b) = if apart(c.from, stub.start) < apart(c.to, stub.start) { (c.from, c.to) } else { (c.to, c.from) };
            if apart(a, stub.start) > f64::from(2 * d) || apart(b, stub.end) > f64::from(2 * d) {
                continue;
            }
            let rules = self.rules.borrow_mut().sizes(c.net, stub.layer, a);
            if rules.via_diameter != d || rules.via_drill != sizes.via_drill || self.plan.net_intent(c.net).unwrap().width(rules.width) != stub.width
            {
                continue;
            }
            let sibling = Track { net: c.net, start: a, end: b, ..stub.clone() };
            for &(slot, v) in vias {
                if self.job.cancelled() {
                    return Ok(None);
                }
                if apart(v.pos, last.face.end) > f64::from(8 * d)
                    || branches.iter().any(|br| br.via.net == v.net)
                    || !self.eligible_run(v.net)
                    || self.plan.plane_nets.contains(&v.net)
                    || v.net == stub.net
                    || v.net == c.net
                    || v.padstack.drill.size.x != sizes.via_drill
                    || v.padstack.copper_layer(F_CU).shape.size.x != d
                {
                    continue;
                }
                let Some(j) = junction(board, v, tracks, last.face.layer, d) else { continue };
                if apart(j.pad, last.face.end) > f64::from(2 * d) {
                    continue;
                }
                let mut trial = log.to_vec();
                for e in &mut trial {
                    e.changes
                        .retain(|ch| written(ch).is_none_or(|t| !j.cut.contains(&t.uuid()) && !branches.iter().any(|br| br.cut.contains(&t.uuid()))));
                }
                let s = trial.len();
                trial.push(Entry { of: vec![index, i], changes: Vec::new(), narrowed: None });
                let mut ids = CopperIds::new(board, &[]);
                let bare = board_with(self.base, &trial);
                let pads = self.openings(&bare, v.net, j.pad, sizes, 2 * d, PAD_ERROR)?;
                let Some(near) = pads.iter().take(3).copied().min_by_key(|&p| pads.iter().take(3).map(|&q| apart(p, q) as i64).sum::<i64>()) else {
                    continue;
                };
                let transferred = [(last.slot, last.via.net, v.pos), (second.slot, second.via.net, other.via.pos), (s, stub.net, second.via.pos)];
                let mut tool = self.inputs.build(&bare)?;
                tool.use_command_settings();
                let ban = ViaBan::of(&bare, &[], d, sizes.via_drill, tool.hole_to_hole_min());
                if transferred.iter().any(|&(_, net, p)| {
                    !ban.clear(p)
                        || !tool.via_free(p, net_handle(net), d, sizes.via_drill)
                        || !self.rules.borrow_mut().permits_via(net, p, d, sizes.via_drill)
                        || self.plan.protect.kept(&bare, &through(net, p, sizes))
                }) {
                    continue;
                }
                for (k, net, p) in transferred {
                    add(&mut ids, &mut trial[k].changes, through(net, p, sizes));
                }
                add(&mut ids, &mut trial[slot].changes, through(v.net, near, sizes));
                let legs = j.legs.iter().map(|t| (slot, Track { start: near, ..t.clone() }));
                if !self.joint_links(&mut trial, &mut ids, legs, false)? {
                    continue;
                }
                let Some(out) = self.site(&trial, first.via.net, last.via.pos, sizes, 4 * d, stub.width.max(50_000) / 2, 2 * d)? else { continue };
                add(&mut ids, &mut trial[first.slot].changes, through(first.via.net, out, sizes));
                let partial = board_with(self.base, &trial);
                let mut exits = self.openings(&partial, c.net, first.via.pos, sizes, d, PAD_ERROR)?;
                exits.sort_by_key(|&p| Reverse(apart(p, second.via.pos) as i64));
                let far = self.openings(&partial, c.net, b, sizes, 6 * d, stub.width.max(50_000) / 4)?;
                let mut tried = Vec::new();
                for exit in exits {
                    if tried.len() >= 4 || self.job.cancelled() {
                        break;
                    }
                    if tried.iter().any(|&p| apart(p, exit) < f64::from(stub.width)) {
                        continue;
                    }
                    tried.push(exit);
                    let mut next = trial.clone();
                    add(&mut ids, &mut next[s].changes, through(c.net, exit, sizes));
                    if !self.joint_links(
                        &mut next,
                        &mut ids,
                        [
                            (s, Track { end: exit, ..sibling.clone() }),
                            (s, Track { end: second.via.pos, ..stub.clone() }),
                            (second.slot, Track { start: second.face.end, end: other.via.pos, ..second.face.clone() }),
                            (first.slot, Track { start: first.face.end, end: out, ..first.face.clone() }),
                            (last.slot, Track { start: other.face.end, end: v.pos, ..last.face.clone() }),
                        ],
                        false,
                    )? {
                        continue;
                    }
                    for &end in far.iter().take(5) {
                        let mut candidate = next.clone();
                        add(&mut ids, &mut candidate[s].changes, through(c.net, end, sizes));
                        if !self.link(&mut candidate, s, &Track { start: b, end, ..sibling.clone() }, &mut ids, false)? {
                            continue;
                        }
                        if !self.joint_links(
                            &mut candidate,
                            &mut ids,
                            [
                                (s, Track { start: second.via.pos, end: target, layer: first.inner.layer, ..stub.clone() }),
                                (s, Track { start: exit, end, layer: first.inner.layer, ..sibling.clone() }),
                                (last.slot, Track { start: v.pos, layer: first.inner.layer, ..other.inner.clone() }),
                                (second.slot, Track { start: other.via.pos, ..second.inner.clone() }),
                                (last.slot, Track { start: v.pos, ..last.inner.clone() }),
                                (first.slot, Track { start: out, ..first.inner.clone() }),
                            ],
                            true,
                        )? {
                            continue;
                        }
                        if let Some(ok) = self.settled(candidate)? {
                            let mut after = board_with(self.base, &ok);
                            if planes::refill(&mut after, self.inputs, self.job, true).is_err() {
                                continue;
                            }
                            let joins = Joins::new(&after);
                            let original = self.plan.connections[index];
                            if joins.joined(c.source, c.target)
                                && joins.joined(original.source, original.target)
                                && Joins::new(board).lost_pad(&joins).is_none()
                            {
                                return Ok(Some(ok));
                            }
                        }
                    }
                }
            }
        }
        Ok(None)
    }
}
