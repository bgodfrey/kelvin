mod answers;
mod ask;
mod copper;
mod emc;
mod heat;
mod numbers;
mod overlay;
mod paint;
mod panel;
mod picture;
mod results;
pub(super) mod scenes;
mod solve;
mod supply;
mod tags;
mod widen;
#[cfg(test)]
mod tests;

pub(super) use overlay::overlay;
pub(super) use panel::panel;
pub(super) use picture::rounded;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use kelvin_engine::core::Stamp;
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::item_bbox::footprint_bbox;
use kelvin_engine::pcb::layer::PcbLayerId;
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::xray::{Cooling, Emc, Path as Route, PinRole, Schematic, Stop, return_paths};
use kelvin_render::Handle;
use rune::TextEdit;

use crate::theme::Appearance;

use super::workspace::split;
use super::{BOARD, State, View, dock};
use picture::Picture;
use solve::{Base, Failure};

type Solved = (Emc, Result<Base, Failure>);
type Solving = Receiver<Solved>;
type ChipSolving = Receiver<Result<Arc<Picture>, Failure>>;

const DIM_TO: f32 = 0.24;
const NEAR_IU: i32 = 2_000_000;
const RING_IU: i32 = 1_200_000;
const LAYOUT_FRAMES: u8 = 2;
const PATH_SHARE: f64 = 1.2;
const PATH_KEEP: f64 = 1.25;

#[derive(Clone, Copy)]
enum Want {
    Path,
    Area([i32; 4]),
}

struct Asking {
    candidates: Vec<supply::Candidate>,
    chosen: Option<usize>,
    elsewhere: bool,
}

#[derive(Default)]
pub struct XrayState {
    open: bool,
    checks_were_open: bool,
    job: Option<Solving>,
    saving: Arc<()>,
    stop: Stop,
    chip_job: Option<(usize, ChipSolving)>,
    base: Option<Base>,
    chips: HashMap<usize, Result<Arc<Picture>, String>>,
    selected: usize,
    heat: bool,
    fields: BTreeMap<String, TextEdit>,
    failure: Option<Failure>,
    stopped: bool,
    started: f64,
    asking: Option<Asking>,
    refused: Option<String>,
    show_numbers: bool,
    emc: Emc,
    show_emc: bool,
    warm_part: Option<String>,
    frame: Option<(Want, u8)>,
    copper: u64,
    unfilled: usize,
    seen: Option<Stamp>,
    pub(in crate::shell) stale: bool,
    widening: Option<widen::Widening>,
    widened: Option<String>,
    picked: Vec<Kiid>,
    painted: Vec<Handle>,
    painted_as: Option<Painted>,
}

#[derive(Clone, Copy, PartialEq)]
struct Painted {
    scene: u64,
    picture: usize,
    trail: usize,
    on_top: PcbLayerId,
    appearance: Appearance,
}

impl XrayState {
    pub(super) fn saving(&self) -> bool {
        Arc::strong_count(&self.saving) > 1
    }

    fn route(&self) -> Option<&Route> {
        self.base.as_ref()?.report.paths.get(self.selected)
    }

    fn measured(&self) -> bool {
        self.base.as_ref().is_some_and(|base| base.report.measured)
    }

    fn shown(&self) -> Option<Arc<Picture>> {
        if self.asking.is_some() {
            return None;
        }
        let base = self.base.as_ref()?;
        if base.report.measured {
            return if self.heat { base.heat.clone() } else { base.volts.clone() };
        }
        self.path_picture()
    }

    fn path_picture(&self) -> Option<Arc<Picture>> {
        self.chips.get(&self.selected)?.as_ref().ok().cloned()
    }

    fn picture_note(&self) -> Option<&String> {
        self.chips.get(&self.selected)?.as_ref().err()
    }
}

fn footprint_of(board: &Board, reference: &str) -> Option<Kiid> {
    board.footprints.iter().find(|footprint| footprint.reference() == reference).map(|footprint| footprint.uuid)
}

fn parts_and_nets<'a>(board: &'a Board, picked: &[Kiid]) -> (Vec<&'a str>, Vec<&'a str>) {
    let (mut parts, mut codes) = (Vec::new(), Vec::new());
    for footprint in &board.footprints {
        if picked.contains(&footprint.uuid) || footprint.fields.iter().any(|field| picked.contains(&field.text.uuid)) {
            parts.push(footprint.reference());
        }
        for pad in footprint.pads.iter().filter(|pad| picked.contains(&pad.uuid)) {
            parts.push(footprint.reference());
            codes.push(pad.net);
        }
    }
    for track in &board.tracks {
        match track {
            BoardTrack::Track(t) if picked.contains(&t.uuid) => codes.push(t.net),
            BoardTrack::Via(v) if picked.contains(&v.uuid) => codes.push(v.net),
            _ => {}
        }
    }
    codes.extend(board.zones.iter().filter(|zone| picked.contains(&zone.uuid)).map(|zone| zone.net));
    let nets = codes.iter().filter_map(|&code| usize::try_from(code).ok().and_then(|code| board.nets.get(code))).map(String::as_str).collect();
    (parts, nets)
}

impl State {
    pub(super) fn xray_open(&self) -> bool {
        self.xray.open
    }

    pub(super) fn toggle_xray(&mut self) {
        if self.xray.open {
            return self.close_xray();
        }
        if !self.board_drawn() {
            return;
        }
        self.set_view(View::Board);
        self.xray.checks_were_open = dock::checks_open(self);
        if !self.xray.checks_were_open {
            dock::toggle_checks(self);
        }
        self.xray.open = true;
        self.run_xray();
    }

    pub(super) fn xray_follows_view(&mut self, view: View) {
        if self.xray.open && view == View::Board3d {
            dock::set_viewer_column(self, true);
        }
    }

    pub(super) fn close_xray(&mut self) {
        if !self.xray.open {
            return;
        }
        self.xray.stop.stop();
        self.stop_widening();
        self.xray_unpaint();
        let restore = !self.xray.checks_were_open;
        *self.xray = XrayState { saving: self.xray.saving.clone(), ..Default::default() };
        if self.ui.view == View::Board3d {
            dock::set_viewer_column(self, false);
            if restore {
                self.ui.docks[dock::kind_of(View::Board)].checks = false;
            }
        } else if restore && dock::checks_open(self) {
            dock::toggle_checks(self);
        }
        self.emphasize();
    }

    pub(super) fn xray_yields_to_checks(&mut self) -> bool {
        if !self.xray.open {
            return false;
        }
        self.close_xray();
        dock::checks_open(self)
    }

    fn xray_project(&self) -> Option<PathBuf> {
        Some(self.engine.as_ref()?.design().dir.clone())
    }

    fn xray_board(&self) -> Option<Arc<Board>> {
        Some(self.pcb.as_ref()?.board().clone())
    }

    pub(super) fn run_xray(&mut self) {
        self.run_xray_saving(None);
    }

    fn run_xray_saving(&mut self, answer: Option<answers::Answer>) {
        let Some(board) = self.xray_board() else { return };
        let project = self.xray_project();
        let board_file = self.engine.as_ref().and_then(|engine| engine.design().board.as_ref().map(|(path, _)| path.clone()));
        self.xray.copper = copper::fingerprint(&board);
        self.xray.unfilled = copper::unfilled_zones(&board);
        self.xray.seen = self.engine.as_ref().map(|engine| engine.stamp());
        self.xray.stopped = false;
        self.xray.failure = None;
        self.xray.chip_job = None;
        self.xray.asking = None;
        self.xray.started = self.ui.now;
        self.xray.stop.stop();
        self.xray.stop = Stop::default();
        let stop = self.xray.stop.clone();
        let earlier = self.xray.base.as_ref().map(|base| base.xray.clone());
        let (send, receive) = channel();
        let waker = self.waker.clone();
        let saving = answer.as_ref().map(|_| self.xray.saving.clone());
        kelvin_engine::threads::run_on_thread_or_here("kelvin-xray", move || {
            let schematic = board_file.map_or_else(Schematic::default, |path| Schematic::beside(&path).0);
            let stored = answers::stored(project.as_deref(), &board, &schematic, answer);
            drop(saving);
            let solved = stored.map_err(Failure::Other).and_then(|stored| solve::base(&board, &schematic, stored.as_deref(), earlier.as_deref(), &stop));
            let emc = match &solved {
                Ok(base) => base.report.emc.clone(),
                Err(_) => return_paths(&board),
            };
            let _ = send.send((emc, solved));
            if let Some(waker) = waker {
                waker();
            }
        });
        self.xray.job = Some(receive);
    }

    pub(super) fn stop_xray(&mut self) {
        self.xray.stop.stop();
        self.xray.job = None;
        self.xray.chip_job = None;
        self.xray.stopped = true;
    }

    pub(super) fn xray_pick(&mut self, index: usize) {
        self.xray_select(index);
        self.xray_frame(Want::Path);
    }

    fn xray_frame(&mut self, want: Want) {
        self.xray.frame = Some((want, LAYOUT_FRAMES));
    }

    fn xray_select(&mut self, index: usize) {
        if self.xray.base.as_ref().is_none_or(|base| index >= base.report.paths.len()) {
            return;
        }
        self.xray.selected = index;
        self.solve_picked();
        self.emphasize();
    }

    fn solve_picked(&mut self) {
        let index = self.xray.selected;
        if self.xray.chips.contains_key(&index) || self.xray.stale || self.xray.chip_job.as_ref().is_some_and(|(solving, _)| *solving == index) {
            return;
        }
        let Some(base) = self.xray.base.as_ref() else { return };
        let Some(route) = base.report.paths.get(index) else { return };
        let (xray, route, volts) = (base.xray.clone(), route.clone(), base.volts_of(&route.net));
        let (send, receive) = channel();
        let waker = self.waker.clone();
        kelvin_engine::threads::run_on_thread_or_here("kelvin-xray-chip", move || {
            let _ = send.send(solve::chip(&xray, &route, volts));
            if let Some(waker) = waker {
                waker();
            }
        });
        self.xray.chip_job = Some((index, receive));
    }

    fn take_base(&mut self, (emc, found): Solved) {
        self.xray.emc = emc;
        match found {
            Ok(mut base) => {
                self.xray.stale = false;
                if let Some(widening) = self.xray.widening.take_if(|widening| widening.done) {
                    self.xray.widened = widen::said(&widening, &base.report.paths);
                }
                let opening = self.xray.base.is_none();
                let before = self.xray.route().map(|route| (route.part.clone(), route.net.clone()));
                let first = base.order.first().copied().unwrap_or(0);
                self.xray.selected = before.and_then(|(part, net)| base.report.paths.iter().position(|route| route.part == part && route.net == net)).unwrap_or(first);
                self.xray.chips.clear();
                if let Some(picture) = base.first.take() {
                    self.xray.chips.insert(first, Ok(picture));
                }
                self.xray.heat &= base.heat.is_some();
                let nothing = base.report.paths.is_empty();
                self.xray.base = Some(base);
                self.solve_picked();
                if opening {
                    self.xray_frame(Want::Path);
                }
                if nothing {
                    self.ask_supply();
                }
            }
            Err(failure) => {
                self.xray.base = None;
                self.xray.chips.clear();
                let unknown = matches!(failure, Failure::NoSupply);
                self.xray.failure = Some(failure);
                if unknown {
                    self.ask_supply();
                }
            }
        }
        self.emphasize();
    }

    fn take_chip(&mut self, index: usize, found: Result<Arc<Picture>, Failure>) {
        let found = found.map_err(|failure| match failure {
            Failure::NoSupply => "No supply reaches this chip.".to_string(),
            Failure::Other(reason) => reason,
        });
        self.xray.chips.insert(index, found);
        self.emphasize();
    }

    pub(super) fn poll_xray(&mut self) -> bool {
        if !self.xray.open {
            return false;
        }
        if self.engine.is_none() && self.away.is_none() {
            self.close_xray();
            return true;
        }
        if self.engine.is_none() || self.pcb.is_none() {
            return false;
        }
        let mut changed = self.take_widening();
        if let Some(job) = &self.xray.job {
            match job.try_recv() {
                Ok(found) => {
                    self.xray.job = None;
                    self.take_base(found);
                    changed = true;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.xray.job = None;
                    self.xray.failure = Some(Failure::Other("The solver stopped without an answer.".to_string()));
                    changed = true;
                }
            }
        }
        if let Some((index, job)) = &self.xray.chip_job {
            let index = *index;
            match job.try_recv() {
                Ok(found) => {
                    self.xray.chip_job = None;
                    self.take_chip(index, found);
                    self.solve_picked();
                    changed = true;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.xray.chip_job = None;
                    changed = true;
                }
            }
        }
        changed | self.check_stale() | self.follow_selection() | self.xray_paint() | self.apply_frame()
    }

    fn check_stale(&mut self) -> bool {
        let stamp = self.engine.as_ref().map(|engine| engine.stamp());
        if stamp == self.xray.seen || super::tools::gesture_active(self) || self.rebuilding_board() {
            return false;
        }
        let Some(board) = self.xray_board() else { return false };
        self.xray.seen = stamp;
        if copper::fingerprint(&board) == self.xray.copper {
            return false;
        }
        self.xray.stale = true;
        self.xray.widened = None;
        if !self.xray.stopped && self.xray.asking.is_none() {
            self.run_xray();
        }
        true
    }

    fn follow_selection(&mut self) -> bool {
        let mut picked: Vec<Kiid> = self.selected.iter().copied().collect();
        picked.sort_unstable_by_key(|id| id.to_string());
        if picked == self.xray.picked {
            return false;
        }
        self.xray.picked = picked;
        if self.xray.asking.is_some() {
            return self.pick_supply_from_selection();
        }
        let (Some(board), Some(base)) = (self.xray_board(), self.xray.base.as_ref()) else { return false };
        let (parts, nets) = parts_and_nets(&board, &self.xray.picked);
        let routes = &base.report.paths;
        let found = routes
            .iter()
            .position(|route| parts.contains(&route.part.as_str()) && (nets.is_empty() || nets.contains(&route.net.as_str())))
            .or_else(|| routes.iter().position(|route| parts.contains(&route.part.as_str())))
            .or_else(|| routes.iter().position(|route| nets.contains(&route.net.as_str())));
        match found {
            Some(index) if index != self.xray.selected => {
                self.xray_pick(index);
                true
            }
            _ => false,
        }
    }

    pub(super) fn ask_supply(&mut self) {
        let Some(board) = self.xray_board() else { return };
        let questions = self.xray.base.as_ref().map(|base| base.setup.questions.clone()).unwrap_or_default();
        self.xray.asking = Some(Asking { candidates: supply::candidates(&board, &questions, self.xray.base.as_ref().map(|base| &base.setup)), chosen: None, elsewhere: false });
        self.emphasize();
    }

    fn xray_elsewhere(&mut self) {
        if let Some(asking) = &mut self.xray.asking {
            asking.elsewhere = true;
        }
    }

    fn pick_supply_from_selection(&mut self) -> bool {
        let Some(board) = self.xray_board() else { return false };
        let (parts, nets) = parts_and_nets(&board, &self.xray.picked);
        let Some(part) = parts.first() else { return false };
        let Some(footprint) = board.footprints.iter().find(|footprint| footprint.reference() == *part) else { return false };
        let Some(asking) = self.xray.asking.as_mut() else { return false };
        let wanted = |candidate: &supply::Candidate| candidate.part == *part && (nets.is_empty() || nets.contains(&candidate.net.as_str()));
        let found = asking.candidates.iter().position(wanted).or_else(|| {
            let made = nets.iter().find_map(|net| supply::candidate(&board, footprint, net))?;
            asking.candidates.push(made);
            Some(asking.candidates.len() - 1)
        });
        let Some(found) = found else { return false };
        self.choose_supply(found);
        true
    }

    pub(super) fn xray_stop_asking(&mut self) {
        self.xray.asking = None;
        self.emphasize();
    }

    pub(super) fn choose_supply(&mut self, index: usize) {
        let Some(asking) = self.xray.asking.as_mut() else { return };
        let Some(candidate) = asking.candidates.get(index) else { return };
        asking.chosen = Some(index);
        if let Some(volts) = candidate.volts {
            let field = self.xray.fields.entry(format!("volts-{index}")).or_default();
            if field.text.is_empty() {
                field.text = volts.to_string();
            }
        }
    }

    pub(super) fn answer_supply(&mut self) {
        if self.refused_view_only("Supply unchanged") {
            return;
        }
        let Some((index, candidate)) = self.xray.asking.as_ref().and_then(|asking| asking.chosen.and_then(|at| Some((at, asking.candidates.get(at)?.clone())))) else { return };
        let Some(volts) = self.xray.fields.get(&format!("volts-{index}")).and_then(|field| answers::number(&field.text)) else {
            return self.refuse("Type how many volts come in, above zero.");
        };
        let known = self.xray.base.take().map(|base| base.setup);
        self.xray.refused = None;
        self.xray.fields.remove(&format!("volts-{index}"));
        self.run_xray_saving(Some(Box::new(move |board, schematic, stored| {
            let mut setup = known
                .or_else(|| stored.and_then(|text| kelvin_engine::xray::from_file(text, board, schematic).ok()))
                .unwrap_or_else(|| kelvin_engine::xray::guess_setup_with(board, schematic, &[]).unwrap_or_default());
            setup.questions.retain(|question| question.net != candidate.net);
            supply::with_supply(&mut setup, &candidate, volts);
            (setup, false)
        })));
    }

    pub(super) fn xray_marked(&self) -> Option<Kiid> {
        if !self.xray.open {
            return None;
        }
        footprint_of(self.pcb.as_ref()?.board(), &self.xray.route()?.part)
    }

    pub(super) fn xray_unpaint(&mut self) {
        let scene = &mut self.canvases[BOARD].scene;
        for handle in self.xray.painted.drain(..) {
            scene.remove(handle);
        }
        self.xray.painted_as = None;
        self.viewer3d.xray_marks = None;
    }

    pub(super) fn xray_paint(&mut self) -> bool {
        if !self.xray.open {
            return false;
        }
        let Some(picture) = self.xray.shown() else {
            let had = !self.xray.painted.is_empty();
            self.xray_unpaint();
            return had;
        };
        let trail = self.xray.path_picture().filter(|_| self.xray.measured() && !self.xray.heat && !picture.blank());
        let scene = &mut self.canvases[BOARD].scene;
        scene.dim_normal = true;
        scene.dim_override = Some(DIM_TO);
        let wanted = Painted { scene: scene.id(), picture: Arc::as_ptr(&picture) as usize, trail: trail.as_ref().map_or(0, |trail| Arc::as_ptr(trail) as usize), on_top: PcbLayerId(self.doc.active_layer.0.into()), appearance: self.theme.c.appearance };
        if self.xray.painted_as == Some(wanted) {
            return false;
        }
        self.xray_unpaint();
        let ramp = wanted.appearance.ramp();
        self.xray.painted = paint::paint(&mut self.canvases[BOARD].scene, &picture, trail.as_deref(), &ramp, wanted.on_top);
        let mut sheets = paint::sheets(&picture, trail.as_deref(), &ramp, wanted.on_top);
        sheets.push(paint::rings(&self.xray_rings()));
        self.viewer3d.xray_marks = Some(Arc::new(sheets));
        self.xray.painted_as = Some(wanted);
        true
    }

    fn xray_rings(&self) -> Vec<([i32; 2], i32)> {
        let Some(base) = self.xray.base.as_ref() else { return Vec::new() };
        if self.xray.heat {
            let warmest = base.hot.first().filter(|hot| hot.celsius >= numbers::WARM_C);
            return warmest.map(|hot| {
                let [left, top, right, bottom] = hot.bounds;
                ([(left + right) / 2, (top + bottom) / 2], ((right - left).max(bottom - top) / 2).max(RING_IU))
            }).into_iter().collect();
        }
        [self.supply_place(), self.chip_place()].into_iter().flatten().map(|at| (at, RING_IU)).collect()
    }

    fn part_bounds(&self, part: &str) -> Option<[i32; 4]> {
        let board = self.pcb.as_ref()?.board();
        let footprint = board.footprints.iter().find(|footprint| footprint.reference() == part)?;
        let area = footprint_bbox(board, footprint, false)?;
        Some([area.left(), area.top(), area.right(), area.bottom()])
    }

    fn path_bounds(&self) -> Option<[i32; 4]> {
        let mut bounds = self.xray.path_picture()?.bounds()?;
        for [x, y] in [self.supply_place(), self.chip_place()].into_iter().flatten() {
            bounds = [bounds[0].min(x), bounds[1].min(y), bounds[2].max(x), bounds[3].max(y)];
        }
        Some(bounds)
    }

    fn apply_frame(&mut self) -> bool {
        let Some((want, wait)) = self.xray.frame else { return false };
        if wait > 0 {
            self.xray.frame = Some((want, wait - 1));
            return true;
        }
        let bounds = match want {
            Want::Path => self.path_bounds(),
            Want::Area([left, top, right, bottom]) => Some([left.saturating_sub(NEAR_IU), top.saturating_sub(NEAR_IU), right.saturating_add(NEAR_IU), bottom.saturating_add(NEAR_IU)]),
        };
        let Some([left, top, right, bottom]) = bounds else {
            if self.xray.job.is_none() && self.xray.chip_job.is_none() {
                self.xray.frame = None;
            }
            return false;
        };
        self.xray.frame = None;
        if super::tools::gesture_active(self) {
            return false;
        }
        let (share, keep) = match want {
            Want::Path => (PATH_SHARE, PATH_KEEP),
            Want::Area(_) => (super::stage::GO_TO_SHARE, super::stage::GO_TO_KEEP),
        };
        self.frame_on(V2::new(left, top), V2::new(right, bottom), share, keep, true);
        true
    }

    pub(super) fn xray_to_board(&mut self) {
        if !split::shows(self, View::Board) {
            self.set_view(View::Board);
        }
    }

    pub(super) fn xray_show_area(&mut self, area: [i32; 4]) {
        self.xray_to_board();
        self.xray_frame(Want::Area(area));
    }

    pub(super) fn xray_toggle_numbers(&mut self) {
        self.xray.show_numbers = !self.xray.show_numbers;
    }

    pub(super) fn xray_show_piece(&mut self, part: Option<String>, ends: Option<[[i32; 2]; 2]>) {
        self.xray_to_board();
        let along = ends.map(|[a, b]| [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])]);
        match part.and_then(|part| self.part_bounds(&part)).or(along) {
            Some(area) => self.xray_frame(Want::Area(area)),
            None => self.xray_frame(Want::Path),
        }
    }

    pub(super) fn xray_show_heat(&mut self, heat: bool) {
        self.xray.heat = heat;
        self.emphasize();
    }

    fn supply_place(&self) -> Option<[i32; 2]> {
        let picture = self.xray.path_picture()?;
        let pins = &self.xray.base.as_ref()?.report.pins;
        pins.iter()
            .filter(|pin| pin.role == PinRole::Supply && pin.volts.is_some_and(|volts| volts > 0.0))
            .find(|pin| picture.patches.iter().any(|patch| patch.net == pin.net))
            .map(|pin| pin.at)
    }

    fn chip_place(&self) -> Option<[i32; 2]> {
        let route = self.xray.route()?;
        self.xray.base.as_ref()?.report.pins.iter().find(|pin| route.pins.contains(&pin.pin)).map(|pin| pin.at)
    }

    pub(super) fn answer_current(&mut self, index: usize) {
        let (amount, source) = (format!("amps-{index}"), format!("amps-source-{index}"));
        let Some(milliamps) = self.xray.fields.get(&amount).and_then(|field| answers::number(&field.text)) else {
            return self.refuse("Type a current above zero, in mA.");
        };
        let source = self.xray.fields.get(&source).map(|field| field.text.clone()).unwrap_or_default();
        self.answer(|setup, routes| {
            if let Some(route) = routes.get(index) {
                answers::set_current(setup, route, milliamps / 1e3, &source);
            }
        });
    }

    pub(super) fn answer_resistance(&mut self, part: &str) {
        let Some(milliohms) = self.xray.fields.get(&format!("ohms-{part}")).and_then(|field| answers::number(&field.text)) else {
            return self.refuse("Type a resistance above zero, in m\u{3a9}.");
        };
        let source = self.xray.fields.get(&format!("ohms-source-{part}")).map(|field| field.text.clone()).unwrap_or_default();
        self.answer(|setup, _| answers::set_resistance(setup, part, milliohms / 1e3, &source));
    }

    pub(super) fn answer_peak(&mut self, index: usize) {
        let (amount, source) = (format!("peak-{index}"), format!("peak-source-{index}"));
        let Some(milliamps) = self.xray.fields.get(&amount).and_then(|field| answers::number(&field.text)) else {
            return self.refuse("Type a current above zero, in mA.");
        };
        let Some(base) = self.xray.base.as_ref() else { return };
        let Some(route) = base.report.paths.get(index) else { return };
        if milliamps / 1e3 < answers::amps_of(&base.setup, route) * (1.0 - 1e-9) {
            return self.refuse("A peak is at least the steady current.");
        }
        let source = self.xray.fields.get(&source).map(|field| field.text.clone()).unwrap_or_default();
        self.answer(|setup, routes| {
            if let Some(route) = routes.get(index) {
                answers::set_peak(setup, route, milliamps / 1e3, &source);
            }
        });
    }

    fn source_typed(&self, key: &str) -> String {
        self.xray.fields.get(key).map(|field| field.text.trim().to_owned()).unwrap_or_default()
    }

    pub(super) fn answer_airflow(&mut self) {
        let Some(speed) = self.xray.fields.get("airflow").and_then(|field| answers::zero_or_more(&field.text)) else {
            return self.refuse("Type the air speed in m/s. 0 is still air.");
        };
        let source = self.source_typed("airflow-source");
        self.answer(|setup, _| setup.cooling = Cooling { airflow_m_per_s: speed, source });
    }

    pub(super) fn answer_part_watts(&mut self, part: &str) {
        let Some(watts) = self.xray.fields.get(&format!("watts-{part}")).and_then(|field| answers::zero_or_more(&field.text)) else {
            return self.refuse("Type the heat in watts, 0 or more.");
        };
        let source = self.source_typed(&format!("watts-source-{part}"));
        self.answer(|setup, _| answers::set_part(setup, part, &source, |thermal| thermal.watts = Some(watts)));
    }

    pub(super) fn answer_heatsink(&mut self, part: &str) {
        let Some(resistance) = self.xray.fields.get(&format!("sink-{part}")).and_then(|field| answers::number(&field.text)) else {
            return self.refuse("Type the thermal resistance in K/W, above zero.");
        };
        let source = self.source_typed(&format!("sink-source-{part}"));
        self.answer(|setup, _| answers::set_part(setup, part, &source, |thermal| thermal.heatsink_k_per_w = Some(resistance)));
    }

    pub(super) fn clear_part(&mut self, part: &str) {
        for field in ["watts", "watts-source", "sink", "sink-source"] {
            self.xray.fields.remove(&format!("{field}-{part}"));
        }
        self.answer(|setup, _| setup.parts.retain(|thermal| thermal.part != part));
    }

    pub(super) fn xray_toggle_emc(&mut self) {
        self.xray.show_emc = !self.xray.show_emc;
    }

    pub(super) fn xray_warm_part(&mut self, part: String, area: [i32; 4]) {
        self.xray.warm_part = Some(part);
        self.xray.refused = None;
        self.xray_show_area(area);
    }

    fn refuse(&mut self, reason: &str) {
        self.xray.refused = Some(reason.to_string());
    }

    fn answer(&mut self, change: impl FnOnce(&mut kelvin_engine::xray::Setup, &[Route])) {
        if self.refused_view_only("X-ray settings unchanged") {
            return;
        }
        let Some(base) = self.xray.base.as_mut() else { return };
        change(&mut base.setup, &base.report.paths);
        let (setup, keep_old) = (base.setup.clone(), base.rejected.take().is_some());
        self.xray.refused = None;
        self.run_xray_saving(Some(Box::new(move |_, _, _| (setup, keep_old))));
    }
}
