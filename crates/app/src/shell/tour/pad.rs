use std::collections::HashSet;

use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::item_bbox::pad_bbox;

use rune::El;

use super::super::tools::{board, screen, world};
use super::super::{BOARD, frame};
use super::super::{State, palette};
use super::facts::Note;

impl State {
    fn tour_pad_at(&self, at: V2) -> Option<Kiid> {
        let host = board::host(self)?;
        host.board.footprints.iter().flat_map(|footprint| footprint.pads.iter()).find(|pad| pad_bbox(pad, host.board.design.max_error).contains(at)).map(|pad| pad.uuid)
    }

    fn tour_pad_name_at(&self, at: V2) -> String {
        let named = board::host(self).and_then(|host| host.board.footprints.iter().find_map(|footprint| footprint.pads.iter().find(|pad| pad_bbox(pad, host.board.design.max_error).contains(at)).map(|pad| format!("{}, pad {}", footprint.reference(), pad.number))));
        named.map_or_else(|| "That is not a pad.".to_owned(), |name| format!("That is {name}."))
    }

    pub(in crate::shell) fn tour_slip(&mut self, note: Note, at: V2) {
        let said = self.tour_pad_name_at(at);
        self.tour_note(note);
        if let Some(tour) = self.tour.as_mut().filter(|tour| tour.note.is_some()) {
            tour.slip = Some(said);
        }
    }

    pub(in crate::shell) fn tour_slip_ring(&self) -> Option<El> {
        self.tour.as_ref()?.slip.as_ref()?;
        let index = match self.tour_noted()? {
            Note::StartAtR1 | Note::RightClickR1 => 0,
            Note::FinishAtD1 => 1,
            _ => return None,
        };
        let (centre, radius) = *self.tour_pad_discs().get(index)?;
        Some(super::super::tools::route::tour_rim(self, centre, radius, "tour-slip-ring"))
    }

    pub(in crate::shell) fn tour_secondary(&mut self, local: [f32; 2], window: [f32; 2]) {
        self.tour_pointer_takes_over();
        if self.tour_facts().is_some_and(|facts| facts.link == super::facts::Link::Joined) {
            return;
        }
        if self.tools.active.is_some() {
            palette::menu::open(self, window);
            return;
        }
        let Some(start) = self.tour.as_mut().map(|tour| {
            tour.reveal = None;
            tour.anchors.pads[0]
        }) else { return };
        if self.tour_pad_at(world(self, local)) != Some(start) {
            self.tour_slip(Note::RightClickR1, world(self, local));
        } else if let Some(note) = self.tour_route_refusal() {
            self.tour_note(note);
        } else {
            if let Some(tour) = self.tour.as_mut() {
                tour.note = None;
            }
            self.set_selection(HashSet::from([start]));
            palette::menu::open(self, window);
        }
    }
}

impl State {
    pub(in crate::shell) fn tour_inspect_part(&mut self, index: usize) {
        let Some(component) = self.doc.components.get(index) else { return };
        let ids: HashSet<Kiid> = component.symbols.iter().map(|symbol| symbol.id).chain(component.footprint_id).collect();
        self.set_selection(ids);
    }

    pub(in crate::shell) fn tour_inspect_net(&mut self, code: i32) {
        let ids: HashSet<Kiid> = self.board().map(|board| board.footprints.iter().flat_map(|footprint| footprint.pads.iter()).filter(|pad| pad.net == code).map(|pad| pad.uuid).collect()).unwrap_or_default();
        self.set_selection(ids);
    }

    pub(in crate::shell) fn tour_routes_from_pad(&self, rows: &[palette::menu::Row]) -> bool {
        self.tour.is_some() && self.tools.active.is_none() && rows.iter().any(|row| matches!(row, palette::menu::Row::Item { pick: palette::menu::Pick::RoutePad(_), .. }))
    }

    pub(in crate::shell) fn tour_pad_discs(&self) -> Vec<(V2, i64)> {
        let (Some(tour), Some(host)) = (self.tour.as_ref(), board::host(self)) else { return Vec::new() };
        tour.anchors
            .pads
            .iter()
            .filter_map(|id| host.board.footprints.iter().flat_map(|footprint| footprint.pads.iter()).find(|pad| pad.uuid == *id))
            .map(|pad| {
                let bounds = pad_bbox(pad, host.board.design.max_error);
                (pad.pos, i64::from((bounds.right() - bounds.left()).min(bounds.bottom() - bounds.top())) / 2)
            })
            .collect()
    }

    pub(in crate::shell) fn tour_disc_at(&self, at: V2) -> Option<(V2, i64)> {
        self.tour_pad_discs().into_iter().find(|&(centre, radius)| centre.distance(at) <= radius as f64)
    }
}

pub(in crate::shell) fn trim_into(points: &[V2], discs: &[(V2, i64)]) -> Vec<V2> {
    let inside = |at: V2| discs.iter().find(|&&(centre, radius)| centre.distance(at) <= radius as f64).copied();
    let boundary = |near: V2, far: V2, (centre, radius): (V2, i64)| {
        let (dx, dy) = (f64::from(far.x - near.x), f64::from(far.y - near.y));
        let (fx, fy) = (f64::from(near.x - centre.x), f64::from(near.y - centre.y));
        let (a, b, c) = (dx * dx + dy * dy, 2.0 * (fx * dx + fy * dy), fx * fx + fy * fy - (radius as f64).powi(2));
        let t = ((-b + (b * b - 4.0 * a * c).max(0.0).sqrt()) / (2.0 * a)).clamp(0.0, 1.0);
        V2::new((f64::from(near.x) + dx * t).round() as i32, (f64::from(near.y) + dy * t).round() as i32)
    };
    let mut kept = points.to_vec();
    for reversed in [false, true] {
        if reversed {
            kept.reverse();
        }
        if let Some(disc) = kept.first().copied().and_then(inside) {
            match kept.iter().position(|&at| inside(at) != Some(disc)) {
                Some(index) => {
                    let edge = boundary(kept[index - 1], kept[index], disc);
                    kept.splice(..index, [edge]);
                }
                None => return Vec::new(),
            }
        }
        if reversed {
            kept.reverse();
        }
    }
    kept
}

const MENU_CLEARANCE: f32 = 12.0;
const MENU_BEHIND: f32 = 16.0;
const MENU_EDGE: f32 = 8.0;

impl State {
    pub(in crate::shell) fn tour_menu_at(&self, size: [f32; 2]) -> Option<[f32; 2]> {
        let start = self.tour.as_ref().filter(|_| self.tools.active.is_none())?.anchors.pads[0];
        let host = board::host(self)?;
        let pad = host.board.footprints.iter().flat_map(|footprint| footprint.pads.iter()).find(|pad| pad.uuid == start)?;
        let bounds = pad_bbox(pad, host.board.design.max_error);
        let (a, b) = (screen(self, V2::new(bounds.left(), bounds.top())), screen(self, V2::new(bounds.right(), bounds.bottom())));
        let [x, y] = frame::canvas_origin(self, BOARD);
        let [width, height] = self.ui.window_size;
        let [at_x, at_y] = [(a[0] + b[0]) / 2.0 + x - MENU_BEHIND, a[1].min(b[1]) + y - MENU_CLEARANCE - size[1]];
        Some([at_x.clamp(MENU_EDGE, (width - size[0] - MENU_EDGE).max(MENU_EDGE)), at_y.clamp(MENU_EDGE, (height - size[1] - MENU_EDGE).max(MENU_EDGE))])
    }
}
