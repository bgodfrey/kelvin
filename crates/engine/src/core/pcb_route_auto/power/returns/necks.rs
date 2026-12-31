use super::*;
use crate::core::job::Stop;
use crate::core::pcb_route_mesh::laid_narrower;
use crate::core::pcb_route_verify::high_voltage;
use crate::pcb::pad::Pad;

const STEP: i32 = 10_000;

fn narrowest_pad_at(pads: &[&Pad], track: &Track, max_error: i32) -> Option<i32> {
    let touches = |pad: &Pad| pad.net == track.net && pad.is_on_layer(track.layer) && [track.start, track.end].iter().any(|&end| pad.hit_test_on_layer(end, 0, track.layer, max_error));
    pads.iter().filter(|pad| touches(pad)).map(|pad| {
        let size = pad.size(track.layer);
        size.x.min(size.y)
    }).min()
}

fn widest(low: i32, high: i32, mut fits: impl FnMut(i32) -> bool) -> i32 {
    if fits(high) {
        return high;
    }
    let (mut fit, mut miss) = (0, (high - low + STEP - 1) / STEP);
    while miss - fit > 1 {
        let middle = (fit + miss) / 2;
        if fits(low + middle * STEP) { fit = middle; } else { miss = middle; }
    }
    low + fit * STEP
}

impl Check<'_> {
    fn class_width(&self, track: &Track) -> Option<i32> {
        let mut rules = self.rules.borrow_mut();
        let intent = self.plan.net_intent(track.net);
        if track.mid.is_some() || self.plan.windows.contains_key(&track.net) || intent.is_some_and(|i| i.skip || i.protect || i.pair_mate.is_some())
            || rules.net(track.net).is_none_or(|n| n.counted || n.partner.is_some() || !n.length.is_empty() || n.skew.is_some())
        {
            return None;
        }
        let class = rules.sizes(track.net, track.layer, track.start).width;
        Some(intent.map_or(class, |intent| intent.width(class)))
    }

    fn fill_necks(&mut self, log: &mut Vec<Entry>) -> Result<bool, CommandError> {
        let mut trial = log.clone();
        let mut touched = BTreeMap::new();
        let mut area = Box2I::default();
        let pads: Vec<&Pad> = self.base.footprints.iter().flat_map(|footprint| &footprint.pads).collect();
        let mut tool = None;
        for change in trial.iter_mut().flat_map(|entry| &mut entry.changes) {
            if self.job.cancelled() { return Ok(false); }
            let BoardChange::Add { item, group: None } = change else { continue };
            if self.plan.protect.kept(self.base, item) { continue; }
            let BoardTrack::Track(track) = item else { continue };
            let Some(class) = self.class_width(track).filter(|&class| track.width < class) else { continue };
            let target = narrowest_pad_at(&pads, track, self.base.design.max_error).map_or(class, |pad| pad.min(class));
            if track.width >= target { continue; }
            if tool.is_none() {
                tool = Some(self.inputs.build(&board_with(self.base, log))?);
            }
            let tool = tool.as_mut().unwrap();
            let width = widest(track.width, target, |width| {
                self.rules.borrow_mut().permits_track(track.net, track.layer, track.start, width)
                    && tool.segment_free(track.start, track.end, track.layer, net_handle(track.net), width)
            });
            if width > track.width {
                touched.insert(track.uuid, (track.net, track.width));
                track.width = width;
                area.merge_point(track.start);
                area.merge_point(track.end);
            }
        }
        if !self.keep_widths(log, trial, touched, area)? { return Ok(false); }
        for entry in log.iter_mut().filter(|entry| entry.narrowed.is_some()) {
            let thin: Vec<&Track> = entry.changes.iter().filter_map(written).filter_map(|item| match item {
                BoardTrack::Track(track) if self.class_width(track).is_some_and(|class| track.width < class) => Some(track),
                _ => None,
            }).collect();
            let note = laid_narrower(self.base, &thin);
            entry.narrowed = entry.narrowed.take().zip(note).map(|(mut report, (width, because))| {
                report["width_nm"] = json!(width);
                report["because"] = json!(because);
                report
            });
        }
        Ok(true)
    }
}

pub(in crate::core::pcb_route_auto) fn fill_necks(
    plan: &Plan, base: &Board, inputs: &RouterInputs, log: &mut Vec<Entry>, rules: &RefCell<Spec>, fills: &mut BaseFills, job: &Job,
) -> Result<bool, CommandError> {
    if !plan.full_check || job.stop() != Stop::Run { return Ok(false); }
    let widened = Check { plan, base, inputs, rules, fills, job, relaxed: &BTreeMap::new() }.fill_necks(log)?;
    if widened { high_voltage::check(plan, base, log, inputs, job)?; }
    Ok(widened)
}
