// Port of KiCad 10.0.8 pcbnew/pcb_painter.cpp (PCB_PAINTER::Draw and its helpers) and the display options it reads.

pub mod gal;
mod barcode;
mod geometry;
mod image;
mod labels;
mod pad;
mod shape;
mod text;
pub(crate) mod track;
mod zone;
pub(crate) mod dimension;
mod misc;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};

use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::board_connected_item::ItemRef;
use kelvin_engine::pcb::connectivity::ConnectivityData;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::layer::{Lset, PcbLayerId};
use kelvin_engine::pcb::pad::PadAttrib;
use kelvin_engine::pcb::padstack::UnconnectedLayerMode;
use kelvin_engine::pcb::track::BoardTrack;

use super::color::{takes_net_color, HighContrastMode, ItemClass, Paint};
use super::layers::{is_pcb_layer, is_physical_layer, Visibility};
use gal::{Gal, Prim};

pub use geometry::pcb_iu_per_mm;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum ZoneDisplayMode {
    #[default]
    ShowFilled,
    ShowZoneOutline,
    ShowFractureBorders,
    ShowTriangulation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum TrackClearanceMode {
    DoNotShow,
    ShowWhileRouting,
    #[default]
    ShowWithViaWhileRouting,
    ShowWithViaWhileRoutingOrDragging,
    ShowWithViaAlways,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DisplayOptions {
    pub net_names: i32,
    pub pad_clearance: bool,
    pub track_clearance: TrackClearanceMode,
    pub pad_fill: bool,
    pub track_fill: bool,
    pub via_fill: bool,
    pub graphics_fill: bool,
    pub text_fill: bool,
    pub pad_numbers: bool,
    pub use_via_color_for_normal_th_padstacks: bool,
    pub force_show_fields_when_fp_selected: bool,
    pub zone_display: ZoneDisplayMode,
    pub show_page_limits: bool,
    pub ratsnest_thickness: f64,
    pub pad_keyline: bool,
    pub legible_labels: bool,
    pub printing: bool,
    pub plotting: bool,
}

impl Default for DisplayOptions {
    fn default() -> DisplayOptions {
        DisplayOptions {
            net_names: 3,
            pad_clearance: true,
            track_clearance: TrackClearanceMode::default(),
            pad_fill: true,
            track_fill: true,
            via_fill: true,
            graphics_fill: true,
            text_fill: true,
            pad_numbers: true,
            use_via_color_for_normal_th_padstacks: false,
            force_show_fields_when_fp_selected: true,
            zone_display: ZoneDisplayMode::ShowFilled,
            show_page_limits: true,
            ratsnest_thickness: 0.5,
            pad_keyline: false,
            legible_labels: false,
            printing: false,
            plotting: false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Inputs {
    pub unconnected: HashSet<(Kiid, PcbLayerId)>,
    pub clearance: HashMap<(Kiid, PcbLayerId), i32>,
    pub net_names: HashMap<i32, String>,
}

pub fn flash_reads_connectivity(board: &Board, item: ItemId) -> bool {
    let reads = |mode: UnconnectedLayerMode| !matches!(mode, UnconnectedLayerMode::KeepAll | UnconnectedLayerMode::StartEndOnly);
    match item {
        ItemId::Track(t) => matches!(&board.tracks[t], BoardTrack::Via(via) if reads(via.padstack.unconnected_layer_mode)),
        ItemId::FpPad(f, p) => {
            let pad = &board.footprints[f].pads[p];
            pad.attribute == PadAttrib::Pth && reads(pad.padstack.unconnected_layer_mode)
        }
        _ => false,
    }
}

impl Inputs {
    pub fn from_connectivity(board: &Board, connectivity: &ConnectivityData) -> Inputs {
        let mut unconnected = HashSet::new();
        let copper = Lset::all_cu().cu_stack();
        let mut check = |item: ItemRef, uuid: Kiid| {
            for &layer in &copper {
                if !connectivity.flash_layer(board, item, layer) {
                    unconnected.insert((uuid, layer));
                }
            }
        };
        for (t, track) in board.tracks.iter().enumerate() {
            if let BoardTrack::Via(via) = track {
                if flash_reads_connectivity(board, ItemId::Track(t)) {
                    check(ItemRef::Track(t as u32), via.uuid);
                }
            }
        }
        for (f, fp) in board.footprints.iter().enumerate() {
            for (p, pad) in fp.pads.iter().enumerate() {
                if flash_reads_connectivity(board, ItemId::FpPad(f, p)) {
                    check(ItemRef::Pad { footprint: f as u32, pad: p as u32 }, pad.uuid);
                }
            }
        }
        Inputs { unconnected, ..Inputs::default() }
    }
}

#[derive(Clone, Debug)]
pub struct PaintState<'a> {
    pub board: &'a Board,
    pub inputs: &'a Inputs,
    pub display: &'a DisplayOptions,
    pub visibility: &'a Visibility,
    pub active_layer: i32,
    pub high_contrast: HighContrastMode,
    pub flipped: bool,
    pub net_color_index: &'a HashMap<i32, u16>,
    pub selected_footprints: &'a HashSet<Kiid>,
    pub forced_transparency: &'a [u8],
    pub footprint_tints: &'a [u32],
    pub world_per_pixel: f64,
    pub net_labels: std::sync::Arc<HashSet<Kiid>>,
    pub translucent_tracks: bool,
}

pub mod deps {
    pub const ACTIVE_LAYER: u8 = 1;
    pub const VISIBILITY: u8 = 2;
    pub const NET_COLORS: u8 = 4;
    pub const SELECTION: u8 = 8;
    pub const ELEMENTS: u8 = 16;
    pub const PHYSICAL: u8 = 32;
    pub const ZOOM: u8 = 64;
    pub const TRACK_OPACITY: u8 = 128;
}

pub fn view_scale(pixels_per_nm: f64) -> f64 {
    pixels_per_nm / (91.0 * 1e-9 / 0.0254)
}

pub const LOD_HIDE: f64 = f64::MAX;
pub const LOD_SHOW: f64 = 0.0;

pub fn lod_scale_for_threshold(what: i64, threshold: i64) -> f64 {
    if what == 0 {
        return LOD_HIDE;
    }
    threshold as f64 / what as f64
}

pub struct Painter<'a> {
    pub st: &'a PaintState<'a>,
    pub gal: Gal,
    pub deps: u8,
    pub read: Cell<Lset>,
    pub anys: Cell<[Lset; 2]>,
    pub physical: Cell<bool>,
    pub max_error: i32,
    pub hole_plating_thickness: i32,
    pub locked_shadow_margin: i32,
    pub class: ItemClass,
    pub net_color: u16,
    pub transparency: u8,
    pub tint: u32,
}

impl<'a> Painter<'a> {
    pub fn new(st: &'a PaintState<'a>) -> Painter<'a> {
        Painter {
            st,
            gal: Gal::new(),
            deps: 0,
            read: Cell::new(Lset::EMPTY),
            anys: Cell::new([Lset::EMPTY; 2]),
            physical: Cell::new(false),
            max_error: st.board.design.max_error,
            hole_plating_thickness: (0.020 * pcb_iu_per_mm()).round() as i32,
            locked_shadow_margin: ((0.1 * pcb_iu_per_mm()).round() as i32) * 4,
            class: ItemClass::Other,
            net_color: 0,
            transparency: 0,
            tint: 0,
        }
    }

    pub fn connected(&mut self, net: i32) {
        self.deps |= deps::NET_COLORS;
        self.net_color = self.st.net_color_index.get(&net).copied().unwrap_or(0);
    }

    pub fn take(&mut self) -> (Vec<Prim>, u8) {
        let deps = std::mem::take(&mut self.deps);
        (std::mem::take(&mut self.gal.out), deps)
    }

    pub fn on(&mut self, layer: i32, color_layer: i32, lod: f64) {
        self.gal.layer = layer;
        self.gal.paint = Paint { layer: color_layer, class: self.class, inactive: false, opaque: false, net_color: if takes_net_color(color_layer) { self.net_color } else { 0 }, transparency: self.transparency, tint: self.tint };
        self.gal.lod = lod;
        self.gal.fade = 0.0;
    }

    pub fn fade_text(&mut self, height: i32) {
        let height = f64::from(height.abs());
        if height > 0.0 {
            self.gal.fade = view_scale(super::kelvin::READABLE_TEXT_POINTS / height);
        }
    }

    pub fn set_fill(&mut self, fill: bool, stroke: bool) {
        self.gal.fill = fill;
        self.gal.stroke = stroke;
    }

    pub fn high_contrast(&self) -> bool {
        self.st.high_contrast != HighContrastMode::Normal
    }

    pub fn is_layer_visible(&self, layer: i32) -> bool {
        if is_pcb_layer(layer) {
            self.read.set(self.read.get().or(Lset::of(&[PcbLayerId(layer)])));
        }
        self.st.visibility.is_layer_visible(layer)
    }

    pub fn visible_among(&self, layers: Lset) -> Lset {
        self.read.set(self.read.get().or(layers));
        self.st.visibility.layers.and(self.st.board.enabled_layers).and(layers)
    }

    pub fn any_visible(&self, set: Lset) -> bool {
        let mut anys = self.anys.get();
        match anys.iter().position(|known| *known == set || *known == Lset::EMPTY) {
            Some(at) => {
                anys[at] = set;
                self.anys.set(anys);
            }
            None => self.read.set(self.read.get().or(set)),
        }
        self.st.visibility.layers.and(self.st.board.enabled_layers).and(set).any()
    }

    pub fn any_flash_visible(&self, candidates: Lset, flashes: impl Fn(PcbLayerId) -> bool) -> bool {
        let flashing: Vec<PcbLayerId> = candidates.seq().filter(|&l| flashes(l)).collect();
        self.any_visible(Lset::of(&flashing))
    }

    pub fn any_physical_visible(&self) -> bool {
        self.physical.set(true);
        self.st.visibility.layers.and(self.st.board.enabled_layers).seq().any(|l| is_physical_layer(l.0))
    }

    pub fn net_name(&self, net: i32) -> String {
        if let Some(name) = self.st.inputs.net_names.get(&net) {
            return name.clone();
        }
        usize::try_from(net).ok().and_then(|n| self.st.board.nets.get(n)).cloned().unwrap_or_default()
    }

    pub fn private_layer_hides(&self, footprint: Option<&Footprint>, layers: Lset, view_layer: i32) -> bool {
        let Some(fp) = footprint else { return false };
        if layers.count() > 1 {
            is_pcb_layer(view_layer) && fp.private_layers.contains(PcbLayerId(view_layer))
        } else if layers.count() == 1 {
            fp.private_layers.contains(layers.first())
        } else {
            false
        }
    }
}

pub use misc::{board_outline_loops, nest_loops, paint_item};
pub use text::{table_borders, text_polylines, textbox_polylines};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ItemId {
    Track(usize),
    Drawing(usize),
    Zone(usize),
    Point(usize),
    Footprint(usize),
    FpPad(usize, usize),
    FpDrawing(usize, usize),
    FpField(usize, usize),
    FpZone(usize, usize),
    FpPoint(usize, usize),
    BoardOutline,
}

pub fn board_items(board: &Board) -> Vec<ItemId> {
    board_item_iter(board).collect()
}

pub fn board_item_iter(board: &Board) -> impl Iterator<Item = ItemId> + '_ {
    let footprints = board.footprints.iter().enumerate().flat_map(|(f, fp)| {
        std::iter::once(ItemId::Footprint(f))
            .chain((0..fp.pads.len()).map(move |i| ItemId::FpPad(f, i)))
            .chain((0..fp.drawings.len()).map(move |i| ItemId::FpDrawing(f, i)))
            .chain((0..fp.fields.len()).map(move |i| ItemId::FpField(f, i)))
            .chain((0..fp.zones.len()).map(move |i| ItemId::FpZone(f, i)))
            .chain((0..fp.points.len()).map(move |i| ItemId::FpPoint(f, i)))
    });
    (0..board.tracks.len())
        .map(ItemId::Track)
        .chain((0..board.drawings.len()).map(ItemId::Drawing))
        .chain((0..board.zones.len()).map(ItemId::Zone))
        .chain((0..board.points.len()).map(ItemId::Point))
        .chain(footprints)
        .chain(std::iter::once(ItemId::BoardOutline))
}
