use super::*;
use crate::pcb::layer::PcbLayerId;

impl Check<'_> {
    pub(super) fn open_strip(&self, trial: &mut [Entry], board: &Board, layer: PcbLayerId, bend: V2, at: V2, diameter: i32, ids: &mut CopperIds) -> bool {
        let along = (bend - at).resize(1);
        let across = along.perpendicular();
        let project = |p: V2| ((p - at).dot(across) as i32, (p - at).dot(along) as i32);
        let mut runs = Vec::new();
        let mut tracks = Vec::new();
        for (slot, entry) in trial.iter().enumerate() {
            for change in &entry.changes {
                let BoardChange::Add { item: item @ BoardTrack::Track(t), group: None } = change else { continue };
                if t.layer != layer || t.mid.is_some() || self.plan.protect.kept(board, item) || self.plan.windows.contains_key(&t.net)
                    || !self.plan.net_intent(t.net).is_some_and(|i| !i.skip && !i.protect && i.role == NetRole::Signal)
                    || self.rules.borrow().net(t.net).is_some_and(|n| n.skew.is_some() || !n.length.is_empty())
                { continue; }
                tracks.push((slot,t.clone()));
                let (x,y) = project(t.start);
                let (u,v) = project(t.end);
                if x == u && x != 0 && x.abs() < diameter * 2 && y.min(v) < 0 && y.max(v) > project(bend).1 {
                    runs.push((x, y.min(v), y.max(v), slot, t.clone()));
                }
            }
        }
        runs.sort_by_key(|r| r.0.abs());
        let [inner, outer, ..] = &runs[..] else { return false };
        if inner.0.signum() != outer.0.signum() || inner.4.net == outer.4.net { return false; }
        let spacing = (outer.0 - inner.0).abs();
        let shift = spacing + inner.4.width / 2;
        let away = across * inner.0.signum();
        let mut edits = Vec::new();
        for (i, &(x, low, high, slot, ref track)) in [inner, outer].into_iter().enumerate() {
            let start = at + across * x + along * low;
            let end = at + across * x + along * high;
            let back = bend + across * x + along * ((i as i32 + 1) * (spacing + track.width));
            if project(back).1 + shift >= high { return false; }
            let mut points = Vec::new();
            if low <= -4 * shift {
                let corner = at + across * x - along * (4 * shift);
                points.extend([start, corner, corner + (along + away) * shift]);
            } else {
                let Some((other, lead)) = tracks.iter().find(|(_, t)| t.net == track.net && t.uuid != track.uuid && (t.start == start || t.end == start)) else { return false };
                let before = if lead.start == start { lead.end } else { lead.start };
                let delta = start - before;
                if delta.dot(along) != delta.dot(away) || delta.dot(along) <= i64::from(2 * shift) { return false; }
                let corner = start - (along + away) * (2 * shift);
                edits.push((*other, lead.clone(), vec![before, corner, corner + away * shift, start + away * shift]));
                points.push(start + away * shift);
            }
            points.extend([back + away * shift, back + along * shift, end]);
            edits.push((slot, track.clone(), points));
        }
        for (slot, track, points) in edits {
            if trial.iter().flat_map(|e| &e.changes).filter_map(replaced).any(|id| id == track.uuid) { return false; }
            let changes = &mut trial[slot].changes;
            changes.retain(|change| written(change).is_none_or(|item| item.uuid() != track.uuid));
            for pair in points.windows(2) {
                let item = BoardTrack::Track(Track { start: pair[0], end: pair[1], ..track.clone() });
                if self.plan.protect.kept(board, &item) { return false; }
                changes.push(add(ids, item));
            }
        }
        true
    }
}
