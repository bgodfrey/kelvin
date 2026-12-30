use super::*;
use crate::core::pcb_route_limits::apart;
use crate::geom::seg::Seg;
use crate::router::router_tool::RouterTool;

fn offset(points: &[V2], shift: i32) -> Option<Vec<V2>> {
    let lines: Vec<_> = points
        .windows(2)
        .map(|p| {
            let v = (p[1] - p[0]).perpendicular().resize(shift);
            Seg::new(p[0] + v, p[1] + v)
        })
        .collect();
    let mut out = vec![lines.first()?.a];
    for p in lines.windows(2) {
        out.push(p[0].intersect_lines(&p[1]).or_else(|| (p[0].b == p[1].a).then_some(p[0].b))?);
    }
    out.push(lines.last()?.b);
    Some(out)
}

fn midpoint([a, b]: [V2; 2]) -> V2 {
    a + (b - a) / 2.0
}

struct Pair {
    nets: [i32; 2],
    diameter: i32,
    drill: i32,
}

impl Pair {
    fn sites(&self, pass: &Pass, tool: &mut RouterTool, ban: &ViaBan, pads: [V2; 2], layer: PcbLayerId, axis: V2) -> Option<[V2; 2]> {
        let mid = midpoint(pads) + axis.resize(self.diameter * 2);
        let mut rules = pass.rules.borrow_mut();
        let mut candidates = [Vec::new(), Vec::new()];
        let mut gap = tool.hole_to_hole_min() + self.drill;
        for (i, &net) in self.nets.iter().enumerate() {
            let sizes = rules.sizes(net, layer, pads[i]);
            if self.diameter > sizes.via_diameter || !pass.plan.allows(net, layer) {
                return None;
            }
            gap = gap.max(self.diameter + sizes.clearance);
            let mut points = Vec::new();
            for x in -48..=48 {
                for y in -48..=48 {
                    let p = pads[i] + V2::new(x * 25_000, y * 25_000);
                    if ban.clear(p) {
                        points.push(p)
                    }
                }
            }
            let ideal = mid + (pads[i] - midpoint(pads)).resize(gap / 2);
            points.sort_by_key(|&p| apart(p, ideal) as i64);
            for p in points {
                if pass.job.cancelled() {
                    return None;
                }
                if tool.via_free(p, net_handle(net), self.diameter, self.drill)
                    && tool.segment_free(pads[i], p, layer, net_handle(net), sizes.width)
                    && rules.permits_via(net, p, self.diameter, self.drill)
                {
                    candidates[i].push(p);
                    if candidates[i].len() == 96 {
                        break;
                    }
                }
            }
        }

        candidates[0]
            .iter()
            .flat_map(|&a| candidates[1].iter().map(move |&b| [a, b]))
            .filter(|&[a, b]| apart(a, b) >= f64::from(gap))
            .min_by_key(|&[a, b]| {
                (apart(a, b)
                    + apart(mid, midpoint([a, b]))
                    + (axis.resize(1_000_000).dot(a - b).abs() as f64 / 4_000_000.)
                    + apart(a, pads[0]) * 0.01
                    + apart(b, pads[1]) * 0.01) as i64
            })
    }

    fn trunk(&self, pass: &Pass, board: &Board, tool: &mut RouterTool, layer: PcbLayerId, from: V2, to: V2, width: i32) -> Option<Vec<V2>> {
        let plan = pass.plan;
        let net = net_handle(self.nets[0]);
        let request = field::Request {
            job: pass.job,
            keepouts: plan.dfm.then_some(&plan.keepouts),
            experiment: plan.experiment,
            directions: None,
            plane: plan.map.penalty(plan, self.nets[0], false, None),
            no_via: &|_| true,
            net,
            partner: Some(net_handle(self.nets[1])),
            from,
            to,
            source: vec![layer],
            target: vec![layer],
            layers: vec![layer],
            width,
            diameter: self.diameter,
            drill: self.drill,
            vias: false,
            via_cost: plan.pair_via_cost,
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
        let found = field::search(tool, &request, true, &[], &mut store).ok()?;
        let mut path: Vec<_> = found.points.iter().map(|p| p.at).collect();
        path.push(to);
        let mut result = vec![from];
        let mut start = from;
        while start != to {
            let i = path.iter().rposition(|&p| p != start && tool.segment_free(start, p, layer, net, width))?;
            start = path[i];
            result.push(start);
            path.drain(..=i);
        }
        Some(result)
    }
}

pub(super) fn recover(pass: &mut Pass, board: &Board, log: &mut Vec<Entry>, failed: &mut BTreeMap<usize, String>) -> Result<Option<i32>, CommandError> {
    let plan = pass.plan;
    let design = BoardDesignSettings::load(pass.inputs.project_file(), board);
    let drill = design.min_through_drill;
    let diameter = design.vias_min_size.max(drill.saturating_add(design.vias_min_annular_width.saturating_mul(2)));
    if drill <= 0 || diameter <= drill {
        return Ok(None);
    }
    for &first in failed.keys() {
        let net = plan.connections[first].net;
        let Some((mate, skew, max)) = pass
            .rules
            .borrow()
            .net(net)
            .and_then(|n| Some((n.partner?, n.skew.as_ref()?.window.max?, n.uncoupled_max?)))
        else {
            continue;
        };
        if mate <= net || pass.job.cancelled() {
            continue;
        }
        let Some(second) = failed.keys().copied().find(|&j| plan.connections[j].net == mate) else {
            continue;
        };
        let indices = [first, second];
        let nets = [net, mate];

        if indices.iter().any(|&i| !plan.layers_for[i].vias)
            || nets.iter().any(|&n| {
                plan.windows.contains_key(&n)
                    || plan.plane_nets.contains(&n)
                    || plan
                        .net_intent(n)
                        .is_some_and(|i| i.skip || i.vias() > 1 || i.min_width_nm.is_some() || i.width_nm.is_some())
                    || board.tracks.iter().any(|t| t.net() == n)
                    || board.drawings.iter().any(|d| matches!(d,crate::pcb::item::Drawing::Shape(s) if s.net==n))
            })
        {
            continue;
        }

        let mut pads = [[V2::ZERO; 2]; 2];
        let mut valid = true;
        for (i, j) in indices.into_iter().enumerate() {
            let c = &plan.connections[j];
            if !matches!((c.source, c.target), (ItemRef::Pad { .. }, ItemRef::Pad { .. })) {
                valid = false;
                break;
            }
            match (layers_of(board, c.source).as_slice(), layers_of(board, c.target).as_slice()) {
                ([B_CU], [F_CU]) => {
                    pads[0][i] = c.from;
                    pads[1][i] = c.to
                }
                ([F_CU], [B_CU]) => {
                    pads[0][i] = c.to;
                    pads[1][i] = c.from
                }
                _ => {
                    valid = false;
                    break;
                }
            }
        }
        if !valid || pass.job.cancelled() {
            continue;
        }

        let pair = Pair { nets, diameter, drill };
        let mut tool = pass.inputs.build(board)?;
        tool.use_command_settings();
        let mut ban = ViaBan::of(board, &[], diameter, drill, tool.hole_to_hole_min());
        ban.approach(&nets.into(), drill);
        let axis = pads.map(|p| (p[0] - p[1]).perpendicular());
        let sign = if axis[0].dot(midpoint(pads[1]) - midpoint(pads[0])) >= 0 { 1 } else { -1 };
        let [u, v] = axis.map(|d| d * sign);
        let Some(a) = pair.sites(pass, &mut tool, &ban, pads[0], B_CU, u) else {
            continue;
        };
        let Some(b) = pair.sites(pass, &mut tool, &ban, pads[1], F_CU, v) else {
            continue;
        };

        for &layer in plan.searched.iter().rev() {
            if [F_CU, B_CU].contains(&layer)
                || nets
                    .iter()
                    .any(|&n| !plan.allows(n, layer) || !pass.rules.borrow_mut().allows_track(n, layer, a[0]))
            {
                continue;
            }
            let sizes = pass.rules.borrow_mut().sizes(net, layer, a[0]);
            let Some(gap) = sizes.pair_gap else { continue };
            let width = sizes.width;
            if width <= 0 || width != pass.rules.borrow_mut().sizes(mate, layer, a[1]).width {
                continue;
            }
            let half = (width + gap.max(sizes.pair_gap_min) + 2000) / 2;

            for shift in [0, 1, -1, 2, -2, 3, -3] {
                if pass.job.cancelled() {
                    return Ok(None);
                }
                let head = midpoint(a) + u.resize(diameter / 2 + 20_000);
                let tail = midpoint(b) - v.resize(diameter) + v.perpendicular().resize(shift * diameter / 2);
                let Some(mut center) = pair.trunk(
                    pass,
                    board,
                    &mut tool,
                    layer,
                    head + u.resize(diameter * 2),
                    tail - v.resize(diameter / 2),
                    2 * half + width + 30_000,
                ) else {
                    continue;
                };
                center.insert(0, head);
                center.push(tail);
                let mut trial = log.clone();
                let mut ids = CopperIds::new(board, []);
                let mut lengths = [0.; 2];
                for (i, n) in nets.into_iter().enumerate() {
                    let Some(mut line) = offset(&center, if i == 0 { -half * sign } else { half * sign }) else {
                        break;
                    };
                    if apart(a[i], line[0]) + apart(b[i], *line.last().expect("offset has two ends")) > max as f64 {
                        break;
                    }
                    line.insert(0, a[i]);
                    line.push(b[i]);
                    let mut items = Vec::new();
                    for (k, (p, l)) in [(a[i], B_CU), (b[i], F_CU)].into_iter().enumerate() {
                        items.push(trace(pads[k][i], p, l, n, pass.rules.borrow_mut().sizes(n, l, pads[k][i]).width));
                        items.push(through(p, n, diameter, drill));
                    }
                    if line
                        .windows(2)
                        .any(|p| p[0] == p[1] || !tool.segment_free(p[0], p[1], layer, net_handle(n), width))
                    {
                        break;
                    }
                    for p in line.windows(2) {
                        lengths[i] += apart(p[0], p[1]);
                        items.push(trace(p[0], p[1], layer, n, width));
                    }
                    if items.iter().any(|item| plan.protect.kept(board, item)) {
                        break;
                    }
                    let changes: Vec<_> = items
                        .into_iter()
                        .map(|mut item| {
                            ids.assign(&mut item);
                            BoardChange::Add { item, group: None }
                        })
                        .collect();
                    if plan.map.penalty(plan, n, false, None).is_some_and(|p| p.crosses(&changes, n)) {
                        break;
                    }
                    trial.push(Entry {
                        of: vec![indices[i]],
                        changes,
                        narrowed: None,
                    });
                }

                if trial.len() != log.len() + 2 || (lengths[0] - lengths[1]).abs() > skew as f64 {
                    continue;
                }
                let Some(accepted) = pass.settled(trial)? else { continue };
                let mut after = board_with(pass.base, &accepted);
                if planes::refill(&mut after, pass.inputs, pass.job, true).is_err() {
                    return Ok(None);
                }
                let joins = Joins::new(&after);
                if joins.unconnected_nets().any(|n| nets.contains(&n)) || Joins::new(board).lost_pad(&joins).is_some() {
                    continue;
                }
                *log = accepted;
                for i in indices {
                    failed.remove(&i);
                }
                return Ok(Some(net));
            }
        }
    }
    Ok(None)
}
