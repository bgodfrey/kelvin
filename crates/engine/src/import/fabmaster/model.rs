// Port of KiCad 10.0.8 pcbnew/pcb_io/fabmaster/import_fabmaster.h.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::geom::shape_arc::ShapeArc;
use crate::geom::V2;
use crate::import::common::wx_log::WxLog;
use crate::pcb::padstack::PadShape;
use crate::pcb::text::HAlign;

pub type Bytes = Vec<u8>;

pub type SingleRow = Vec<Bytes>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionType {
    UnknownExtract,
    ExtractPadstacks,
    ExtractPadShapes,
    ExtractFullLayers,
    ExtractVias,
    FabmasterExtractPins,
    ExtractPins,
    ExtractTraces,
    ExtractGraphics,
    ExtractBasicLayers,
    ExtractNets,
    ExtractRefdes,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FmPadLayer {
    pub shape: PadShape,
    pub custom_name: Bytes,
    pub is_octogon: bool,
    pub width: i32,
    pub height: i32,
    pub x_offset: i32,
    pub y_offset: i32,
}

impl Default for FmPadLayer {
    fn default() -> FmPadLayer {
        FmPadLayer { shape: PadShape::Circle, custom_name: Bytes::new(), is_octogon: false, width: 0, height: 0, x_offset: 0, y_offset: 0 }
    }
}

#[derive(Debug, Clone)]
pub struct FmPad {
    pub name: Bytes,
    pub shape: PadShape,
    pub custom_name: Bytes,
    pub top: bool,
    pub bottom: bool,
    pub drill: bool,
    pub plated: bool,
    pub drill_size_x: i32,
    pub drill_size_y: i32,
    pub width: i32,
    pub height: i32,
    pub x_offset: i32,
    pub y_offset: i32,
    pub copper_layers: BTreeSet<Bytes>,
    pub layer_shapes: BTreeMap<Bytes, FmPadLayer>,
}

impl FmPad {
    pub fn new(name: Bytes) -> FmPad {
        FmPad {
            name,
            shape: PadShape::Circle,
            custom_name: Bytes::new(),
            top: false,
            bottom: false,
            drill: false,
            plated: false,
            drill_size_x: 0,
            drill_size_y: 0,
            width: 0,
            height: 0,
            x_offset: 0,
            y_offset: 0,
            copper_layers: BTreeSet::new(),
            layer_shapes: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct GraphicArc {
    pub end_x: i32,
    pub end_y: i32,
    pub center_x: i32,
    pub center_y: i32,
    pub radius: i32,
    pub result: ShapeArc,
}

#[derive(Debug, Clone)]
pub struct GraphicText {
    pub rotation: f64,
    pub mirror: bool,
    pub orient: HAlign,
    pub height: i32,
    pub thickness: i32,
    pub ital: bool,
    pub text: Bytes,
}

#[derive(Debug, Clone)]
pub enum GraphicShape {
    Line { end_x: i32, end_y: i32 },
    Text(GraphicText),
    Rectangle { end_x: i32, end_y: i32, fill: bool },
    Arc(GraphicArc),
    Circle(GraphicArc),
    Oblong { oblong_x: bool, size_x: i32, size_y: i32 },
    Cross { size_x: i32, size_y: i32 },
    Polygon { pts: Vec<V2> },
}

#[derive(Debug, Clone)]
pub struct GraphicItem {
    pub start_x: i32,
    pub start_y: i32,
    pub width: i32,
    pub layer: Bytes,
    pub refdes: Bytes,
    pub seq: i32,
    pub subseq: i32,
    pub shape: GraphicShape,
}

impl GraphicItem {
    pub fn new(shape: GraphicShape) -> GraphicItem {
        GraphicItem { start_x: 0, start_y: 0, width: 0, layer: Bytes::new(), refdes: Bytes::new(), seq: 0, subseq: 0, shape }
    }

    pub fn seq_key(&self) -> (Bytes, Bytes, i32) {
        (self.refdes.clone(), self.layer.clone(), self.seq)
    }

    pub fn shape_number(&self) -> i32 {
        match self.shape {
            GraphicShape::Line { .. } => 0,
            GraphicShape::Text(_) => 1,
            GraphicShape::Rectangle { .. } => 2,
            GraphicShape::Arc(_) => 3,
            GraphicShape::Circle(_) => 4,
            GraphicShape::Oblong { .. } => 5,
            GraphicShape::Cross { .. } => 6,
            GraphicShape::Polygon { .. } => 7,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct GraphicElement(pub BTreeMap<(Bytes, Bytes, i32), GraphicItem>);

impl GraphicElement {
    pub fn insert(&mut self, item: GraphicItem) -> bool {
        match self.0.entry(item.seq_key()) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(item);
                true
            }
            std::collections::btree_map::Entry::Occupied(_) => false,
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &GraphicItem> {
        self.0.values()
    }

    pub fn first(&self) -> Option<&GraphicItem> {
        self.0.values().next()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }
}

#[derive(Debug, Clone, Default)]
pub struct FabmasterLayer {
    pub id: i32,
    pub name: Bytes,
    pub conductive: bool,
    pub layerid: i32,
}

#[derive(Debug, Clone, Default)]
pub struct FabmasterPadShape {
    pub elements: BTreeMap<i32, GraphicElement>,
}

pub struct GraphicData<'a> {
    pub name: &'a [u8],
    pub data: [&'a [u8]; 9],
}

#[derive(Debug, Clone)]
pub struct GeomGraphic {
    pub subclass: Bytes,
    pub id: i32,
    pub elements: GraphicElement,
}

#[derive(Debug, Clone)]
pub struct FmVia {
    pub x: i32,
    pub y: i32,
    pub padstack: Bytes,
    pub net: Bytes,
}

#[derive(Debug, Clone)]
pub struct Trace {
    pub lclass: Bytes,
    pub layer: Bytes,
    pub netname: Bytes,
    pub segment: GraphicElement,
}

#[derive(Debug, Clone)]
pub struct Component {
    pub refdes: Bytes,
    pub name: Bytes,
    pub mirror: bool,
    pub rotate: f64,
    pub x: i32,
    pub y: i32,
    pub value: Bytes,
}

#[derive(Debug, Clone)]
pub struct Pin {
    pub name: Bytes,
    pub mirror: bool,
    pub pin_number: Bytes,
    pub pin_x: i32,
    pub pin_y: i32,
    pub padstack: Bytes,
    pub refdes: Bytes,
    pub rotation: f64,
}

pub struct Fabmaster {
    pub filename: String,
    pub rows: Vec<SingleRow>,
    pub pads: HashMap<Bytes, FmPad>,
    pub pin_nets: BTreeMap<(Bytes, Bytes), Bytes>,
    pub netnames: BTreeSet<Bytes>,
    pub layers: BTreeMap<Bytes, FabmasterLayer>,
    pub pad_shapes: HashMap<Bytes, FabmasterPadShape>,
    pub board_graphics: Vec<GeomGraphic>,
    pub comp_graphics: BTreeMap<Bytes, BTreeMap<i32, GeomGraphic>>,
    pub vias: Vec<FmVia>,
    pub traces: BTreeMap<i32, Trace>,
    pub zones: BTreeMap<i32, Trace>,
    pub refdes: BTreeMap<i32, Trace>,
    pub components: BTreeMap<Bytes, Vec<Component>>,
    pub pins: BTreeMap<Bytes, BTreeMap<Bytes, Pin>>,
    pub log: WxLog,
}

impl Fabmaster {
    pub fn new() -> Fabmaster {
        Fabmaster {
            filename: String::new(),
            rows: Vec::new(),
            pads: HashMap::new(),
            pin_nets: BTreeMap::new(),
            netnames: BTreeSet::new(),
            layers: BTreeMap::new(),
            pad_shapes: HashMap::new(),
            board_graphics: Vec::new(),
            comp_graphics: BTreeMap::new(),
            vias: Vec::new(),
            traces: BTreeMap::new(),
            zones: BTreeMap::new(),
            refdes: BTreeMap::new(),
            components: BTreeMap::new(),
            pins: BTreeMap::new(),
            log: WxLog::default(),
        }
    }
}

pub fn wx(bytes: &[u8]) -> String {
    std::str::from_utf8(bytes).map(str::to_string).unwrap_or_default()
}

pub fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    needle.is_empty() || haystack.windows(needle.len()).any(|window| window == needle)
}
