// Port of KiCad 10.0.8 pcbnew/pcb_io/allegro/allegro_builder.cpp: tryBuildZoneShape, buildZone, getShapeRelatedBlocks,
// createZones, createTables, applyZoneFills and enablePadTeardrops, and of pcbnew/zone_utils.cpp: MergeZonesWithSameOutline.

use std::collections::{BTreeSet, HashMap};

use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::import::altium::pcb::file_poly_set;
use crate::import::easyeda::common::set_poly_shape;
use crate::kiid::Kiid;
use crate::pcb::drc::geometry::zone_outline_poly_set;
use crate::pcb::group::Group;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::shape::{FillType, LineStyle, Shape, ShapeType, Stroke};
use crate::pcb::shape_geom::geom_chain;
use crate::pcb::track::BoardTrack;
use crate::pcb::zone::{HatchStyle, IslandRemovalMode, TeardropType, Zone, ZoneConnection, ZoneFill, ZoneFillMode};

use super::block_types::{Block, Data};
use super::builder::{data_as, Builder};
use super::layers::layer_is_zone;
use super::structs::{layer_class, LayerInfo};

pub struct FillInfo {
    pub zone: usize,
    pub layer: PcbLayerId,
    pub combined_fill: ShapePolySet,
}

fn layer_of(block: &Block) -> LayerInfo {
    super::layers::try_layer_from_block(block).expect("a zone block carries a layer")
}

fn set_filled_polys_list(zone: &mut Zone, layer: PcbLayerId, fill: &ShapePolySet) {
    let outlines = file_poly_set(fill).into_iter().flatten().collect();
    zone.fills.insert(layer, ZoneFill { outlines, islands: BTreeSet::new() });
}

fn zone_outline_set(zone: &Zone) -> ShapePolySet {
    zone_outline_poly_set(zone)
}

fn rule_areas_have_same_props(a: &Zone, b: &Zone) -> bool {
    a.do_not_allow_zone_fills == b.do_not_allow_zone_fills
        && a.do_not_allow_footprints == b.do_not_allow_footprints
        && a.do_not_allow_tracks == b.do_not_allow_tracks
        && a.do_not_allow_vias == b.do_not_allow_vias
        && a.do_not_allow_pads == b.do_not_allow_pads
}

fn polygons_are_mergeable(a: &[ShapeLineChain], b: &[ShapeLineChain]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).all(|(chain_a, chain_b)| {
        chain_a.point_count() == chain_b.point_count() && chain_a.bbox(0) == chain_b.bbox(0) && chain_a.compare_geometry(chain_b, false, 0)
    })
}

fn zones_are_mergeable(a: &Zone, b: &Zone) -> bool {
    if a.is_rule_area != b.is_rule_area {
        return false;
    }
    if a.is_rule_area {
        if !rule_areas_have_same_props(a, b) {
            return false;
        }
    } else if a.net != b.net {
        return false;
    }
    if a.outline.is_empty() != b.outline.is_empty() {
        return false;
    }
    if a.outline.is_empty() {
        return true;
    }
    let chains_a: Vec<ShapeLineChain> = a.outline.iter().map(geom_chain).collect();
    let chains_b: Vec<ShapeLineChain> = b.outline.iter().map(geom_chain).collect();
    polygons_are_mergeable(&chains_a, &chains_b)
}

pub fn merge_zones_with_same_outline(mut zones: Vec<Zone>) -> Vec<Zone> {
    let mut merged = vec![false; zones.len()];
    let mut deduplicated = Vec::new();
    for i in 0..zones.len() {
        if merged[i] {
            continue;
        }
        let mut layers = zones[i].layers;
        let mut merged_fills: HashMap<PcbLayerId, ZoneFill> = HashMap::new();
        for j in i + 1..zones.len() {
            if merged[j] {
                continue;
            }
            if zones_are_mergeable(&zones[i], &zones[j]) {
                for layer in zones[j].layers.seq() {
                    if let Some(fill) = zones[j].fills.get(&layer) {
                        merged_fills.insert(layer, fill.clone());
                    }
                }
                layers = layers.or(zones[j].layers);
                merged[j] = true;
            }
        }
        if layers != zones[i].layers {
            for layer in zones[i].layers.seq() {
                if let Some(fill) = zones[i].fills.get(&layer) {
                    merged_fills.insert(layer, fill.clone());
                }
            }
            zones[i].set_layer_set(layers);
            for (layer, fill) in merged_fills {
                zones[i].fills.insert(layer, fill);
            }
            zones[i].is_filled = true;
        }
        deduplicated.push(std::mem::replace(&mut zones[i], Zone::new()));
    }
    deduplicated
}

impl<'a> Builder<'a> {
    fn try_build_zone_shape(&mut self, block: &Block) -> ShapePolySet {
        match &block.data {
            Data::Rect0E(_) | Data::Rect24(_) => {
                let mut chain = self.build_outline(block);
                chain.set_closed(true);
                ShapePolySet::from_outline(&chain)
            }
            Data::Graphic(graphic) => {
                let mut chain = self.build_segment_chain(graphic.segment_ptr);
                chain.set_closed(true);
                ShapePolySet::from_outline(&chain)
            }
            Data::Shape(shape) => self.shape_to_poly_set(shape),
            _ => ShapePolySet::new(),
        }
    }

    pub fn build_zone(&mut self, block: &Block, related: &[Option<&'a Block>]) -> Option<(Zone, Option<(PcbLayerId, ShapePolySet)>)> {
        let layer_info = layer_of(block);
        let is_copper_zone = layer_info.class == layer_class::ETCH || layer_info.class == layer_class::BOUNDARY;
        let layer = if is_copper_zone {
            if layer_info.class == layer_class::BOUNDARY {
                self.get_layer(LayerInfo { class: layer_class::ETCH, subclass: layer_info.subclass })
            } else {
                self.get_layer(layer_info)
            }
        } else {
            F_CU
        };
        if is_copper_zone && layer == UNDEFINED_LAYER {
            return None;
        }
        let zone_shape = self.try_build_zone_shape(block);
        if zone_shape.outline_count() != 1 {
            return None;
        }

        let mut zone = Zone::new();
        zone.hatch_style = HatchStyle::NoHatch;
        if is_copper_zone {
            zone.set_layer_set(Lset::of(&[layer]));
            zone.fill_mode = ZoneFillMode::Polygons;
        } else {
            let layer_set = self.layers.rule_area_layers(self.board, layer_info);
            let route_keepout = layer_info.class == layer_class::ROUTE_KEEPOUT;
            let via_keepout = layer_info.class == layer_class::VIA_KEEPOUT;
            let package_keepout = layer_info.class == layer_class::PACKAGE_KEEPOUT;
            let route_keepin = layer_info.class == layer_class::ROUTE_KEEPIN;
            let package_keepin = layer_info.class == layer_class::PACKAGE_KEEPIN;
            zone.is_rule_area = true;
            zone.set_layer_set(layer_set);
            zone.do_not_allow_tracks = route_keepout;
            zone.do_not_allow_vias = via_keepout;
            zone.do_not_allow_zone_fills = route_keepout || via_keepout;
            zone.do_not_allow_pads = false;
            zone.do_not_allow_footprints = package_keepout;
            if route_keepin {
                zone.name = "Route Keepin".to_string();
            } else if package_keepin {
                zone.name = "Package Keepin".to_string();
            }
        }

        let mut net_code = 0;
        let mut combined_fill = ShapePolySet::new();
        for related_block in related.iter().flatten() {
            match related_block.block_type {
                0x1B => match self.net_cache.get(&related_block.key) {
                    Some(&code) => net_code = code,
                    None => self.warn(&format!(
                        "Could not find net key {:#010x} in cache for BOUNDARY {:#010x}",
                        related_block.key, block.key
                    )),
                },
                0x28 => {
                    let shape_data = data_as!(related_block, Shape);
                    let fill_poly_set = self.shape_to_poly_set(shape_data);
                    combined_fill.append_set(&fill_poly_set);
                    self.used_zone_fill_shapes.insert(related_block.key);
                }
                _ => {}
            }
        }
        zone.net = if zone.is_on_copper_layer() { net_code } else { 0 };
        for chain in zone_shape.cpolygons().first().into_iter().flatten() {
            zone.outline.push(crate::import::common::chain::line_chain(chain));
        }

        let mut queued = None;
        if is_copper_zone && !combined_fill.is_empty() {
            zone.is_filled = true;
            if !zone.is_rule_area {
                queued = Some((layer, combined_fill));
            }
        }
        Some((zone, queued))
    }

    fn get_shape_related_blocks(&mut self, shape: &super::block_types::Shape28) -> Vec<Option<&'a Block>> {
        let mut related = Vec::new();
        let table_key = shape.table_ptr();
        if table_key == 0 {
            return related;
        }
        let Some(table_block) = self.expect_block(table_key, 0x2C) else { return related };
        let table = data_as!(table_block, Table);
        let Some(array_block) = self.expect_block(table.ptr1, 0x37) else { return related };
        let array = data_as!(array_block, PtrArray);
        if array.count == 0 {
            return related;
        }
        let count = array.count.min(array.capacity).min(100) as usize;
        for index in 0..count {
            related.push(array.ptrs.get(index).and_then(|key| self.db.object_by_key(*key)));
        }
        related
    }

    pub fn create_zones(&mut self) {
        let header = &self.db.header;
        let (shapes_list, keepout_list) = (header.ll_shapes, header.ll_0x24_0x28);
        let mut new_zones: Vec<Zone> = Vec::new();
        let mut queue: Vec<FillInfo> = Vec::new();

        for block in self.walk(shapes_list.head, shapes_list.tail) {
            let related: Vec<Option<&Block>> = match &block.data {
                Data::Rect0E(rect) if layer_is_zone(rect.layer) => Vec::new(),
                Data::Rect24(rect) if layer_is_zone(rect.layer) => Vec::new(),
                Data::Shape(shape) if layer_is_zone(shape.layer) => self.get_shape_related_blocks(shape),
                _ => continue,
            };
            if let Some((zone, fill)) = self.build_zone(block, &related) {
                new_zones.push(zone);
                if let Some((layer, combined_fill)) = fill {
                    queue.push(FillInfo { zone: new_zones.len() - 1, layer, combined_fill });
                }
            }
        }
        for block in self.walk(keepout_list.head, keepout_list.tail) {
            match &block.data {
                Data::Rect24(rect) if layer_is_zone(rect.layer) => {}
                Data::Shape(shape) if layer_is_zone(shape.layer) => {}
                _ => continue,
            }
            if let Some((zone, fill)) = self.build_zone(block, &[]) {
                new_zones.push(zone);
                if let Some((layer, combined_fill)) = fill {
                    queue.push(FillInfo { zone: new_zones.len() - 1, layer, combined_fill });
                }
            }
        }

        for mut info in queue {
            let zone = &mut new_zones[info.zone];
            let mut final_fill = zone_outline_set(zone);
            final_fill.clear_arcs();
            info.combined_fill.clear_arcs();
            final_fill.boolean_intersection(&info.combined_fill);
            final_fill.fracture(true);
            set_filled_polys_list(zone, info.layer, &final_fill);
        }

        let merged = merge_zones_with_same_outline(new_zones);
        self.board.zones.extend(merged.into_iter().map(Into::into));
    }

    pub fn create_tables(&mut self) {
        let list = self.db.header.ll_0x2c;
        for block in self.walk(list.head, list.tail) {
            let Data::Table(table) = &block.data else { continue };
            if block.block_type != 0x2C || table.sub_type != 0x110 {
                continue;
            }
            let table_name = self.db.string(table.string_ptr);
            let mut new_items: Vec<Drawing> = Vec::new();
            for key_table in self.walk(table.ptr1, block.key) {
                if let Data::PtrArray(array) = &key_table.data {
                    let count = (array.count as usize).min(array.ptrs.len());
                    for &pointer_key in &array.ptrs[..count] {
                        if pointer_key == 0 {
                            continue;
                        }
                        let Some(entry_block) = self.db.object_by_key(pointer_key) else { continue };
                        if let Ok(items) = self.build_graphic_items(entry_block) {
                            new_items.extend(items);
                        }
                    }
                }
            }
            if !new_items.is_empty() {
                let members = new_items.iter().map(Drawing::uuid).collect();
                self.board.groups.push(Group { name: table_name, uuid: Kiid::random(), locked: false, lib_id: None, members });
                self.board.drawings.extend(new_items);
            }
        }
    }

    pub fn apply_zone_fills(&mut self) {
        if self.zone_fill_shapes.is_empty() {
            return;
        }
        let fills: Vec<(u32, super::builder::ZoneFillShape<'a>)> = self.zone_fill_shapes.iter().map(|(key, fill)| (*key, *fill)).collect();
        for (fill_key, fill) in fills {
            if self.used_zone_fill_shapes.contains(&fill_key) {
                continue;
            }
            let shape_data = data_as!(fill.block, Shape);
            let mut poly_set = self.shape_to_poly_set(shape_data);
            poly_set.simplify();
            let is_dynamic_copper = shape_data.unknown2 & 0x1000 != 0;
            for poly in poly_set.cpolygons().to_vec() {
                let mut fractured = ShapePolySet::from_polygon(&poly);
                fractured.fracture(false);
                if is_dynamic_copper {
                    let mut zone = Zone::new();
                    zone.teardrop_type = TeardropType::ViaPad;
                    zone.set_layer_set(Lset::of(&[fill.layer]));
                    zone.net = if zone.is_on_copper_layer() { fill.net_code } else { 0 };
                    zone.clearance = 0;
                    zone.pad_connection = ZoneConnection::Full;
                    zone.island_removal_mode = IslandRemovalMode::Never;
                    zone.hatch_style = HatchStyle::NoHatch;
                    for chain in &poly {
                        zone.outline.push(crate::import::common::chain::line_chain(chain));
                    }
                    set_filled_polys_list(&mut zone, fill.layer, &fractured);
                    zone.is_filled = true;
                    self.board.zones.push(zone.into());
                } else {
                    let mut shape = Shape::new(ShapeType::Poly);
                    set_poly_shape(&mut shape.base, &fractured);
                    shape.base.fill = FillType::FilledShape;
                    shape.set_layer(fill.layer);
                    shape.net = if fill.layer.is_copper() { fill.net_code } else { 0 };
                    shape.base.stroke = Stroke::new(0, LineStyle::Solid);
                    self.board.drawings.push(Drawing::Shape(shape));
                }
            }
        }
    }

    pub fn enable_pad_teardrops(&mut self) {
        let mut by_net: HashMap<i32, Vec<(PcbLayerId, ShapePolySet)>> = HashMap::new();
        for zone in &self.board.zones {
            if zone.is_teardrop_area() {
                by_net.entry(zone.net).or_default().push((zone.first_layer(), zone_outline_set(zone)));
            }
        }
        if by_net.is_empty() {
            return;
        }
        for footprint in &mut self.board.footprints {
            for pad in &mut footprint.pads {
                let Some(zones) = by_net.get(&pad.net) else { continue };
                for (layer, outline) in zones {
                    if !pad.padstack.layer_set.contains(*layer) {
                        continue;
                    }
                    if outline.contains(pad.pos, -1, 0, false) {
                        pad.teardrop.enabled = true;
                        break;
                    }
                }
            }
        }
        let copper_count = self.board.copper_layer_count;
        for track in &mut self.board.tracks {
            let BoardTrack::Via(via) = track else { continue };
            let Some(zones) = by_net.get(&via.net) else { continue };
            for (layer, outline) in zones {
                if !via.layer_set(copper_count, false, false).contains(*layer) {
                    continue;
                }
                if outline.contains(via.pos, -1, 0, false) {
                    via.teardrop.enabled = true;
                    break;
                }
            }
        }
    }
}
