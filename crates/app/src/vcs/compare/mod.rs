use crate::shell::feedback::Kind;
mod load;
mod view;

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, SystemTime};

use kelvin_app::canvas::Canvas;
use kelvin_engine::core::{VcsProject, vcs_call};
use kelvin_engine::geom::V2;
use kelvin_engine::vcs::diff::{Diff, DocKind, Entry};
use kelvin_engine::vcs::review::{Pin, Review};
use kelvin_render::Scene;
use kelvin_render::diff::{DiffColors, Marker};
use kelvin_render::pcb::paint::view_scale;
use rune::{Drag, Key, KeyEvent, Phase, PointerButton, TextEdit, Tx};
use serde_json::{Value, json};

use crate::shell::{State, View};
use crate::theme::{Appearance, motion, space};

pub use load::Commit;
pub use view::view;

pub const CHANGES: usize = 7;
pub const BEFORE: usize = 8;
pub const AFTER: usize = 9;
const SLOTS: [usize; 3] = [CHANGES, BEFORE, AFTER];

pub const PANEL_W: f32 = 340.0;
pub const RAIL_W: f32 = 216.0;
const RAIL_BELOW: f32 = 1100.0;
pub const NOTE_KEY: &str = "compare-note";
const REDECORATE: f64 = 0.12;
const REVIEW_POLL: Duration = Duration::from_millis(1000);
const CLICK_SLOP: f32 = 4.0;
const SMALLEST_FRAME_MM: f64 = 14.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Changes,
    Swipe,
    Before,
    After,
}

impl Mode {
    pub const ALL: [Mode; 4] = [Mode::Changes, Mode::Swipe, Mode::Before, Mode::After];
    pub const NAMES: [&'static str; 4] = ["Changes", "Swipe", "Before", "After"];

    pub fn index(self) -> usize {
        Mode::ALL.iter().position(|&mode| mode == self).unwrap_or(0)
    }

    fn lead(self) -> usize {
        match self {
            Mode::Changes => CHANGES,
            Mode::Before => BEFORE,
            Mode::After | Mode::Swipe => AFTER,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Changes,
    Pins,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    From,
    To,
}

pub struct Draft {
    pub at: [f64; 2],
    pub note: TextEdit,
}

pub struct Compare {
    pub kind: DocKind,
    pub kinds: Vec<DocKind>,
    dir: PathBuf,
    name: String,
    view_only: bool,
    pub from: Option<String>,
    pub to: Option<String>,
    pub commits: Vec<Commit>,
    pub menu: Option<End>,
    pub mode: Mode,
    pub split: Option<f32>,
    pub tab: Tab,
    pub focus: Option<usize>,
    pub page: usize,
    pub loaded: Option<Box<load::Built>>,
    pub error: Option<String>,
    job: Option<Receiver<Result<Box<load::Built>, String>>>,
    pub review: Option<Review>,
    pub review_error: Option<String>,
    review_stamp: Option<SystemTime>,
    review_checked: f64,
    pub placing: bool,
    pub draft: Option<Draft>,
    pub pin: Option<u32>,
    decorated: Option<(f64, Option<usize>)>,
    seen: ([f64; 2], f64, [f64; 2]),
    fit_wanted: bool,
    pub unsaved: bool,
    pub clash: Option<Box<super::clash::Clashes>>,
}

impl Compare {
    pub fn loading(&self) -> bool {
        self.job.is_some()
    }

    pub fn diff(&self) -> Option<&Diff> {
        self.loaded.as_ref().map(|loaded| &loaded.diff)
    }

    pub fn page_file(&self) -> String {
        match self.loaded.as_ref().and_then(|loaded| loaded.pages.get(self.page)) {
            Some(page) => page.file.clone(),
            None => format!("{}.{}", self.name, self.kind.extension()),
        }
    }

    pub fn pages(&self) -> usize {
        self.loaded.as_ref().map_or(0, |loaded| loaded.pages.len())
    }

    pub fn entries(&self) -> &[Entry] {
        self.loaded.as_ref().map_or(&[], |loaded| &loaded.diff.entries)
    }

    pub fn markers(&self) -> &[Marker] {
        self.loaded.as_ref().and_then(|loaded| loaded.pages.get(self.page)).map_or(&[], |page| page.overlay.markers())
    }

    pub fn marker(&self, entry: usize) -> Option<&Marker> {
        self.markers().iter().find(|marker| marker.entry == entry)
    }

    pub fn iu_per_mm(&self) -> f64 {
        match self.kind {
            DocKind::Board => kelvin_engine::vcs::diff::BOARD_IU_PER_MM,
            DocKind::Schematic => kelvin_engine::vcs::diff::SCHEMATIC_IU_PER_MM,
        }
    }

    pub fn pins(&self) -> impl Iterator<Item = &Pin> {
        self.review.iter().flat_map(|review| &review.pins)
    }

    pub fn open_pins(&self) -> usize {
        self.pins().filter(|pin| !pin.resolved).count()
    }

    pub fn note_waiting(&self) -> bool {
        self.draft.as_ref().is_some_and(|draft| !draft.note.text.trim().is_empty())
    }

    fn review_path(&self) -> PathBuf {
        Review::sidecar(&self.dir, &self.name)
    }

    fn project(&self) -> VcsProject {
        VcsProject { dir: self.dir.clone(), name: self.name.clone(), view_only: self.view_only }
    }

    fn read_review(&mut self) {
        let path = self.review_path();
        self.review_stamp = std::fs::metadata(&path).and_then(|meta| meta.modified()).ok();
        match Review::load(&path) {
            Ok(review) => {
                self.review = Some(review);
                self.review_error = None;
            }
            Err(error) => self.review_error = Some(error.to_string()),
        }
    }
}

pub fn panel_width(window: f32) -> f32 {
    if window > 0.0 && window < RAIL_BELOW { RAIL_W } else { PANEL_W }
}

pub fn colors(appearance: Appearance) -> DiffColors {
    if appearance == Appearance::Porcelain { DiffColors::porcelain() } else { DiffColors::cold() }
}

fn empty(ground: [f32; 3]) -> Scene {
    Scene::new(ground)
}

fn release(canvas: &mut Canvas, ground: [f32; 3]) {
    canvas.scene = empty(ground);
    canvas.stager = None;
    canvas.prepared = canvas.gpu.clone().map(|gpu| gpu.uploaded(gpu.renderer(), &mut canvas.scene));
}

impl State {
    pub fn compare(&self) -> Option<&Compare> {
        self.vcs.compare.as_deref()
    }

    pub fn compare_open(&mut self, from: Option<String>, to: Option<String>) {
        let Some(project) = self.engine.as_ref().map(VcsProject::of) else { return };
        self.finish_saving();
        let kinds: Vec<DocKind> = [DocKind::Board, DocKind::Schematic].into_iter().filter(|kind| project.dir.join(format!("{}.{}", project.name, kind.extension())).is_file()).collect();
        let wanted = if self.ui.view == View::Schematic { DocKind::Schematic } else { DocKind::Board };
        let Some(&kind) = kinds.iter().find(|&&kind| kind == wanted).or(kinds.first()) else {
            self.say(Kind::Refusal { near: None }, "Nothing to compare", "Save the board or the schematic of the project first.");
            return;
        };
        let mut compare = Compare {
            kind,
            kinds,
            dir: project.dir,
            name: project.name,
            view_only: project.view_only,
            from,
            to,
            commits: Vec::new(),
            menu: None,
            mode: Mode::Changes,
            split: None,
            tab: Tab::Changes,
            focus: None,
            page: 0,
            loaded: None,
            error: None,
            job: None,
            review: None,
            review_error: None,
            review_stamp: None,
            review_checked: 0.0,
            placing: false,
            draft: None,
            pin: None,
            decorated: None,
            seen: ([0.0; 2], 0.0, [0.0; 2]),
            fit_wanted: true,
            unsaved: self.doc.dirty,
            clash: None,
        };
        compare.read_review();
        self.vcs.compare = Some(Box::new(compare));
        self.vcs.open = false;
        self.compare_load();
    }

    pub fn compare_done(&mut self) {
        if self.vcs.compare.as_deref().is_some_and(Compare::note_waiting) {
            return;
        }
        self.compare_close();
    }

    pub fn compare_close(&mut self) {
        if self.vcs.compare.take().is_none() {
            return;
        }
        let ground = colors(self.theme.c.appearance).ground;
        for slot in SLOTS {
            release(&mut self.canvases[slot], ground);
        }
    }

    pub(super) fn compare_load(&mut self) {
        let dark = self.theme.c.appearance != Appearance::Porcelain;
        let colors = colors(self.theme.c.appearance);
        let gpu = SLOTS.map(|slot| self.canvases[slot].gpu.clone());
        let sheet_palette = crate::theme::schematic::sheet_colors(self.ui.layer_colors, &self.theme.c, self.ui.user_theme.as_deref());
        let waits = rune::is_headless() && self.waits_for_loads();
        let waker = self.waker.clone();
        let Some(compare) = self.vcs.compare.as_mut() else { return };
        let request = load::Request { kind: compare.kind, dir: compare.dir.clone(), name: compare.name.clone(), from: compare.from.clone(), to: compare.to.clone(), colors, dark, sheet_palette, gpu };
        compare.error = None;
        compare.menu = None;
        let (send, receive) = channel();
        compare.job = Some(receive);
        let work = move || {
            let started = std::time::Instant::now();
            let built = load::build(request);
            eprintln!("kelvin: compare built in {:.0} ms", started.elapsed().as_secs_f64() * 1000.0);
            let _ = send.send(built);
        };
        if waits {
            work();
            self.compare_take();
            return;
        }
        std::thread::Builder::new()
            .name("kelvin-compare".into())
            .spawn(move || {
                work();
                if let Some(waker) = waker {
                    waker();
                }
            })
            .expect("the compare thread starts");
    }

    fn compare_take(&mut self) -> bool {
        let Some(compare) = self.vcs.compare.as_mut() else { return false };
        let Some(job) = &compare.job else { return false };
        let result = match job.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err("The comparison stopped before it finished.".to_owned()),
        };
        compare.job = None;
        compare.focus = None;
        compare.page = 0;
        compare.decorated = None;
        compare.draft = None;
        compare.pin = None;
        let ground = colors(self.theme.c.appearance).ground;
        match result {
            Ok(mut built) => {
                let uploads = std::mem::take(&mut built.uploads);
                for slot in SLOTS {
                    self.canvases[slot].scene = empty(ground);
                    self.canvases[slot].stager = None;
                }
                if let Some(page) = built.pages.first_mut() {
                    for (slot, drawing) in SLOTS.into_iter().zip(&mut page.drawings) {
                        std::mem::swap(&mut self.canvases[slot].scene, drawing.scene());
                    }
                }
                for (at, prepared) in uploads {
                    self.canvases[SLOTS[at]].prepared = Some(prepared);
                }
                if !built.commits.is_empty() {
                    compare.commits = std::mem::take(&mut built.commits);
                }
                compare.loaded = Some(built);
                compare.fit_wanted = true;
                self.compare_fit();
                self.clash_show();
            }
            Err(error) => {
                compare.loaded = None;
                compare.error = Some(error);
                for slot in SLOTS {
                    release(&mut self.canvases[slot], ground);
                }
            }
        }
        true
    }

    pub(super) fn compare_show_page(&mut self, index: usize) {
        let Some(compare) = self.vcs.compare.as_mut() else { return };
        let Some(loaded) = compare.loaded.as_mut() else { return };
        if index == compare.page || index >= loaded.pages.len() {
            return;
        }
        for page in [compare.page, index] {
            for (slot, drawing) in SLOTS.into_iter().zip(&mut loaded.pages[page].drawings) {
                std::mem::swap(&mut self.canvases[slot].scene, drawing.scene());
            }
        }
        compare.page = index;
        compare.decorated = None;
        compare.pin = None;
        compare.draft = None;
    }

    pub fn compare_insets(&self) -> [f64; 4] {
        let top = f64::from(space::EDGE + space::CONTROL + space::EDGE);
        let panel = panel_width(self.canvases[CHANGES].viewport()[0] as f32);
        [f64::from(panel + 2.0 * space::EDGE), top, f64::from(space::EDGE), f64::from(space::EDGE)]
    }

    pub fn compare_fit(&mut self) {
        let Some(compare) = self.vcs.compare.as_mut() else { return };
        let Some(page) = compare.loaded.as_ref().and_then(|loaded| loaded.pages.get(compare.page)) else { return };
        let (lo, hi) = page.extent;
        compare.fit_wanted = false;
        let lead = compare.mode.lead();
        let viewport = self.canvases[lead].viewport();
        let master = &mut self.canvases[CHANGES];
        if viewport[0] > 0.0 {
            master.set_viewport(viewport);
        }
        let insets = self.compare_insets();
        self.canvases[CHANGES].fit(lo, hi, insets);
        self.compare_follow();
    }

    pub(super) fn compare_follow(&mut self) {
        let (center, scale) = (self.canvases[CHANGES].center, self.canvases[CHANGES].points_per_nm);
        for slot in [BEFORE, AFTER] {
            self.canvases[slot].jump_to((center, scale));
        }
    }

    pub fn compare_set_mode(&mut self, mode: Mode) {
        let Some(compare) = self.vcs.compare.as_mut() else { return };
        compare.mode = mode;
    }

    pub fn compare_focus(&mut self, entry: usize, fly: bool) {
        let insets = self.compare_insets();
        let Some(compare) = self.vcs.compare.as_mut() else { return };
        let Some(found) = compare.entries().get(entry).cloned() else { return };
        compare.focus = Some(entry);
        compare.split = None;
        compare.tab = Tab::Changes;
        compare.pin = None;
        let iu = compare.iu_per_mm();
        if let Some(index) = compare.loaded.as_ref().and_then(|loaded| loaded.pages.iter().position(|page| page.sheet == found.sheet)) {
            self.compare_show_page(index);
        }
        let Some(compare) = self.vcs.compare.as_ref() else { return };
        let Some((mut lo, mut hi)) = compare.marker(entry).map(|marker| (marker.lo, marker.hi)) else { return };
        let smallest = (SMALLEST_FRAME_MM * iu) as i32;
        let widen = |lo: &mut i32, hi: &mut i32| {
            let short = smallest - (*hi - *lo);
            if short > 0 {
                *lo -= short / 2;
                *hi += short - short / 2;
            }
        };
        widen(&mut lo.x, &mut hi.x);
        widen(&mut lo.y, &mut hi.y);
        let master = &mut self.canvases[CHANGES];
        if master.viewport()[0] <= 0.0 {
            master.fit(lo, hi, insets);
        } else {
            let target = master.framing(lo, hi, insets);
            if fly {
                master.fly_to(target, motion::SLOW.into());
            } else {
                master.jump_to(target);
            }
        }
        self.compare_context();
    }

    pub fn compare_unfocus(&mut self) {
        if let Some(compare) = self.vcs.compare.as_mut() {
            compare.focus = None;
        }
        self.compare_context();
    }

    fn compare_context(&mut self) {
        let Some(compare) = self.vcs.compare.as_mut() else { return };
        let entries: Vec<usize> = compare.focus.into_iter().collect();
        let Some(loaded) = compare.loaded.as_mut() else { return };
        let Some(detail) = loaded.detail.as_ref() else { return };
        let Some(page) = loaded.pages.get_mut(compare.page) else { return };
        for (side, slot) in [(0, BEFORE), (1, AFTER)] {
            let load::Drawing::Board(board) = &mut page.drawings[slot - CHANGES] else { continue };
            std::mem::swap(&mut self.canvases[slot].scene, &mut board.scene);
            detail.show(board, side, &entries, &loaded.diff);
            std::mem::swap(&mut self.canvases[slot].scene, &mut board.scene);
        }
    }

    pub fn compare_step(&mut self, by: i32) {
        let Some(compare) = self.vcs.compare.as_ref() else { return };
        let placed: Vec<usize> = (0..compare.entries().len()).filter(|&at| compare.entries()[at].area.is_some()).collect();
        if placed.is_empty() {
            return;
        }
        let next = match compare.focus.and_then(|focus| placed.iter().position(|&at| at == focus)) {
            Some(now) => (now as i32 + by).rem_euclid(placed.len() as i32) as usize,
            None => {
                if by > 0 { 0 } else { placed.len() - 1 }
            }
        };
        self.compare_focus(placed[next], true);
    }

    pub fn compare_pick(&mut self, end: End, revision: Option<String>) {
        let Some(compare) = self.vcs.compare.as_mut() else { return };
        match end {
            End::From => compare.from = revision,
            End::To => compare.to = revision,
        }
        compare.unsaved = self.doc.dirty && compare.to.is_none();
        self.compare_load();
    }

    pub fn compare_kind(&mut self, kind: DocKind) {
        let Some(compare) = self.vcs.compare.as_mut() else { return };
        if compare.kind == kind {
            return;
        }
        compare.kind = kind;
        compare.loaded = None;
        self.compare_load();
    }

    pub fn compare_place(&mut self) {
        let Some(compare) = self.vcs.compare.as_mut() else { return };
        compare.placing = !compare.placing;
        compare.draft = None;
        compare.pin = None;
    }

    pub fn compare_draft_at(&mut self, point: [f64; 2], tx: &mut Tx) {
        let at = self.canvases[CHANGES].world_at(point);
        let Some(compare) = self.vcs.compare.as_mut() else { return };
        compare.placing = false;
        compare.pin = None;
        compare.draft = Some(Draft { at, note: TextEdit::new("") });
        tx.focus(NOTE_KEY, false);
    }

    fn compare_review_command(&mut self, name: &str, args: Value) -> bool {
        let Some(compare) = self.vcs.compare.as_mut() else { return false };
        match vcs_call(Some(&compare.project()), name, &args) {
            Ok(_) => {
                compare.read_review();
                true
            }
            Err(error) => {
                compare.review_error = Some(error.to_string());
                false
            }
        }
    }

    pub fn compare_pin_add(&mut self) {
        let Some(compare) = self.vcs.compare.as_ref() else { return };
        let Some(draft) = compare.draft.as_ref() else { return };
        if draft.note.text.trim().is_empty() {
            return;
        }
        let iu = compare.iu_per_mm();
        let args = json!({ "note": draft.note.text, "x_mm": draft.at[0] / iu, "y_mm": draft.at[1] / iu, "file": compare.page_file() });
        if self.compare_review_command("vcs.pin_add", args)
            && let Some(compare) = self.vcs.compare.as_mut()
        {
            compare.draft = None;
            compare.tab = Tab::Pins;
        }
    }

    pub fn compare_pin_resolve(&mut self, id: u32, resolved: bool) {
        self.compare_review_command("vcs.pin_resolve", json!({ "id": id, "resolved": resolved }));
        if resolved && let Some(compare) = self.vcs.compare.as_mut() {
            compare.pin = None;
        }
    }

    pub fn compare_pin_remove(&mut self, id: u32) {
        self.compare_review_command("vcs.pin_remove", json!({ "id": id }));
        if let Some(compare) = self.vcs.compare.as_mut() {
            compare.pin = None;
        }
    }

    pub fn compare_pin_show(&mut self, id: u32) {
        let Some(compare) = self.vcs.compare.as_mut() else { return };
        let Some(pin) = compare.pins().find(|pin| pin.id == id).cloned() else { return };
        compare.draft = None;
        self.compare_unfocus();
        let Some(compare) = self.vcs.compare.as_mut() else { return };
        if let Some(index) = compare.loaded.as_ref().and_then(|loaded| loaded.pages.iter().position(|page| page.file == pin.file)) {
            self.compare_show_page(index);
        }
        let Some(compare) = self.vcs.compare.as_mut() else { return };
        compare.pin = Some(id);
        let iu = compare.iu_per_mm();
        let at = V2::new((pin.x_mm * iu) as i32, (pin.y_mm * iu) as i32);
        let insets = self.compare_insets();
        let master = &mut self.canvases[CHANGES];
        if master.viewport()[0] > 0.0 {
            let center = master.centring(at, at, insets, master.points_per_nm);
            master.fly_to((center, master.points_per_nm), motion::SLOW.into());
        }
    }

    pub fn compare_screen(&self, world: [f64; 2]) -> [f32; 2] {
        let master = &self.canvases[CHANGES];
        let [width, height] = master.viewport();
        [(width / 2.0 + (world[0] - master.center[0]) * master.points_per_nm) as f32, (height / 2.0 + (world[1] - master.center[1]) * master.points_per_nm) as f32]
    }

    fn compare_hit(&self, point: [f64; 2]) -> Option<usize> {
        let compare = self.compare()?;
        let master = &self.canvases[CHANGES];
        let [world_x, world_y] = master.world_at(point);
        let slack = 8.0 / master.points_per_nm.max(f64::MIN_POSITIVE);
        compare
            .markers()
            .iter()
            .filter(|marker| {
                world_x >= f64::from(marker.lo.x) - slack && world_x <= f64::from(marker.hi.x) + slack && world_y >= f64::from(marker.lo.y) - slack && world_y <= f64::from(marker.hi.y) + slack
            })
            .min_by_key(|marker| i64::from(marker.hi.x - marker.lo.x) * i64::from(marker.hi.y - marker.lo.y))
            .map(|marker| marker.entry)
    }

    pub fn compare_drag(&mut self, drag: &Drag, tx: &mut Tx) {
        let travelled = drag.dx.abs().max(drag.dy.abs()) > CLICK_SLOP;
        let button = tx.button();
        if button == PointerButton::Middle || button == PointerButton::Secondary {
            let settings = crate::shell::scroll_settings(self);
            let action = if button == PointerButton::Middle { settings.middle_drag } else { settings.right_drag };
            let master = &mut self.canvases[CHANGES];
            match action {
                kelvin_app::canvas::DragAction::Zoom => master.zoom_drag(drag, settings.zoom_speed),
                _ => master.drag(drag, tx.clock()),
            }
        } else {
            self.canvases[CHANGES].drag(drag, tx.clock());
            if drag.phase == Phase::Up && !travelled {
                let point = [f64::from(drag.x), f64::from(drag.y)];
                if self.compare().is_some_and(|compare| compare.placing) {
                    self.compare_draft_at(point, tx);
                } else if let Some(entry) = self.compare_hit(point) {
                    self.compare_focus(entry, true);
                } else {
                    if let Some(compare) = self.vcs.compare.as_mut() {
                        compare.pin = None;
                        compare.menu = None;
                    }
                    self.compare_unfocus();
                }
            }
        }
        self.compare_follow();
    }

    pub fn compare_wheel(&mut self, event: rune::WheelEvent, clock: f64) {
        let settings = crate::shell::scroll_settings(self);
        self.canvases[CHANGES].scroll_by(&event, &settings, clock);
        self.compare_follow();
    }

    pub fn compare_magnify(&mut self, event: rune::MagnifyEvent) {
        self.canvases[CHANGES].pinch_by(&event);
        self.compare_follow();
    }

    pub fn compare_tick(&mut self, now: f64, tx: &mut Tx) -> bool {
        let mut changed = self.compare_take();
        let Some(compare) = self.vcs.compare.as_mut() else { return changed };
        if now - compare.review_checked >= REVIEW_POLL.as_secs_f64() {
            compare.review_checked = now;
            let stamp = std::fs::metadata(compare.review_path()).and_then(|meta| meta.modified()).ok();
            if stamp != compare.review_stamp {
                compare.read_review();
                changed = true;
            }
        }
        tx.wake_after(REVIEW_POLL);
        let lead = compare.mode.lead();
        let viewport = self.canvases[lead].viewport();
        if viewport[0] > 0.0 {
            for slot in SLOTS {
                if self.canvases[slot].viewport() != viewport {
                    self.canvases[slot].set_viewport(viewport);
                }
            }
        }
        self.canvases[CHANGES].step(now);
        self.compare_follow();
        let master = &mut self.canvases[CHANGES];
        let seen = (master.center, master.points_per_nm, master.viewport());
        let scale = master.points_per_nm;
        for slot in SLOTS {
            self.canvases[slot].scene.lod_scale = view_scale(scale) as f32;
        }
        let Some(compare) = self.vcs.compare.as_mut() else { return changed };
        if seen != compare.seen {
            compare.seen = seen;
            changed = true;
        }
        let focus = compare.focus;
        let stale = compare.decorated.is_none_or(|(at, shown)| shown != focus || (scale / at).ln().abs() > REDECORATE);
        if stale
            && let Some(page) = compare.loaded.as_mut().and_then(|loaded| loaded.pages.get_mut(compare.page))
        {
            page.overlay.decorate(&mut self.canvases[CHANGES].scene, scale, focus);
            compare.decorated = Some((scale, focus));
            changed = true;
        }
        changed
    }
}

pub fn on_key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> Option<bool> {
    let compare = s.vcs.compare.as_mut()?;
    if compare.draft.is_some() && tx.focused() == Some(NOTE_KEY) {
        return Some(match event.key {
            Key::Escape => {
                compare.draft = None;
                true
            }
            Key::Enter if !event.mods.shift => {
                s.compare_pin_add();
                true
            }
            _ => false,
        });
    }
    if event.mods.cmd || event.mods.ctrl || event.mods.alt {
        return Some(false);
    }
    if compare.clash.is_some() {
        return Some(s.clash_key(&event.key));
    }
    let taken = match &event.key {
        Key::Escape => {
            if compare.note_waiting() {
            } else if compare.draft.take().is_some() || std::mem::take(&mut compare.placing) || compare.menu.take().is_some() || compare.pin.take().is_some() {
            } else if compare.focus.is_some() {
                s.compare_unfocus();
            } else {
                s.compare_close();
            }
            true
        }
        Key::Down => {
            s.compare_step(1);
            true
        }
        Key::Up => {
            s.compare_step(-1);
            true
        }
        Key::Home => {
            s.compare_fit();
            true
        }
        Key::Tab => false,
        Key::Text(text) => {
            match text.to_ascii_lowercase().as_str() {
                "j" | "n" => s.compare_step(1),
                "k" => s.compare_step(-1),
                "1" => s.compare_set_mode(Mode::Changes),
                "2" => s.compare_set_mode(Mode::Swipe),
                "3" => s.compare_set_mode(Mode::Before),
                "4" => s.compare_set_mode(Mode::After),
                " " => {
                    let next = if compare.mode == Mode::Before { Mode::After } else { Mode::Before };
                    s.compare_set_mode(next);
                }
                "p" => s.compare_place(),
                "f" | "0" => s.compare_fit(),
                _ => {}
            }
            true
        }
        _ => true,
    };
    Some(taken)
}
