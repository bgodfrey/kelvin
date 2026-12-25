// Port of KiCad 10.0.8 pcbnew/pcb_io/pcad/pcad_pcb.cpp.

use std::collections::BTreeMap;

use crate::pcb::board::Board;
use crate::pcb::layer::*;

use super::common::*;
use super::footprint::{do_layer_contents_objects, find_module_pattern_def_name, PcadFootprint};
use super::items::*;
use super::nets::{convert_net_name, PcadNet};
use super::pad::PcadPad;
use super::xnode::XDoc;
use super::PcadError;

pub struct PcadPcb {
    pub components: Vec<Component>,
    pub netlist: Vec<PcadNet>,
    pub default_measurement_unit: String,
    pub layers_map: BTreeMap<i64, Layer>,
    pub board_outline: Vec<(f64, f64)>,
    layers_stackup: Vec<(String, i64)>,
}

fn default_layers() -> BTreeMap<i64, Layer> {
    let mut map = BTreeMap::new();
    let layers = [F_CU, B_CU, EDGE_CUTS, F_MASK, B_MASK, F_SILKS, B_SILKS, F_PASTE, B_PASTE, F_FAB, B_FAB];
    for (index, kicad_layer) in layers.into_iter().enumerate() {
        let layer_type = if index < 2 { PcadLayerType::Signal } else { PcadLayerType::NonSignal };
        map.insert(index as i64 + 1, Layer { kicad_layer, layer_type, net_name_ref: String::new(), has_content: false });
    }
    map
}

impl PcadPcb {
    pub fn new() -> PcadPcb {
        PcadPcb {
            components: Vec::new(),
            netlist: Vec::new(),
            default_measurement_unit: "mil".into(),
            layers_map: default_layers(),
            board_outline: Vec::new(),
            layers_stackup: Vec::new(),
        }
    }

    fn ctx<'a>(&'a self, doc: &'a XDoc) -> Ctx<'a> {
        Ctx { doc, cb: Callbacks { layers: &self.layers_map, nets: &self.netlist }, units: &self.default_measurement_unit }
    }

    fn find_layer(&self, name: &str) -> i32 {
        let Some(index) = self.layers_stackup.iter().position(|(stackup_name, _)| stackup_name == name) else { return -1 };
        match self.layers_stackup[index].1 {
            -1 => -1,
            1 => F_CU.0,
            2 => B_CU.0,
            _ => (index as i32 + 1) * 2,
        }
    }

    fn map_layer(&mut self, doc: &XDoc, node: usize) -> Result<(), PcadError> {
        let mut name = String::new();
        doc.attribute(node, &mut name);
        let name = name.to_uppercase();
        let named = [
            ("TOP ASSY", F_FAB),
            ("TOP SILK", F_SILKS),
            ("TOP PASTE", F_PASTE),
            ("TOP MASK", F_MASK),
            ("TOP", F_CU),
            ("BOTTOM", B_CU),
            ("BOT MASK", B_MASK),
            ("BOT PASTE", B_PASTE),
            ("BOT SILK", B_SILKS),
            ("BOT ASSY", B_FAB),
            ("BOARD", EDGE_CUTS),
        ];
        let kicad_layer = match named.iter().find(|(n, _)| *n == name) {
            Some((_, layer)) => *layer,
            None => match self.find_layer(&name) {
                -1 => UNDEFINED_LAYER,
                number => PcbLayerId(number),
            },
        };
        let mut num = 0;
        if let Some(layer_num) = doc.find(node, "layerNum") {
            to_long(&doc.content(layer_num), &mut num);
        }
        if num < 0 {
            return Err(PcadError(format!("layerNum = {num} is out of range")));
        }
        let mut layer = Layer {
            kicad_layer: if kicad_layer == UNDEFINED_LAYER { DWGS_USER } else { kicad_layer },
            layer_type: PcadLayerType::Signal,
            net_name_ref: String::new(),
            has_content: false,
        };
        if let Some(type_node) = doc.find(node, "layerType") {
            let layer_type = trim_left(&doc.content(type_node));
            for (text, kind) in [("NonSignal", PcadLayerType::NonSignal), ("Signal", PcadLayerType::Signal), ("Plane", PcadLayerType::Plane)] {
                if layer_type.eq_ignore_ascii_case(text) {
                    layer.layer_type = kind;
                }
            }
        }
        if let Some(existing) = self.layers_map.get_mut(&num) {
            if kicad_layer == UNDEFINED_LAYER {
                layer.kicad_layer = existing.kicad_layer;
            }
            *existing = layer;
        } else {
            self.layers_map.insert(num, layer);
        }
        if let Some(net) = doc.find(node, "netNameRef") {
            let entry = self.layers_map.entry(num).or_insert_with(|| Layer {
                kicad_layer: F_CU,
                layer_type: PcadLayerType::Signal,
                net_name_ref: String::new(),
                has_content: false,
            });
            doc.attribute(net, &mut entry.net_name_ref);
            entry.net_name_ref = convert_net_name(&trim(&entry.net_name_ref));
        }
        Ok(())
    }

    fn add_outline_point(&mut self, point: (f64, f64)) {
        if !self.board_outline.contains(&point) {
            self.board_outline.push(point);
        }
    }

    fn get_board_outline(&mut self, doc: &XDoc) -> Result<(), PcadError> {
        let Some(design) = doc.find(doc.root, "pcbDesign") else { return Ok(()) };
        let units = self.default_measurement_unit.clone();
        let position = |node: usize| {
            let (mut x, mut y) = (0, 0);
            set_position(&doc.content(node), &units, &mut x, &mut y, PCB);
            (x as f64, y as f64)
        };
        let mut pcad_layer = 0;
        let mut at = doc.children(design);
        while let Some(index) = at {
            if doc.name(index).eq_ignore_ascii_case("layerContents") {
                if let Some(layer) = doc.find(index, "layerNumRef") {
                    to_long(&doc.content(layer), &mut pcad_layer);
                }
                if self.ctx(doc).cb.kicad_layer(pcad_layer as i32)? == EDGE_CUTS {
                    let mut child = doc.children(index);
                    while let Some(item) = child {
                        if doc.name(item).eq_ignore_ascii_case("boardOutlineObj") && let Some(polygon) = doc.find(item, "enhancedPolygon") {
                            let mut point = doc.children(polygon);
                            while let Some(p) = point {
                                if doc.name(p).eq_ignore_ascii_case("polyPoint") {
                                    self.add_outline_point(position(p));
                                }
                                point = doc.next(p);
                            }
                        }
                        if doc.name(item).eq_ignore_ascii_case("line") {
                            let mut pt = doc.find(item, "pt");
                            if let Some(p) = pt {
                                self.add_outline_point(position(p));
                                pt = doc.next(p);
                            }
                            if let Some(p) = pt {
                                self.add_outline_point(position(p));
                            }
                        }
                        child = doc.next(item);
                    }
                    let outline = &mut self.board_outline;
                    if outline.len() > 3 {
                        let distance = |a: (f64, f64), b: (f64, f64)| ((a.0 - b.0) * (a.0 - b.0) + (a.1 - b.1) * (a.1 - b.1)).sqrt();
                        for i in 0..outline.len() - 1 {
                            let mut min_distance = distance(outline[i], outline[i + 1]);
                            let mut target = i + 1;
                            for j in i + 2..outline.len() {
                                let d = distance(outline[i], outline[j]);
                                if d < min_distance {
                                    min_distance = d;
                                    target = j;
                                }
                            }
                            outline.swap(i + 1, target);
                        }
                    }
                    break;
                }
            }
            at = doc.next(index);
        }
        Ok(())
    }

    fn extract_layer_stackup(&mut self, doc: &XDoc) -> Result<(), PcadError> {
        let Some(design) = doc.find(doc.root, "pcbDesign") else { return Ok(()) };
        let mut layer_name = String::new();
        if let Some(stackup) = doc.find(design, "layersStackup") {
            let mut at = doc.find(stackup, "layerStackupData");
            while let Some(index) = at {
                if doc.name(index) == "layerStackupData" && let Some(name) = doc.find(index, "layerStackupName") {
                    doc.attribute(name, &mut layer_name);
                    layer_name = layer_name.to_uppercase();
                    self.layers_stackup.push((layer_name.clone(), -1));
                }
                at = doc.next(index);
            }
        }
        let mut stackup_incomplete = false;
        let mut at = doc.find(design, "layerDef");
        while let Some(index) = at {
            if doc.name(index).eq_ignore_ascii_case("layerDef") && let Some(type_node) = doc.find(index, "layerType") {
                let mut num = -1;
                if let Some(layer_num) = doc.find(index, "layerNum") {
                    to_long(&doc.content(layer_num), &mut num);
                }
                let layer_type = trim_left(&doc.content(type_node));
                let is_signal_layer = layer_type.eq_ignore_ascii_case("Signal") || layer_type.eq_ignore_ascii_case("Plane");
                if num > 0 {
                    doc.attribute(index, &mut layer_name);
                    layer_name = layer_name.to_uppercase();
                    let found = self.layers_stackup.iter().position(|(name, _)| layer_name.to_lowercase() == name.to_lowercase());
                    match found {
                        Some(at) if is_signal_layer => self.layers_stackup[at].1 = num,
                        Some(at) => {
                            self.layers_stackup.remove(at);
                        }
                        None if is_signal_layer => {
                            stackup_incomplete = true;
                            self.layers_stackup.push((layer_name.clone(), num));
                        }
                        None => {}
                    }
                }
            }
            at = doc.next(index);
        }
        if stackup_incomplete {
            let key = |number: i64| if number == 2 { i64::MAX } else { number };
            crate::geom::stl_sort::sort_by(&mut self.layers_stackup, |a, b| key(a.1) < key(b.1));
        }
        if self.layers_stackup.len() > 32 {
            return Err(PcadError("KiCad only supports 32 signal layers.".into()));
        }
        Ok(())
    }

    fn set_text_property(&self, doc: &XDoc, pattern: usize, value: &mut TextValue, xml_name: &str) {
        let mut n = xml_name.to_string();
        let mut nnew = String::new();
        let mut t1 = pattern;
        let mut prop_value = String::new();
        if let Some(name_ref) = doc.find(pattern, "patternGraphicsNameRef") {
            let mut pn = String::new();
            doc.attribute(name_ref, &mut pn);
            let pn = trim(&pn);
            let mut at = doc.find(pattern, "patternGraphicsRef");
            while let Some(index) = at {
                if doc.name(index).eq_ignore_ascii_case("patternGraphicsRef") && let Some(graphics_name) = doc.find(index, "patternGraphicsNameRef") {
                    doc.attribute(graphics_name, &mut prop_value);
                    if prop_value == pn {
                        t1 = index;
                        nnew = n.clone();
                        n = format!("{n} {}", trim(&value.text));
                        break;
                    }
                }
                at = doc.next(index);
            }
        }
        let mut at = doc.find(t1, "attr");
        while let Some(index) = at {
            doc.attribute(index, &mut prop_value);
            prop_value = trim(&prop_value);
            if prop_value == n || prop_value == nnew {
                set_text_parameters(doc, index, value, &self.default_measurement_unit, PCB);
                return;
            }
            at = doc.next(index);
        }
    }

    fn do_pcb_components(&mut self, doc: &XDoc, node: usize) -> Result<(), PcadError> {
        let (mut cn, mut prop_value) = (String::new(), String::new());
        let mut at = doc.children(node);
        while let Some(child) = at {
            let ctx = self.ctx(doc);
            let tag = doc.name(child);
            if tag.eq_ignore_ascii_case("pattern") {
                if let Some(pattern_ref) = doc.find(child, "patternRef") {
                    doc.attribute(pattern_ref, &mut cn);
                }
                cn = validate_name(&cn);
                let mut fp = None;
                if let Some(library) = doc.find(doc.root, "library").filter(|_| !cn.is_empty()) {
                    if let Some(def) = find_module_pattern_def_name(&ctx, library, &cn) {
                        let mut footprint = PcadFootprint::new();
                        if let Some(name_ref) = doc.find(child, "patternGraphicsNameRef") {
                            doc.attribute(name_ref, &mut footprint.pat_graph_ref_name);
                        }
                        footprint.parse(&ctx, def)?;
                        fp = Some(footprint);
                    }
                }
                if let Some(mut fp) = fp {
                    fp.comp_ref = cn.clone();
                    if let Some(ref_des) = doc.find(child, "refDesRef") {
                        doc.attribute(ref_des, &mut fp.base.name.text);
                        self.set_text_property(doc, child, &mut fp.base.name, "RefDes");
                        self.set_text_property(doc, child, &mut fp.value, "Value");
                    }
                    if let Some(pt) = doc.find(child, "pt") {
                        ctx.position(pt, &mut fp.base.position_x, &mut fp.base.position_y);
                    }
                    if let Some(rotation) = doc.find(child, "rotation") {
                        fp.base.rotation = tenths_angle(&trim_left(&doc.content(rotation)));
                    }
                    if find_node_get_content(doc, child, "isFlipped").eq_ignore_ascii_case("True") {
                        fp.mirror = true;
                    }
                    let netlist = doc.top(node).and_then(|top| doc.find(top, "netlist"));
                    let mut inst = netlist.and_then(|netlist| doc.find(netlist, "compInst"));
                    while let Some(index) = inst {
                        doc.attribute(index, &mut prop_value);
                        if prop_value == fp.base.name.text {
                            if let Some(comp_value) = doc.find(index, "compValue") {
                                doc.attribute(comp_value, &mut fp.value.text);
                                fp.value.text = trim(&fp.value.text);
                            }
                            if let Some(comp_ref) = doc.find(index, "compRef") {
                                doc.attribute(comp_ref, &mut fp.comp_ref);
                                fp.comp_ref = trim(&fp.comp_ref);
                            }
                            break;
                        }
                        inst = doc.next(index);
                    }
                    let library = doc.find(doc.root, "library");
                    let comp_def = library.and_then(|library| self.find_comp_def_name(doc, library, &fp.comp_ref));
                    if let Some(pin_map) = comp_def.and_then(|def| find_pin_map(doc, def)) {
                        fp.map_pins(&ctx, pin_map, &mut prop_value);
                    }
                    self.components.push(Component::Footprint(Box::new(fp)));
                }
            } else if tag.eq_ignore_ascii_case("pad") {
                let pad = PcadPad::parse_pad(&ctx, child)?;
                self.components.push(Component::Pad(pad));
            } else if tag.eq_ignore_ascii_case("via") {
                let via = PcadPad::parse_via(&ctx, child)?;
                self.components.push(Component::Pad(via));
            } else if tag.eq_ignore_ascii_case("polyKeepOut") {
                let mut keepout = PcadPolygon::new(PolygonKind::Keepout, &ctx.cb, 0)?;
                if keepout.parse(&ctx, child, PolygonKind::Keepout) {
                    self.components.push(Component::Polygon(keepout));
                }
            }
            at = doc.next(child);
        }
        Ok(())
    }

    fn find_comp_def_name(&self, doc: &XDoc, library: usize, name: &str) -> Option<usize> {
        let mut prop_value = String::new();
        let mut at = doc.find(library, "compDef");
        while let Some(index) = at {
            if doc.name(index).eq_ignore_ascii_case("compDef") {
                doc.attribute(index, &mut prop_value);
                if prop_value == name {
                    return Some(index);
                }
            }
            at = doc.next(index);
        }
        None
    }

    fn connect_pin_to_net(&mut self, comp_ref: &str, pin_ref: &str, net_name: &str) {
        for component in &mut self.components {
            let Component::Footprint(fp) = component else { continue };
            if fp.base.name.text != comp_ref {
                continue;
            }
            for item in &mut fp.items {
                if let Component::Pad(pad) = item && !pad.is_via() && pad.base.name.text == pin_ref {
                    pad.base.net = net_name.to_string();
                }
            }
        }
    }

    fn process_layer_contents_objects(&mut self, doc: &XDoc, node: usize) -> Result<(), PcadError> {
        let mut num = 0;
        if let Some(layer) = doc.find(node, "layerNumRef") {
            to_long(&doc.content(layer), &mut num);
        }
        if num <= 0 {
            return Ok(());
        }
        let mut components = std::mem::take(&mut self.components);
        let outline = self.board_outline.clone();
        let result = do_layer_contents_objects(&self.ctx(doc), node, None, &mut components, &outline);
        self.components = components;
        result?;
        self.layers_map
            .entry(num)
            .or_insert_with(|| Layer { kicad_layer: F_CU, layer_type: PcadLayerType::Signal, net_name_ref: String::new(), has_content: false })
            .has_content = true;
        Ok(())
    }

    fn create_polygons_for_empty_power_planes(&mut self) -> Result<(), PcadError> {
        let empty: Vec<(i64, String)> = self
            .layers_map
            .iter()
            .filter(|(_, layer)| layer.layer_type == PcadLayerType::Plane && !layer.has_content)
            .map(|(number, layer)| (*number, layer.net_name_ref.clone()))
            .collect();
        for (number, net) in empty {
            let cb = Callbacks { layers: &self.layers_map, nets: &self.netlist };
            let mut plane = PcadPolygon::new(PolygonKind::Polygon, &cb, number as i32)?;
            plane.assign_net(&cb, &net);
            plane.set_outline(&self.board_outline);
            self.components.push(Component::Polygon(plane));
        }
        Ok(())
    }

    pub fn parse_board(&mut self, doc: &XDoc, board: &Board) -> Result<(), PcadError> {
        if let Some(units) = doc.find(doc.root, "asciiHeader").and_then(|header| doc.find(header, "fileUnits")) {
            self.default_measurement_unit = trim(&doc.content(units).to_lowercase());
        }
        self.extract_layer_stackup(doc)?;
        if let Some(design) = doc.find(doc.root, "pcbDesign") {
            let mut at = doc.find(design, "layerDef");
            while let Some(index) = at {
                if doc.name(index).eq_ignore_ascii_case("layerDef") {
                    self.map_layer(doc, index)?;
                }
                at = doc.next(index);
            }
        }
        self.get_board_outline(doc)?;
        if let Some(netlist) = doc.find(doc.root, "netlist") {
            let mut at = doc.find(netlist, "net");
            let mut net_code = 1;
            while let Some(index) = at {
                self.netlist.push(PcadNet::parse(doc, index, net_code));
                net_code += 1;
                at = doc.next(index);
            }
        }
        let Some(design) = doc.find(doc.root, "pcbDesign") else {
            return self.parse_library(doc);
        };
        let mut at = doc.children(design);
        while let Some(index) = at {
            if doc.name(index).eq_ignore_ascii_case("multiLayer") {
                self.do_pcb_components(doc, index)?;
            }
            if doc.name(index).eq_ignore_ascii_case("layerContents") {
                self.process_layer_contents_objects(doc, index)?;
            }
            at = doc.next(index);
        }
        self.create_polygons_for_empty_power_planes()?;
        let connections: Vec<(String, String, String)> = self
            .netlist
            .iter()
            .flat_map(|net| net.net_nodes.iter().map(move |node| (trim(&node.comp_ref), trim(&node.pin_ref), net.name.clone())))
            .collect();
        for (comp_ref, pin_ref, net_name) in connections {
            self.connect_pin_to_net(&comp_ref, &pin_ref, &net_name);
        }
        for component in &mut self.components {
            if component.base().obj_type == 'M' {
                component.flip(board);
            }
        }
        let mut size_x = 10_000_000;
        let mut size_y = 0;
        for component in &self.components {
            let base = component.base();
            if base.position_y < size_y {
                size_y = base.position_y;
            }
            if base.position_x < size_x && base.position_x > 0 {
                size_x = base.position_x;
            }
        }
        size_y -= 10_000;
        size_x -= 10_000;
        for component in &mut self.components {
            component.set_pos_offset(-size_x, -size_y);
        }
        Ok(())
    }

    fn parse_library(&mut self, doc: &XDoc) -> Result<(), PcadError> {
        let Some(library) = doc.find(doc.root, "library") else { return Ok(()) };
        let mut at = doc.find(library, "compDef");
        while let Some(index) = at {
            if doc.name(index).eq_ignore_ascii_case("compDef") {
                let mut footprint = PcadFootprint::new();
                footprint.parse(&self.ctx(doc), index)?;
                self.components.push(Component::Footprint(Box::new(footprint)));
            }
            at = doc.next(index);
        }
        Ok(())
    }

    pub fn add_to_board(&mut self, board: &mut Board) {
        board.set_copper_layer_count(self.layers_stackup.len() as i32);
        for net in &self.netlist {
            board.nets.push(net.name.clone());
        }
        for component in &mut self.components {
            component.add_to_board(board, None);
        }
    }
}
