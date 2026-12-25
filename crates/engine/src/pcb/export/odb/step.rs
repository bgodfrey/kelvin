// Port of KiCad 10.0.8 pcbnew/pcb_io/odbpp/odb_entity.cpp (ODB_STEP_ENTITY).

use std::collections::BTreeMap;

use crate::pcb::board_outline::board_polygon_outlines;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::padstack::PadShape;
use crate::pcb::shape::FillType;
use crate::pcb::track::BoardTrack;
use crate::pcb::trigo::ANGLE_360;

use super::super::DateTime;
use super::component::{ComponentsManager, Toeprint};
use super::eda::SubnetKind;
use super::features::FeaturesManager;
use super::layer::LayerEntity;
use super::netlist::write_netlist;
use super::util::{gen_legal_entity_name, TextWriter};
use super::{Item, Odb, OdbTree};

impl Odb<'_> {
    pub(super) fn make_layer_entity(&mut self) -> BTreeMap<String, LayerEntity> {
        let board = self.board;
        let layers = board.enabled_layers;
        let mut elements: BTreeMap<PcbLayerId, BTreeMap<i32, Vec<Item>>> = BTreeMap::new();
        let mut push = |layer: PcbLayerId, net: i32, item: Item| elements.entry(layer).or_default().entry(net.max(0)).or_default().push(item);
        for (index, track) in board.tracks.iter().enumerate() {
            match track {
                BoardTrack::Via(via) => {
                    for layer in layers.seq() {
                        if self.via_flash(index, layer) {
                            push(layer, via.net, Item::Track(index));
                        }
                    }
                }
                BoardTrack::Track(track) => push(track.layer, track.net, Item::Track(index)),
            }
        }
        for (index, zone) in board.zones.iter().enumerate() {
            for layer in zone.layers.seq() {
                push(layer, zone.net, Item::Zone(index));
            }
        }
        for (index, drawing) in board.drawings.iter().enumerate() {
            let net = match drawing {
                Drawing::Shape(shape) => shape.net,
                _ => 0,
            };
            for layer in drawing.layer_set().seq() {
                push(layer, net, Item::Drawing(index));
            }
        }
        for (fi, fp) in board.footprints.iter().enumerate() {
            for (index, field) in fp.fields.iter().enumerate() {
                push(field.text.layer, 0, Item::Field(fi, index));
            }
            for (index, drawing) in fp.drawings.iter().enumerate() {
                for layer in drawing.layer_set().seq() {
                    push(layer, 0, Item::FootprintDrawing(fi, index));
                }
            }
            for (pi, pad) in fp.pads.iter().enumerate() {
                let mut margin = crate::geom::V2::ZERO;
                for layer in pad.padstack.layer_set.seq() {
                    let on_copper = layer.is_copper();
                    if layer == F_MASK || layer == B_MASK {
                        let expansion = pad.solder_mask_expansion(board, Some(fp), F_CU);
                        margin = crate::geom::V2::new(expansion, expansion);
                    }
                    if layer == F_PASTE || layer == B_PASTE {
                        margin = pad.solder_paste_margin(board, Some(fp), F_CU);
                    }
                    let plot_size = pad.size(F_CU) + margin * 2;
                    if on_copper && (!pad.is_on_copper_layer() || !self.pad_flash(fi, pi, layer)) {
                        continue;
                    }
                    if pad.shape(F_CU) != PadShape::Custom && (plot_size.x <= 0 || plot_size.y <= 0) {
                        continue;
                    }
                    push(layer, pad.net, Item::Pad(fi, pi));
                }
            }
        }
        let mut entities = BTreeMap::new();
        for (layer, name) in &self.layer_name_list {
            let items = elements.entry(*layer).or_default().clone();
            if !entities.contains_key(name) {
                entities.insert(name.clone(), self.new_layer_entity(items, *layer, name));
            }
        }
        entities
    }

    pub(super) fn init_eda_data(&mut self, layers: &mut BTreeMap<String, LayerEntity>) {
        let board = self.board;
        self.eda.add_packages(board);
        for &code in &self.net_order {
            self.eda.add_net(code, &board.nets[code as usize]);
        }
        for (fi, fp) in board.footprints.iter().enumerate() {
            let comp_name = gen_legal_entity_name(if fp.is_flipped() { "COMP_+_BOT" } else { "COMP_+_TOP" });
            let Some(entity) = layers.get_mut(&comp_name) else { return };
            if fp.pads.is_empty() {
                continue;
            }
            let package = self.eda.package_of(fi);
            let components = entity.components.get_or_insert_with(ComponentsManager::default);
            let comp = components.add_component(board, fp, package, &self.variant);
            for (pi, pad) in fp.pads.iter().enumerate() {
                let code = pad.net.max(0);
                let kind = SubnetKind::Toeprint { bottom: fp.is_flipped(), comp_num: comp.index, toep_num: comp.toeprints.len() };
                let subnet = self.eda.add_subnet(code, kind);
                self.pad_subnets.entry((fi, pi)).or_insert(subnet);
                let pin = &self.eda.package_of(fi).pins[pi];
                comp.toeprints.push(Toeprint {
                    pin_num: pin.index,
                    center: pad.pos,
                    rot: (ANGLE_360 - pad.padstack.orientation).normalized().degrees(),
                    mirror: if fp.is_flipped() { "M" } else { "N" },
                    net_num: self.eda.net_index(code),
                    subnet_num: self.eda.subnet_index(subnet),
                    toeprint_name: pin.name.clone(),
                });
            }
        }
        for (index, track) in board.tracks.iter().enumerate() {
            let (net, kind) = match track {
                BoardTrack::Via(via) => (via.net, SubnetKind::Via),
                BoardTrack::Track(track) => (track.net, SubnetKind::Trace),
            };
            let subnet = self.eda.add_subnet(net.max(0), kind);
            self.track_subnets.entry(index).or_insert(subnet);
        }
        for (index, zone) in board.zones.iter().enumerate() {
            for layer in zone.layers.seq() {
                let subnet = self.eda.add_subnet(zone.net.max(0), SubnetKind::Plane);
                self.plane_subnets.entry((layer, index)).or_insert(subnet);
            }
        }
    }

    pub(super) fn generate_step_files(&mut self, tree: &mut OdbTree, layers: &mut BTreeMap<String, LayerEntity>, now: &DateTime) {
        tree.directory("steps/pcb/layers");
        for (name, entity) in layers.iter_mut() {
            let dir = format!("steps/pcb/layers/{name}");
            tree.directory(&dir);
            tree.file(format!("{dir}/attrlist"), self.gen_attr_list(name, entity));
            tree.file(format!("{dir}/features"), std::mem::take(&mut entity.features_text));
            if let Some(components) = &entity.components {
                tree.file(format!("{dir}/components"), components.write(&self.units));
            }
            if let Some(tools) = &entity.tools {
                tree.file(format!("{dir}/tools"), tools.generate_file());
            }
        }
        tree.directory("steps/pcb/eda");
        let mut data = String::new();
        self.eda.write(&mut data, &self.units, now);
        tree.file("steps/pcb/eda/data".into(), data);
        tree.directory("steps/pcb/netlists/cadnet");
        tree.file("steps/pcb/netlists/cadnet/netlist".into(), write_netlist(self.board, &self.units));
        let mut profile = FeaturesManager::new(self.units, "");
        let (_, outline) = board_polygon_outlines(self.board, true);
        profile.add_contour(&outline, 0, FillType::FilledShape);
        tree.file("steps/pcb/profile".into(), profile.generate_profile_features());
        let mut header = String::new();
        let mut writer = TextWriter::new(&mut header);
        for (key, value) in [
            ("UNITS", self.units.units_str),
            ("X_DATUM", "0"),
            ("Y_DATUM", "0"),
            ("RIGHT_ACTIVE", "0"),
            ("X_ORIGIN", "0"),
            ("Y_ORIGIN", "0"),
            ("LEFT_ACTIVE", "0"),
            ("TOP_ACTIVE", "0"),
            ("BOTTOM_ACTIVE", "0"),
            ("AFFECTING_BOM", ""),
            ("AFFECTING_BOM_CHANGED", "0"),
        ] {
            writer.write_equation_line(key, value);
        }
        tree.file("steps/pcb/stephdr".into(), header);
    }
}
