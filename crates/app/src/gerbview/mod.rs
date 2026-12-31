// Port of KiCad 10.0.8 gerbview/gerbview_frame.cpp (the layer list, the active layer, RemapLayers), gerbview/tools/gerbview_control.cpp (HighlightControl, LayerNext, MoveLayerUp) and gerbview/tools/gerbview_selection_tool.cpp (selectable).

mod display;
mod draw_params;
mod print;
pub mod export;
mod host;
mod inspect;
mod list;
mod load;
mod measure;
mod own_files;
mod panel;
mod reload;
mod roles;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use kelvin_engine::drawing_sheet::PageSizeType;
use kelvin_engine::geom::V2;
use kelvin_engine::gerber::{DrawItem, GerberImage, Shape};
use kelvin_engine::settings::builtin_color_themes::default_theme;
use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::settings::gerbview_settings::{GerbviewSettings, new_gerbview_settings};
use kelvin_engine::settings::layer_ids::{B_ADHES, B_CU, B_FAB, B_MASK, B_PASTE, B_SILKS, EDGE_CUTS, F_ADHES, F_CU, F_FAB, F_MASK, F_PASTE, F_SILKS, GERBVIEW_LAYER_ID_START, IN1_CU, IN30_CU, LAYER_CURSOR, LAYER_GERBVIEW_BACKGROUND, LAYER_NEGATIVE_OBJECTS, LAYER_VIA_HOLEWALLS};
use kelvin_render::gerber::{DisplayOptions, Gerbers, Look, Page};
use kelvin_render::pcb::kelvin::{ground, porcelain_ground};
use kelvin_render::{Rgb, Scene};
use rune::{FileDialogOptions, Tx};

use super::keymap::Action;
use super::{GERBER, State, View};
use crate::dialogs::app_settings;
use crate::theme::schematic::to_color4d;
use crate::theme::{Appearance, LayerPalette};

#[cfg(windows)]
mod pick;
pub mod strip;
pub mod zoom;
pub use load::Kind;
pub(super) use display::{page_label, page_size_of};
pub use measure::Measure;
pub use inspect::right;
pub use panel::{stage, view as panel};
pub use roles::Side;

pub const GERBER_DRAWLAYERS_COUNT: usize = 128;
const HIT_SLOP_POINTS: f64 = 4.0;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Highlight {
    pub net: String,
    pub component: String,
    pub attribute: String,
    pub dcode: i32,
}

#[derive(Clone, Copy)]
enum Dialog {
    List(Kind),
    Job,
    Zip,
}

pub struct Gerbview {
    pub settings: GerbviewSettings,
    pub theme: HashMap<i32, Color4d>,
    pub board_colors: Option<HashMap<i32, Color4d>>,
    pub other_open: bool,
    pub options_open: bool,
    pub files: Vec<load::Loaded>,
    pub slots: Vec<Option<usize>>,
    pub active: usize,
    pub drawn: Option<Gerbers>,
    pub highlight: Highlight,
    pub ghost: bool,
    pub xor: bool,
    pub force_opacity: bool,
    pub high_contrast: bool,
    pub opacity: f32,
    pub display: DisplayOptions,
    pub show_dcodes: bool,
    pub flip: bool,
    pub page_limits: bool,
    pub page_sheet: bool,
    pub page_size: PageSizeType,
    page: Page,
    pub selected: Option<(usize, usize)>,
    pub measure: Option<Measure>,
    pub dcodes_open: bool,
    pub export: Option<export::Export>,
    pub draw_params: Option<draw_params::DrawParams>,
    pub print: Option<print::Print>,
    pub export_copper: i32,
    pub stored_map: Option<(i32, Vec<i32>)>,
    pub mru: PathBuf,
    loading: Option<Receiver<load::Batch>>,
    reload: Option<reload::Reload>,
    #[cfg(windows)]
    picking: Option<pick::Picking>,
    dialog: Option<Dialog>,
    queued: Vec<PathBuf>,
    cleared: Option<display::Cleared>,
    restored: Option<display::Restored>,
    scratch: Option<own_files::ScratchDirectory>,
}

impl Default for Gerbview {
    fn default() -> Gerbview {
        let settings = app_settings(new_gerbview_settings);
        Gerbview {
            theme: theme(),
            board_colors: None,
            other_open: false,
            options_open: false,
            files: Vec::new(),
            settings: settings.clone(),
            slots: vec![None; GERBER_DRAWLAYERS_COUNT],
            active: 0,
            drawn: None,
            highlight: Highlight { dcode: -1, ..Highlight::default() },
            ghost: false,
            xor: false,
            force_opacity: false,
            high_contrast: false,
            opacity: settings.appearance_mode_opacity_value as f32,
            display: DisplayOptions::default(),
            show_dcodes: settings.appearance_show_dcodes,
            flip: false,
            page_limits: settings.appearance_show_page_limit,
            page_sheet: false,
            page_size: PageSizeType::from_name(&settings.appearance_page_type).unwrap_or(PageSizeType::Gerber),
            page: Page::default(),
            selected: None,
            measure: None,
            dcodes_open: false,
            export: None,
            draw_params: None,
            print: None,
            export_copper: 2,
            stored_map: None,
            mru: PathBuf::new(),
            loading: None,
            reload: None,
            #[cfg(windows)]
            picking: None,
            dialog: None,
            queued: Vec::new(),
            scratch: None,
            cleared: None,
            restored: None,
        }
    }
}

pub fn is_gerber_set(paths: &[PathBuf]) -> bool {
    !paths.is_empty()
        && paths.iter().all(|p| {
            let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            !p.is_dir() && !crate::shell::assembly::matches(p) && !ext.starts_with("kicad_") && !crate::shell::os_open::is_altium(p)
        })
}

fn to_rgb(c: &Color4d) -> Rgb {
    [c.r as f32, c.g as f32, c.b as f32]
}

fn theme() -> HashMap<i32, Color4d> {
    default_theme().into_iter().collect()
}

impl Gerbview {
    pub fn layer_color(&self, slot: usize) -> Color4d {
        let file = self.file_at(slot);
        let layer = file.and_then(|file| file.image.file_function.as_ref()).and_then(board_layer).or(file.filter(|file| file.excellon).map(|_| LAYER_VIA_HOLEWALLS));
        if let Some(color) = self.board_colors.as_ref().zip(layer).and_then(|(colors, layer)| colors.get(&layer)) {
            return color.clone();
        }
        self.theme.get(&(GERBVIEW_LAYER_ID_START + slot as i32)).cloned().unwrap_or(Color4d::new(1.0, 1.0, 1.0, 1.0))
    }

    pub fn theme_color(&self, layer: i32) -> Color4d {
        self.theme.get(&layer).cloned().unwrap_or(Color4d::UNSPECIFIED)
    }
}

pub fn effective_theme(classic: bool, palette: LayerPalette, user: Option<&HashMap<i32, Color4d>>) -> HashMap<i32, Color4d> {
    let mut theme = chosen_theme(classic);
    if let (LayerPalette::User, false, Some(user)) = (palette, classic, user) {
        for layer in crate::shell::layers_panel::colors::valid_gerber_layers() {
            if let Some(color) = user.get(&layer) {
                theme.insert(layer, color.clone());
            }
        }
    }
    theme
}

const PORCELAIN_LIGHTNESS: f64 = 0.44;
const SLOT_LIGHTNESS: f64 = 0.6;
const SLOT_CHROMA: f64 = 0.13;
const SLOT_HUE_STEP: f64 = 137.5;

fn board_layer(function: &kelvin_engine::gerber::FileFunction) -> Option<i32> {
    let side = |top: i32, bottom: i32| if function.brd_layer_side().eq_ignore_ascii_case("Bot") { bottom } else { top };
    match function.file_type().to_ascii_lowercase().as_str() {
        "copper" if function.brd_layer_side().eq_ignore_ascii_case("Inr") => {
            let number = function.layer_id().get(1..).and_then(|number| number.parse::<i32>().ok()).unwrap_or(2);
            Some((IN1_CU + 2 * (number - 2)).clamp(IN1_CU, IN30_CU))
        }
        "copper" => Some(side(F_CU, B_CU)),
        "soldermask" => Some(side(F_MASK, B_MASK)),
        "legend" => Some(side(F_SILKS, B_SILKS)),
        "paste" => Some(side(F_PASTE, B_PASTE)),
        "glue" => Some(side(F_ADHES, B_ADHES)),
        "assemblydrawing" => Some(side(F_FAB, B_FAB)),
        "profile" => Some(EDGE_CUTS),
        "plated" | "nonplated" | "mixedplating" => Some(LAYER_VIA_HOLEWALLS),
        _ => None,
    }
}

pub fn board_colors(classic: bool, palette: LayerPalette, appearance: Appearance) -> Option<HashMap<i32, Color4d>> {
    (palette == LayerPalette::Kelvin && !classic).then(|| {
        let theme = palette.board(appearance).theme();
        let ground = theme[&kelvin_engine::settings::layer_ids::LAYER_PCB_BACKGROUND].clone();
        theme.into_iter().map(|(layer, color)| (layer, color.mix(&ground, color.a).with_alpha(1.0))).collect()
    })
}

pub fn shown_theme(classic: bool, palette: LayerPalette, appearance: Appearance, user: Option<&HashMap<i32, Color4d>>) -> HashMap<i32, Color4d> {
    let mut theme = effective_theme(classic, palette, user);
    if (palette, classic) == (LayerPalette::Kelvin, false) {
        theme.insert(LAYER_CURSOR, to_color4d(appearance.colors().ink));
    }
    if (palette, classic, appearance) == (LayerPalette::Kelvin, false, Appearance::Porcelain) {
        for layer in crate::shell::layers_panel::colors::valid_gerber_layers().filter(|layer| *layer != LAYER_GERBVIEW_BACKGROUND) {
            let slot = layer - GERBVIEW_LAYER_ID_START;
            if let Some(color) = theme.get_mut(&layer) {
                if (0..GERBER_DRAWLAYERS_COUNT as i32).contains(&slot) {
                    *color = kelvin_render::pcb::kelvin::oklch(SLOT_LIGHTNESS, SLOT_CHROMA, (f64::from(slot) * SLOT_HUE_STEP) % 360.0);
                } else {
                    let (hue, saturation, lightness) = color.to_hsl();
                    color.from_hsl(hue, saturation, lightness.min(PORCELAIN_LIGHTNESS));
                }
            }
        }
    }
    theme
}

impl State {
    pub(super) fn gerber_palette(&self) -> LayerPalette {
        if self.gerbview.settings.base.params.appearance_color_theme == "_builtin_classic" {
            LayerPalette::KiCadClassic
        } else {
            self.ui.layer_colors
        }
    }

    pub fn sync_gerber_theme(&mut self) {
        let classic = self.gerber_palette() == LayerPalette::KiCadClassic;
        self.gerbview.theme = shown_theme(classic, self.ui.layer_colors, self.theme.c.appearance, self.ui.user_theme.as_deref());
        self.gerbview.board_colors = board_colors(classic, self.ui.layer_colors, self.theme.c.appearance);
        self.show_gerbers();
    }
}

fn rgba(c: &Color4d) -> [f64; 4] {
    [c.r, c.g, c.b, c.a]
}

fn chosen_theme(classic: bool) -> HashMap<i32, Color4d> {
    if classic { kelvin_engine::settings::builtin_color_themes::classic_theme().into_iter().collect() } else { theme() }
}

pub(crate) fn background(palette: LayerPalette, classic: bool, appearance: Appearance, theme: &HashMap<i32, Color4d>) -> Rgb {
    match (palette, classic) {
        (LayerPalette::Kelvin, false) if appearance == Appearance::Porcelain => to_rgb(&porcelain_ground()),
        (LayerPalette::Kelvin, false) => to_rgb(&ground()),
        _ => to_rgb(&theme[&LAYER_GERBVIEW_BACKGROUND]),
    }
}

pub fn net_attributes<'a>(image: &'a GerberImage, item: &DrawItem) -> Option<&'a kelvin_engine::gerber::NetAttributes> {
    image.attributes.get(item.attributes as usize)
}

fn bright(h: &Highlight, image: &GerberImage, item: &DrawItem) -> bool {
    if item.clear {
        return false;
    }
    let attributes = net_attributes(image, item);
    let aperture = image.apertures.get(&item.dcode).filter(|_| !matches!(item.shape, Shape::Region { .. }));
    (!h.net.is_empty() && attributes.is_some_and(|a| a.net_name == h.net))
        || (!h.component.is_empty() && attributes.is_some_and(|a| a.component == h.component))
        || (!h.attribute.is_empty() && aperture.is_some_and(|a| a.function == h.attribute))
        || (h.dcode > 0 && aperture.is_some_and(|a| a.number == h.dcode))
}

impl Gerbview {
    fn remember_directory(&mut self, paths: &[PathBuf]) {
        if let Some(parent) = paths.first().and_then(|p| p.parent()) {
            self.mru = parent.to_path_buf();
        }
    }

    pub fn loaded(&self) -> usize {
        self.slots.iter().flatten().count()
    }

    fn room(&self) -> usize {
        GERBER_DRAWLAYERS_COUNT - self.loaded()
    }

    pub fn file_at(&self, slot: usize) -> Option<&load::Loaded> {
        self.slots.get(slot).copied().flatten().map(|i| &self.files[i])
    }

    pub fn name(&self, slot: usize) -> String {
        self.display_name(slot, false)
    }

    pub(super) fn display_name(&self, slot: usize, name_only: bool) -> String {
        self.file_at(slot).map_or_else(|| format!("Graphic layer {}", slot + 1), |f| {
            let file_name = std::path::Path::new(&f.name).file_name().map_or_else(|| f.name.clone(), |n| n.to_string_lossy().into_owned());
            list::display_name(slot, &file_name, f.image.file_function.as_ref(), name_only)
        })
    }

    fn next_available(&self) -> Option<usize> {
        self.slots.iter().position(Option::is_none)
    }

    fn add(&mut self, file: load::Loaded) -> Option<usize> {
        let slot = self.next_available()?;
        self.files.push(file);
        self.slots[slot] = Some(self.files.len() - 1);
        Some(slot)
    }

    fn sort_by_extension(&mut self) {
        let files = &self.files;
        list::sort_slots(&mut self.slots, |&a, &b| list::before_by_extension(&files[a].name, &files[b].name));
    }

    fn sort_by_x2(&mut self) {
        let files = &self.files;
        list::sort_slots(&mut self.slots, |&a, &b| list::before_by_z_order(files[a].image.file_function.as_ref(), files[b].image.file_function.as_ref()));
    }

    fn remove_slot(&mut self, slot: usize) -> Option<load::Loaded> {
        let file = self.slots[slot].take()?;
        self.reload = None;
        self.restored = None;
        self.slots[slot..].rotate_left(1);
        let removed = self.files.remove(file);
        for s in self.slots.iter_mut().flatten() {
            if *s > file {
                *s -= 1;
            }
        }
        self.selected = None;
        Some(removed)
    }

    pub fn can_undo_clear(&self) -> bool {
        self.cleared.is_some()
    }

    fn clear_all(&mut self) {
        self.reload = None;
        self.restored = None;
        self.files.clear();
        self.slots = vec![None; GERBER_DRAWLAYERS_COUNT];
        self.active = 0;
        self.selected = None;
        self.cleared = None;
    }

    fn add_all(&mut self, files: Vec<load::Loaded>) -> Option<usize> {
        let slots: Vec<usize> = files.into_iter().filter_map(|f| self.add(f)).collect();
        slots.first().copied()
    }

    fn apply(&mut self, steps: Vec<load::Step>) -> Vec<load::Report> {
        self.reload = None;
        self.restored = None;
        let mut reports = Vec::new();
        self.cleared = None;
        for step in steps {
            match step {
                load::Step::Files { files, sort_if_first } => {
                    let first = self.loaded() == 0;
                    if let Some(slot) = self.add_all(files) {
                        self.active = slot;
                    }
                    if first && sort_if_first {
                        self.sort_by_extension();
                    }
                }
                load::Step::Zip(files) => {
                    let x2 = files.iter().any(|f| f.image.is_x2);
                    let first = self.add_all(files);
                    if x2 { self.sort_by_x2() } else { self.sort_by_extension() }
                    if let Some(slot) = first {
                        self.active = slot;
                    }
                }
                load::Step::Job(files) => {
                    self.clear_all();
                    let first = self.add_all(files);
                    if let Some(slot) = first {
                        self.active = slot;
                    }
                    self.sort_by_x2();
                }
                load::Step::Report(report) => reports.push(report),
            }
        }
        reports
    }

    pub fn roles(&self) -> Vec<(usize, roles::Role)> {
        let slots: Vec<(usize, usize)> = self.slots.iter().enumerate().filter_map(|(slot, file)| file.map(|file| (slot, file))).collect();
        let names: Vec<String> = slots.iter().map(|&(_, file)| self.files[file].name.clone()).collect();
        let mut roles: Vec<(usize, roles::Role)> = slots.iter().zip(roles::stems(&names)).map(|(&(slot, file), (stem, extension))| (slot, roles::role(&self.files[file], &stem, &extension))).collect();
        roles.sort_by_key(|(slot, role)| (role.place, role.layer, *slot));
        roles
    }

    pub fn role_name(&self, slot: usize) -> String {
        self.roles().into_iter().find(|(at, _)| *at == slot).map_or_else(|| self.display_name(slot, true), |(_, role)| role.name)
    }

    pub fn side(&self) -> Option<Side> {
        let roles = self.roles();
        Side::ALL.into_iter().find(|side| roles.iter().all(|(slot, role)| self.file_at(*slot).is_some_and(|file| file.visible == side.shows(role.place))))
    }

    pub fn has_sides(&self) -> bool {
        self.roles().iter().any(|(_, role)| role.place < roles::Place::Outline)
    }

    fn draw_order(&self) -> Vec<usize> {
        let active = self.slots.get(self.active).copied().flatten();
        let mut order: Vec<usize> = self.roles().iter().rev().filter_map(|(slot, _)| self.slots[*slot]).filter(|&f| Some(f) != active).collect();
        order.extend(active);
        order
    }

    fn diff_layers(&self) -> Vec<bool> {
        let mut diff = vec![self.xor; self.files.len()];
        let mut last = None;
        for (slot, file) in self.slots.iter().enumerate() {
            if let Some(f) = file.filter(|&f| self.files[f].visible) {
                if last.is_none() || slot != self.active {
                    last = Some(f);
                }
            }
        }
        if let Some(f) = last {
            diff[f] = false;
        }
        diff
    }

    fn selectable(&self, file: usize, item: usize) -> bool {
        let f = &self.files[file];
        f.visible && (self.ghost || !f.image.items[item].clear)
    }
}

fn dialog_options(dialog: Dialog) -> FileDialogOptions {
    match dialog {
        Dialog::List(Kind::Gerber) => FileDialogOptions { title: "Open Gerber Files…".into(), ..FileDialogOptions::default() }.filter("Gerber files", &["gbr", "gtl", "gbl", "gto", "gbo", "gts", "gbs", "gtp", "gbp", "gko", "gm1", "pho"]),
        Dialog::List(Kind::Excellon) => FileDialogOptions { title: "Open NC (Excellon) Drill File(s)".into(), ..FileDialogOptions::default() }.filter("Drill files", &["drl", "xln", "exc", "nc"]),
        Dialog::List(Kind::Detect) => FileDialogOptions { title: "Open Gerber Files…".into(), ..FileDialogOptions::default() },
        Dialog::Job => FileDialogOptions { title: "Open Gerber Job File".into(), ..FileDialogOptions::default() }.filter("Gerber job file", &["gbrjob"]),
        Dialog::Zip => FileDialogOptions { title: "Open Zip File".into(), ..FileDialogOptions::default() }.filter("Zip file", &["zip"]),
    }
}

impl State {
    pub fn queue_gerbers(&mut self, paths: Vec<PathBuf>) {
        self.ui.view = View::Gerber;
        self.gerbview.remember_directory(&paths);
        if rune::is_headless() {
            let steps = load::open_files(&paths, self.gerbview.room());
            self.install_gerbers(steps, true);
        } else {
            self.gerbview.queued = paths;
        }
    }

    pub fn start_queued_gerbers(&mut self) {
        let paths = std::mem::take(&mut self.gerbview.queued);
        if !paths.is_empty() {
            let room = self.gerbview.room();
            self.spawn_gerbers(move || load::open_files(&paths, room));
        }
    }

    pub fn gerbview_takes(&mut self, a: Action) -> bool {
        match a {
            Action::ClearSelection => {
                if self.gerbview.export.is_some() {
                    self.gerbview.export = None;
                } else if self.gerbview.reload.take().is_none() && !self.cancel_measure() {
                    self.gerbview.selected = None;
                    self.show_gerbers();
                }
                true
            }
            Action::Undo => {
                self.undo_clear();
                true
            }
            Action::SelectAll | Action::Delete => true,
            Action::HighContrastToggle | Action::HighContrastCycle => {
                self.gerbview.high_contrast = !self.gerbview.high_contrast;
                self.show_gerbers();
                true
            }
            _ => false,
        }
    }

    fn open_gerber_list(&mut self, paths: Vec<PathBuf>, kind: Kind) {
        self.gerbview.remember_directory(&paths);
        let room = self.gerbview.room();
        self.spawn_gerbers(move || load::open_list(&paths, kind, room));
    }

    fn spawn_gerbers(&mut self, read: impl FnOnce() -> Vec<load::Step> + Send + 'static) {
        self.gerbview.reload = None;
        self.read_gerbers(move || load::Batch::Open(read()));
    }

    fn read_gerbers(&mut self, read: impl FnOnce() -> load::Batch + Send + 'static) {
        let (send, receive) = channel();
        let waker = self.waker.clone();
        let monitor = self.background_jobs.clone();
        let job = monitor.create("Loading Gerber files");
        job.report("Reading the plot and drill files");
        kelvin_engine::threads::run_on_thread_or_here("kelvin-gerbers", move || {
            let steps = read();
            monitor.remove(&job);
            let _ = send.send(steps);
            if let Some(waker) = waker {
                waker();
            }
        });
        self.gerbview.loading = Some(receive);
    }

    pub fn gerbers_loading(&self) -> bool {
        self.gerbview.loading.is_some()
    }

    #[cfg(windows)]
    fn take_picked_gerbers(&mut self) {
        let Some(picking) = self.gerbview.picking.as_ref() else { return };
        match picking.receive.try_recv() {
            Ok(paths) => {
                let kind = picking.kind;
                self.gerbview.picking = None;
                if !paths.is_empty() {
                    self.open_gerber_list(paths, kind);
                }
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => self.gerbview.picking = None,
        }
    }

    pub fn take_gerbers(&mut self, tx: &mut Tx) -> bool {
        let expired = self.poll_gerber_restore(tx);
        #[cfg(windows)]
        self.take_picked_gerbers();
        #[cfg(windows)]
        if let (Some(Dialog::List(kind)), false, false) = (self.gerbview.dialog, rune::is_headless(), self.gerbview.picking.is_some()) {
            self.gerbview.dialog = None;
            let directory = Some(self.gerbview.mru.clone()).filter(|directory| !directory.as_os_str().is_empty());
            self.gerbview.picking = Some(pick::pick_files(dialog_options(Dialog::List(kind)), directory, kind, self.waker.clone()));
        }
        if let Some(dialog) = self.gerbview.dialog.take() {
            tx.open_file(dialog_options(dialog), move |s: &mut State, result, _| match result {
                Ok(Some(path)) => match dialog {
                    Dialog::List(kind) => s.open_gerber_list(vec![path], kind),
                    Dialog::Job | Dialog::Zip => s.drop_gerbers(&[path]),
                },
                Ok(None) => {}
                Err(error) => s.say(crate::shell::feedback::Kind::Info, "No file dialog", format!("{error}. Drop the files on the Gerber view instead.")),
            });
        }
        let Some(receive) = &self.gerbview.loading else { return expired };
        let steps = match receive.try_recv() {
            Ok(steps) => steps,
            Err(TryRecvError::Empty) => return expired,
            Err(TryRecvError::Disconnected) => {
                self.gerbview.loading = None;
                self.say(crate::shell::feedback::Kind::LoadFailed, "Gerber files could not be read", "Try opening the files again.");
                return true;
            }
        };
        self.gerbview.loading = None;
        self.finish_gerbers(steps);
        true
    }

    fn install_gerbers(&mut self, steps: Vec<load::Step>, at_once: bool) {
        let before = self.gerbview.loaded();
        let mut failed: Option<crate::shell::explain::Explained> = None;
        for report in self.gerbview.apply(steps) {
            match report {
                load::Report::Failure(issue) => match &mut failed {
                    Some(first) => {
                        first.details.push_str(&format!("\n{}: {}", issue.cause, issue.details));
                    }
                    None => failed = Some(issue),
                },
                load::Report::Messages { title, lines } => {
                    let detail = lines.into_iter().take(3).collect::<Vec<_>>().join(" ");
                    self.say(crate::shell::feedback::Kind::Info, title, detail);
                }
            }
        }
        if let Some(issue) = failed {
            self.say_error(issue);
        }
        self.rebuild_gerbers();
        if self.gerbview.loaded() > before {
            self.ui.view = View::Gerber;
            self.fit(View::Gerber, !at_once);
        }
    }

    pub fn rebuild_gerbers(&mut self) {
        let images: Vec<&GerberImage> = self.gerbview.files.iter().map(|f| &*f.image).collect();
        let (mut scene, drawn) = kelvin_render::gerber::build(&images, background(self.ui.layer_colors, self.gerber_palette() == LayerPalette::KiCadClassic, self.theme.c.appearance, &self.gerbview.theme), &self.gerbview.display);
        scene.mirror = self.gerbview.flip;
        self.canvases[GERBER].scene = scene;
        self.gerbview.drawn = Some(drawn);
        self.gerbview.page = Page::default();
        if let Some(m) = self.gerbview.measure.as_mut() {
            m.origin = None;
        }
        self.show_gerbers();
        self.repaint_gerber_detail();
    }

    pub fn show_gerbers(&mut self) {
        if self.gerbview.drawn.is_none() {
            return;
        }
        let look = self.page_look();
        self.gerbview.page.update(&mut self.canvases[GERBER].scene, look);
        let classic = self.gerber_palette() == LayerPalette::KiCadClassic;
        let g = &self.gerbview;
        let Some(drawn) = &g.drawn else { return };
        let page = g.page.layers();
        let mut colors = vec![[1.0; 3]; g.files.len()];
        for (slot, file) in g.slots.iter().enumerate() {
            if let Some(f) = file {
                colors[*f] = if g.high_contrast && slot != g.active { [0.75; 3] } else { to_rgb(&g.layer_color(slot)) };
            }
        }
        let visible: Vec<bool> = g.files.iter().map(|f| f.visible).collect();
        let order = g.draw_order();
        let ghost = g.ghost.then(|| to_rgb(&g.theme[&LAYER_NEGATIVE_OBJECTS]));
        let dcodes = g.show_dcodes.then(|| display::dcode_color(&g.theme));
        let scene: &mut Scene = &mut self.canvases[GERBER].scene;
        scene.background = background(self.ui.layer_colors, classic, self.theme.c.appearance, &g.theme);
        let diff = g.diff_layers();
        let opacity = if g.force_opacity { g.opacity } else { 1.0 };
        drawn.show(scene, &Look { colors: &colors, opacity, visible: &visible, diff: &diff, order: &order, ghost, dcodes, page: &page });
        if g.sketch_all() {
            drawn.dim_sketch_layers(scene, g.slots.get(g.active).copied().flatten());
        }
        let selected = g.selected;
        drawn.emphasize(scene, |file, item| selected == Some((file, item)) || bright(&g.highlight, &g.files[file].image, &g.files[file].image.items[item]));
    }

    pub fn gerber_bounds(&self) -> Option<(V2, V2)> {
        let g = &self.gerbview;
        g.drawn.as_ref()?.bounds((0..g.files.len()).filter(|&f| g.files[f].visible))
    }

    pub fn gerber_pick(&mut self, at: V2, slop_points: f64) {
        let canvas = &self.canvases[GERBER];
        let slop = (slop_points / canvas.points_per_nm).round() as i32;
        let g = &self.gerbview;
        let Some(drawn) = &g.drawn else { return };
        let order = g.draw_order();
        let rank = |file: usize| order.iter().position(|&f| f == file).unwrap_or(0);
        let hit = canvas.scene.hit_test(at, slop).into_iter().filter_map(|(h, _)| drawn.owner(h)).filter(|&(f, i)| g.selectable(f, i)).max_by_key(|&(f, i)| (rank(f), i));
        self.gerbview.selected = hit;
        self.show_gerbers();
    }

    pub fn select_gerber_at(&mut self, [point_x, point_y]: [f32; 2]) {
        let canvas = &self.canvases[GERBER];
        let [wx, wy] = canvas.world_at([f64::from(point_x), f64::from(point_y)]);
        let at = V2::new(wx.round() as i32, wy.round() as i32);
        if self.gerbview.measure.is_some() {
            self.measure_click(at);
            return;
        }
        self.gerber_pick(at, HIT_SLOP_POINTS);
    }

    fn set_active_gerber(&mut self, slot: usize) {
        self.gerbview.active = slot;
        self.show_gerbers();
    }

    fn highlight_from_selection(&mut self, a: Action) {
        let g = &mut self.gerbview;
        if a == Action::GerbHighlightClear {
            g.highlight = Highlight { dcode: -1, ..Highlight::default() };
            self.show_gerbers();
            return;
        }
        let Some((file, index)) = g.selected else { return };
        let image = &g.files[file].image;
        let item = &image.items[index];
        let attributes = net_attributes(image, item).cloned().unwrap_or_default();
        match a {
            Action::GerbHighlightNet => g.highlight.net = attributes.net_name,
            Action::GerbHighlightComponent => g.highlight.component = attributes.component,
            Action::GerbHighlightAttribute => {
                if let Some(aperture) = image.apertures.get(&item.dcode) {
                    g.highlight.attribute = aperture.function.clone();
                }
            }
            _ => {
                if let Some(aperture) = image.apertures.get(&item.dcode).filter(|a| a.number > 0) {
                    g.highlight.dcode = aperture.number;
                }
            }
        }
        self.show_gerbers();
    }

    pub fn highlight_menu_entries(&self) -> Vec<(Action, String)> {
        use kelvin_engine::gerber::{NET_COMPONENT, NET_NET, NET_PAD};
        let g = &self.gerbview;
        let Some((file, index)) = g.selected else { return Vec::new() };
        let image = &g.files[file].image;
        let item = &image.items[index];
        let attributes = net_attributes(image, item).cloned().unwrap_or_default();
        let aperture = image.apertures.get(&item.dcode).filter(|_| !matches!(item.shape, Shape::Region { .. }));
        let mut entries = Vec::new();
        if attributes.kind & (NET_PAD | NET_COMPONENT) != 0 {
            entries.push((Action::GerbHighlightComponent, format!("Highlight Items of Component '{}'", attributes.component)));
        }
        if attributes.kind & NET_NET != 0 {
            entries.push((Action::GerbHighlightNet, format!("Highlight Items of Net '{}'", crate::shell::net_name::display_net(&attributes.net_name))));
        }
        if let Some(aperture) = aperture {
            if !aperture.function.is_empty() {
                entries.push((Action::GerbHighlightAttribute, format!("Highlight Aperture Type '{}'", aperture.function)));
            }
            entries.push((Action::GerbHighlightDCode, format!("Highlight DCode D{}", aperture.number)));
        }
        entries
    }

    pub fn run_gerbview(&mut self, a: Action) {
        let loaded = self.gerbview.loaded();
        let active = self.gerbview.active;
        match a {
            Action::ViewGerber => {
                self.ui.view = View::Gerber;
                self.ui.marquee = None;
            }
            Action::GerbOpenAutodetected => self.gerbview.dialog = Some(Dialog::List(Kind::Detect)),
            Action::GerbOpenGerber => self.gerbview.dialog = Some(Dialog::List(Kind::Gerber)),
            Action::GerbOpenDrill => self.gerbview.dialog = Some(Dialog::List(Kind::Excellon)),
            Action::GerbOpenJob => self.gerbview.dialog = Some(Dialog::Job),
            Action::GerbOpenZip => self.gerbview.dialog = Some(Dialog::Zip),
            Action::GerbShowSource => self.show_source(),
            Action::GerbToggleLayers => crate::shell::dock::toggle(self, crate::shell::dock::Side::Left, crate::shell::dock::via_of(self)),
            Action::GerbLayerNext | Action::GerbLayerPrev => {
                let order: Vec<(usize, roles::Place)> = self.gerbview.roles().into_iter().map(|(slot, role)| (slot, role.place)).collect();
                let at = order.iter().position(|(slot, _)| *slot == active);
                let next = if a == Action::GerbLayerNext { at.map_or(Some(0), |at| Some(at + 1)) } else { at.and_then(|at| at.checked_sub(1)) };
                if let Some(&(slot, place)) = next.and_then(|next| order.get(next)) {
                    self.gerbview.other_open |= place == roles::Place::Other;
                    self.set_active_gerber(slot);
                }
            }
            Action::GerbMoveUp if active > 0 => {
                self.gerbview.slots.swap(active, active - 1);
                self.set_active_gerber(active - 1);
            }
            Action::GerbMoveDown if active + 1 < loaded => {
                self.gerbview.slots.swap(active, active + 1);
                self.set_active_gerber(active + 1);
            }
            Action::GerbSortX2 => {
                self.gerbview.sort_by_x2();
                self.show_gerbers();
            }
            Action::GerbSortExtension => {
                self.gerbview.sort_by_extension();
                self.show_gerbers();
            }
            Action::GerbClearLayer => self.clear_current_layer(),
            Action::GerbClearAll => self.clear_all_layers(),
            Action::GerbReload => self.reload_gerbers(),
            Action::GerbNegative => {
                self.gerbview.ghost = !self.gerbview.ghost;
                self.show_gerbers();
            }
            Action::GerbForceOpacity => {
                self.gerbview.force_opacity = !self.gerbview.force_opacity;
                self.gerbview.xor &= !self.gerbview.force_opacity;
                self.show_gerbers();
            }
            Action::GerbXor => {
                self.gerbview.xor = !self.gerbview.xor;
                self.gerbview.force_opacity &= !self.gerbview.xor;
                self.show_gerbers();
            }
            Action::GerbMeasure => self.toggle_measure(),
            Action::SelectionTool if self.gerbview.measure.is_some() => self.toggle_measure(),
            Action::GerbShowDCodes => self.gerbview.dcodes_open = !self.gerbview.dcodes_open,
            Action::GerbExportToPcbnew => self.open_export(),
            Action::GerbLayerDrawParams => self.open_draw_params(),
            Action::GerbHighlightClear | Action::GerbHighlightNet | Action::GerbHighlightComponent | Action::GerbHighlightAttribute | Action::GerbHighlightDCode => self.highlight_from_selection(a),
            _ => {
                self.display_control(a);
            }
        }
    }

    pub fn apply_gerbview_display(&mut self, settings: &GerbviewSettings) {
        let g = &mut self.gerbview;
        g.settings = settings.clone();
        g.show_dcodes = settings.appearance_show_dcodes;
        g.page_limits = settings.appearance_show_page_limit;
        g.opacity = settings.appearance_mode_opacity_value as f32;
        g.page_size = PageSizeType::from_name(&settings.appearance_page_type).unwrap_or(PageSizeType::Gerber);
        self.sync_gerber_theme();
    }

    pub fn apply_gerbview_sketch(&mut self, fill: [bool; 3]) {
        let [flashed_items_fill, lines_fill, polygons_fill] = fill;
        let display = DisplayOptions { flashed_items_fill, lines_fill, polygons_fill };
        if self.gerbview.display != display {
            self.gerbview.display = display;
            self.rebuild_gerbers();
        }
    }

    pub fn show_gerber_side(&mut self, side: Side) {
        for (slot, role) in self.gerbview.roles() {
            if let Some(file) = self.gerbview.slots[slot] {
                self.gerbview.files[file].visible = side.shows(role.place);
            }
        }
        if self.gerbview.selected.is_some_and(|(file, _)| !self.gerbview.files[file].visible) {
            self.gerbview.selected = None;
        }
        if self.gerbview.flip != (side == Side::Back) {
            self.run_gerbview(Action::GerbFlipView);
        }
        self.show_gerbers();
    }

    pub fn show_only_gerber_file(&mut self, only: usize) {
        let alone = self.gerbview.files.iter().enumerate().all(|(file, f)| f.visible == (file == only));
        for (file, f) in self.gerbview.files.iter_mut().enumerate() {
            f.visible = alone || file == only;
        }
        if self.gerbview.selected.is_some_and(|(file, _)| !self.gerbview.files[file].visible) {
            self.gerbview.selected = None;
        }
        self.show_gerbers();
    }

    pub fn show_gerber_file(&mut self, file: usize, visible: bool) {
        if let Some(f) = self.gerbview.files.get_mut(file) {
            f.visible = visible;
        }
        if self.gerbview.selected.is_some_and(|(f, _)| f == file) && !visible {
            self.gerbview.selected = None;
        }
        self.show_gerbers();
    }

    pub fn activate_gerber_slot(&mut self, slot: usize) {
        if self.gerbview.file_at(slot).is_some() {
            self.set_active_gerber(slot);
        }
    }

    pub fn drop_gerbers(&mut self, paths: &[PathBuf]) {
        self.gerbview.remember_directory(paths);
        let room = self.gerbview.room();
        let paths = paths.to_vec();
        self.spawn_gerbers(move || load::open_files(&paths, room));
    }
}

fn middle_item(s: &mut State, wanted: impl Fn(&GerberImage, &DrawItem) -> bool) -> Option<(usize, usize)> {
    let g = &s.gerbview;
    let matching = |file: usize| g.files[file].image.items.iter().filter(|item| !item.clear && wanted(&g.files[file].image, item)).count();
    let busiest = (0..g.slots.len()).filter(|&slot| g.slots[slot].is_some()).max_by_key(|&slot| g.slots[slot].map_or(0, matching))?;
    s.set_active_gerber(busiest);
    let file = s.gerbview.slots[s.gerbview.active]?;
    let items = &s.gerbview.files[file].image.items;
    let image = &s.gerbview.files[file].image;
    (items.len() / 2..items.len()).chain(0..items.len() / 2).find(|&i| !items[i].clear && wanted(image, &items[i])).map(|i| (file, i))
}

pub fn select_middle_item(s: &mut State) {
    s.gerbview.selected = middle_item(s, |_, _| true);
    s.show_gerbers();
}

pub fn context_menu_scene(s: &mut State) {
    s.gerbview.selected = middle_item(s, |image, item| {
        net_attributes(image, item).is_some_and(|a| !a.net_name.is_empty() && !a.component.is_empty())
            && !matches!(item.shape, Shape::Region { .. })
            && image.apertures.get(&item.dcode).is_some_and(|a| !a.function.is_empty())
    });
    s.show_gerbers();
    crate::shell::palette::menu::open(s, [720.0, 360.0]);
    if let Some(menu) = s.palette.menu.as_mut() {
        menu.open = Some(0);
    }
}

pub fn highlight_middle_net(s: &mut State) {
    s.gerbview.selected = middle_item(s, |image, item| net_attributes(image, item).is_some_and(|a| !a.net_name.is_empty()));
    s.run(Action::GerbHighlightNet);
}

pub fn highlight_middle_component(s: &mut State) {
    s.gerbview.selected = middle_item(s, |image, item| net_attributes(image, item).is_some_and(|a| !a.component.is_empty()));
    s.run(Action::GerbHighlightComponent);
}

pub fn highlight_middle_attribute(s: &mut State) {
    s.gerbview.selected = middle_item(s, |image, item| !matches!(item.shape, Shape::Region { .. }) && image.apertures.get(&item.dcode).is_some_and(|a| !a.function.is_empty()));
    s.run(Action::GerbHighlightAttribute);
}

pub fn highlight_middle_dcode(s: &mut State) {
    s.gerbview.selected = middle_item(s, |_, item| matches!(item.shape, Shape::Flash { .. }));
    s.run(Action::GerbHighlightDCode);
}

pub fn hide_every_other(s: &mut State) {
    let files = s.gerbview.slots.iter().flatten().copied();
    for file in files.skip(1).step_by(2) {
        s.gerbview.files[file].visible = false;
    }
    s.show_gerbers();
}

pub fn measure_across(s: &mut State) {
    let Some((lo, hi)) = s.gerber_bounds() else { return };
    s.run(Action::GerbMeasure);
    s.measure_click(V2::new(lo.x + (hi.x - lo.x) / 5, lo.y + (hi.y - lo.y) / 4));
    s.measure_click(V2::new(hi.x - (hi.x - lo.x) / 5, hi.y - (hi.y - lo.y) / 3));
}

pub fn draw_params_scene(s: &mut State) {
    s.run(Action::GerbLayerDrawParams);
    if let Some(params) = s.gerbview.draw_params.as_mut() {
        params.set_for_scene("12.5", "-4", "15");
    }
    s.apply_draw_params();
    s.run(Action::GerbLayerDrawParams);
}

pub fn pick_first_export_layer(s: &mut State) {
    s.assign_known();
    if let Some(export) = s.gerbview.export.as_mut() {
        export.picking = Some(0);
    }
}

pub fn print_scene(s: &mut State) {
    s.open_gerber_print();
    if let Some(print) = s.gerbview.print.as_mut() {
        print.set_for_scene(1, "1.000000", true, false);
    }
}
