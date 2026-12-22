// Port of KiCad 10.0.8 pcbnew/router/pns_kicad_iface.cpp (SyncWorld, syncPad, syncTrack, syncArc, syncVia, syncZone,
// syncTextItem, syncDimension, syncBarcode and syncGraphicalItem).

use crate::geom::seg::Seg;
use crate::geom::shape::{ErrorLoc, Shape};
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_simple::ShapeSimple;
use crate::geom::trigo::rotate_point;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::barcode::Barcode;
use crate::pcb::dimension::Dimension;
use crate::pcb::dimension_geom::dimension_to_polygon;
use crate::pcb::drc::cache::max_clearance_value;
use crate::pcb::drc::geometry::zone_outline_poly_set;
use crate::pcb::drc::item_props::clearance_overrides;
use crate::pcb::expr::item::ItemId as BoardId;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::item_polygons::pad_effective_polygon;
use crate::pcb::layer::{copper_stack, PcbLayerId, B_CU, EDGE_CUTS, F_CU, MARGIN, UNDEFINED_LAYER};
use crate::pcb::pad::{Pad, PadAttrib, PadProp};
use crate::pcb::pad_geom::PadEffectiveShape;
use crate::pcb::padstack::{PadstackMode, PostMachiningMode, UnconnectedLayerMode as PcbUnconnectedLayerMode, INNER_LAYERS};
use crate::pcb::shape::Shape as PcbShape;
use crate::pcb::shape_geom::geom_angle;
use crate::pcb::text::{FieldId, Text};
use crate::pcb::text_polygons::text_to_polygon;
use crate::pcb::table::Table;
use crate::pcb::track::{BoardTrack, Track, Via as PcbVia, ViaType as PcbViaType};
use crate::pcb::zone::Zone;
use crate::pcb::zone_fill::items::table_to_polygon;

use super::super::pns_arc::Arc;
use super::super::pns_hole::Hole;
use super::super::pns_item::{BoardItemKind, BoardItemRef, MK_LOCKED};
use super::super::pns_layerset::PnsLayerRange;
use super::super::pns_node::{NodeId, RuleResolver, World};
use super::super::pns_segment::Segment;
use super::super::pns_solid::Solid;
use super::super::pns_via::{PadDrillPostMachiningMode, StackMode, UnconnectedLayerMode, Via, ViaType};
use super::{net_handle, KicadIface};

pub(super) fn via_type(via_type: PcbViaType) -> ViaType {
    match via_type {
        PcbViaType::Through => ViaType::Through,
        PcbViaType::Blind => ViaType::Blind,
        PcbViaType::Buried => ViaType::Buried,
        PcbViaType::Micro => ViaType::Microvia,
    }
}

pub(super) fn unconnected_layer_mode(mode: PcbUnconnectedLayerMode) -> UnconnectedLayerMode {
    match mode {
        PcbUnconnectedLayerMode::KeepAll => UnconnectedLayerMode::KeepAll,
        PcbUnconnectedLayerMode::StartEndOnly => UnconnectedLayerMode::StartEndOnly,
        PcbUnconnectedLayerMode::RemoveAll => UnconnectedLayerMode::RemoveAll,
        PcbUnconnectedLayerMode::RemoveExceptStartAndEnd => UnconnectedLayerMode::RemoveExceptStartAndEnd,
    }
}

fn post_machining(mode: Option<PostMachiningMode>) -> Option<PadDrillPostMachiningMode> {
    mode.map(|mode| match mode {
        PostMachiningMode::Counterbore => PadDrillPostMachiningMode::Counterbore,
        PostMachiningMode::Countersink => PadDrillPostMachiningMode::Countersink,
    })
}

struct Graphic<'a> {
    base: &'a crate::pcb::shape::EdaShape,
    layer: PcbLayerId,
    net: i32,
    uuid: Kiid,
    connection_points: Vec<V2>,
}

fn simple_from_outline(poly: &ShapePolySet, index: i32) -> ShapeSimple {
    let mut shape = ShapeSimple::new();
    for &point in poly.coutline(index).cpoints() {
        shape.append(point);
    }
    shape
}

impl KicadIface<'_> {
    pub(super) fn parent_ref(&self, uuid: Kiid, kind: BoardItemKind, layer: PcbLayerId, net: Option<i32>) -> BoardItemRef {
        BoardItemRef { uuid, kind, layer: layer.0, net: net.map(net_handle), has_solder_mask: false, local_solder_mask_margin: None }
    }

    fn is_generator_member(&self, uuid: Kiid) -> bool {
        self.generator_members.contains(&uuid)
    }

    pub(in crate::router) fn via_drill_value(&self, via: &PcbVia) -> i32 {
        if via.padstack.drill.size.x > 0 {
            return via.padstack.drill.size.x;
        }
        let name = usize::try_from(via.net).ok().and_then(|n| self.board.nets.get(n)).map_or("", String::as_str);
        let netclass = self.rules.net_settings().effective_net_class(name);
        if via.via_type == PcbViaType::Micro { netclass.uvia_drill.get() } else { netclass.via_drill.get() }
    }

    fn sync_pad(&self, pad: &Pad) -> Vec<Solid> {
        let count = self.copper_layer_count();
        let mut layers = PnsLayerRange::new(0, count - 1);
        let lmsk = pad.padstack.layer_set.cu_stack();

        if lmsk.is_empty() && pad.padstack.drill.size.x == 0 {
            return Vec::new();
        }

        match pad.attribute {
            PadAttrib::Pth | PadAttrib::Npth => {}
            PadAttrib::Conn | PadAttrib::Smd => {
                if lmsk.is_empty() || pad.attribute == PadAttrib::Npth {
                    return Vec::new();
                }
                layers = self.set_layers_from_pcbnew(lmsk[0], lmsk[0]);
            }
        }

        let max_error = self.design_settings().max_error;
        let shapes = pad.build_effective_shapes(max_error);
        let net_name = usize::try_from(pad.net).ok().and_then(|n| self.board.nets.get(n)).map_or("", String::as_str);
        let mode = pad.padstack.mode;
        let mut solids = Vec::new();

        for layer in pad.padstack.for_each_unique_layer() {
            if mode == PadstackMode::FrontInnerBack && layer != F_CU && layer != B_CU && count <= 2 {
                continue;
            }

            let mut solid = Solid::default();

            if pad.attribute == PadAttrib::Npth {
                solid.base.routable = false;
            }

            match mode {
                PadstackMode::Custom => solid.base.set_layer(self.pns_layer(layer)),
                PadstackMode::FrontInnerBack if layer == F_CU || layer == B_CU => solid.base.set_layer(self.pns_layer(layer)),
                PadstackMode::FrontInnerBack => solid.base.layers = PnsLayerRange::new(1, count - 2),
                PadstackMode::Normal => solid.base.layers = layers,
            }

            solid.base.net = net_handle(pad.net);
            let npth = pad.attribute == PadAttrib::Npth;
            solid.base.set_parent(Some(self.parent_ref(pad.uuid, BoardItemKind::Pad { npth }, F_CU, Some(pad.net))));
            solid.pad_to_die = pad.pad_to_die_length;
            solid.pad_to_die_delay = pad.pad_to_die_delay;
            solid.orientation = geom_angle(pad.padstack.orientation);

            if pad.is_free_pad(net_name) {
                solid.base.is_free_pad = true;
            }

            let wx_c = pad.shape_pos(layer);
            let mut offset = pad.padstack.copper_layer(layer).shape.offset;
            rotate_point(&mut offset, geom_angle(pad.padstack.orientation));
            solid.set_pos(wx_c - offset);
            solid.offset = offset;

            if pad.padstack.drill.size.x > 0 {
                solid.set_hole(Hole::new(Shape::Segment(shapes.hole.clone())));
                if let Some(hole) = solid.hole.as_mut() {
                    hole.base.layers = PnsLayerRange::new(0, count - 1);
                }
            }

            let single = match pad.effective_shape(&shapes, layer, true, self.board) {
                PadEffectiveShape::Layer(effective) => shapes.layers.get(&effective).and_then(|c| (c.size() == 1).then(|| c.shapes()[0].clone())),
                _ => None,
            };
            match single {
                Some(shape) => solid.set_shape(shape),
                None => {
                    let poly = pad_effective_polygon(pad, layer, max_error, ErrorLoc::Outside);
                    if poly.outline_count() > 0 {
                        solid.set_shape(Shape::Simple(Box::new(simple_from_outline(&poly, 0))));
                    }
                }
            }

            if solid.shape.is_none() {
                continue;
            }

            solids.push(solid);
        }

        solids
    }

    fn sync_track(&self, track: &Track) -> Segment {
        let mut segment = Segment::new(Seg::new(track.start, track.end), net_handle(track.net));
        segment.set_width(track.width);
        segment.base.set_layer(self.pns_layer(track.layer));
        let mut parent = self.parent_ref(track.uuid, BoardItemKind::Other, track.layer, Some(track.net));
        parent.has_solder_mask = track.has_solder_mask;
        parent.local_solder_mask_margin = track.local_solder_mask_margin;
        segment.base.set_parent(Some(parent));
        if track.locked || self.is_generator_member(track.uuid) {
            segment.base.mark(MK_LOCKED);
        }
        segment
    }

    fn sync_arc(&self, track: &Track, mid: V2) -> Arc {
        let mut arc = Arc::new(ShapeArc::new(track.start, mid, track.end, track.width), net_handle(track.net));
        arc.base.set_layer(self.pns_layer(track.layer));
        let mut parent = self.parent_ref(track.uuid, BoardItemKind::Other, track.layer, Some(track.net));
        parent.has_solder_mask = track.has_solder_mask;
        parent.local_solder_mask_margin = track.local_solder_mask_margin;
        arc.base.set_parent(Some(parent));
        if track.locked || self.is_generator_member(track.uuid) {
            arc.base.mark(MK_LOCKED);
        }
        arc
    }

    fn sync_via(&self, pcb_via: &PcbVia) -> Via {
        let layers = self.set_layers_from_pcbnew(pcb_via.top_layer(), pcb_via.bottom_layer());
        let drill = self.via_drill_value(pcb_via);
        let mut via = Via::new(pcb_via.pos, layers, 0, drill, net_handle(pcb_via.net), via_type(pcb_via.via_type));
        via.unconnected_layer_mode = unconnected_layer_mode(pcb_via.padstack.unconnected_layer_mode);

        match pcb_via.padstack.mode {
            PadstackMode::Normal => via.set_diameter(0, pcb_via.width(F_CU)),
            PadstackMode::FrontInnerBack if matches!(pcb_via.via_type, PcbViaType::Blind | PcbViaType::Buried) => {
                via.set_diameter(0, pcb_via.width(INNER_LAYERS));
            }
            mode => {
                via.set_stack_mode(if mode == PadstackMode::Custom { StackMode::Custom } else { StackMode::FrontInnerBack });
                for layer in pcb_via.padstack.for_each_unique_layer() {
                    via.set_diameter(self.pns_layer(layer), pcb_via.width(layer));
                }
            }
        }

        via.base.set_parent(Some(self.parent_ref(pcb_via.uuid, BoardItemKind::Other, pcb_via.top_layer(), Some(pcb_via.net))));
        if pcb_via.locked || self.is_generator_member(pcb_via.uuid) {
            via.base.mark(MK_LOCKED);
        }

        via.is_free = pcb_via.is_free;
        via.set_hole(Hole::make_circular_hole(pcb_via.pos, drill / 2, layers));

        let primary = &pcb_via.padstack.drill;
        if primary.start != UNDEFINED_LAYER && primary.end != UNDEFINED_LAYER {
            via.set_hole_layers(self.set_layers_from_pcbnew(primary.start, primary.end));
        } else {
            via.set_hole_layers(layers);
        }

        via.primary_post_machining = post_machining(pcb_via.padstack.front_post_machining.mode);
        let secondary = &pcb_via.padstack.secondary_drill;
        via.secondary_drill = (secondary.size.x > 0).then_some(secondary.size.x);
        via.secondary_hole_layers = (secondary.start != UNDEFINED_LAYER && secondary.end != UNDEFINED_LAYER)
            .then(|| self.set_layers_from_pcbnew(secondary.start, secondary.end));
        via.secondary_post_machining = None;
        via
    }

    fn sync_zone(&self, world: &mut World<'_>, node: NodeId, zone: &Zone) -> bool {
        let keepout = zone.do_not_allow_tracks
            || zone.do_not_allow_vias
            || zone.do_not_allow_pads
            || zone.do_not_allow_footprints
            || zone.do_not_allow_zone_fills;
        if !zone.is_rule_area || !keepout {
            return false;
        }

        let mut poly = zone_outline_poly_set(zone);
        poly.cache_triangulation(false, false);
        if !poly.is_triangulation_up_to_date() {
            return false;
        }

        for layer in copper_stack(self.copper_layer_count()) {
            if !zone.layers.contains(layer) {
                continue;
            }
            for poly_id in 0..poly.triangulated_poly_count() {
                let tri = poly.triangulated_polygon(poly_id as i32);
                for i in 0..tri.get_triangle_count() {
                    let (a, b, c) = tri.get_triangle(i);
                    let mut shape = ShapeSimple::new();
                    shape.append(a);
                    shape.append(b);
                    shape.append(c);

                    let mut solid = Solid::default();
                    solid.base.set_layer(self.pns_layer(layer));
                    solid.base.net = crate::router::pns_item::NetHandle::NULL;
                    solid.base.set_parent(Some(self.parent_ref(zone.uuid, BoardItemKind::Zone { keepout: true }, layer, None)));
                    solid.set_shape(Shape::Simple(Box::new(shape)));
                    solid.base.is_compound_shape_primitive = true;
                    solid.base.routable = false;
                    world.add_solid(node, solid);
                }
            }
        }

        true
    }

    fn sync_text_item(&self, world: &mut World<'_>, node: NodeId, footprint: Option<&Footprint>, text: &Text, uuid: Kiid, visible: bool) -> bool {
        let layer = text.layer;
        if !layer.is_copper() || !visible {
            return false;
        }

        let mut buffer = ShapePolySet::new();
        text_to_polygon(self.board, footprint, text, &mut buffer, 0, self.design_settings().max_error, ErrorLoc::Outside);
        self.add_first_outline(world, node, buffer, layer, uuid)
    }

    fn sync_table(&self, world: &mut World<'_>, node: NodeId, table: &Table) -> bool {
        if !table.layer.is_copper() {
            return false;
        }

        let mut buffer = ShapePolySet::new();
        table_to_polygon(table, &mut buffer, 0, self.design_settings().max_error, ErrorLoc::Outside);
        self.add_first_outline(world, node, buffer, table.layer, table.uuid)
    }

    fn add_first_outline(&self, world: &mut World<'_>, node: NodeId, mut buffer: ShapePolySet, layer: PcbLayerId, uuid: Kiid) -> bool {
        buffer.simplify();

        if buffer.outline_count() == 0 {
            return false;
        }

        let mut solid = Solid::default();
        solid.base.set_layer(self.pns_layer(layer));
        solid.base.net = crate::router::pns_item::NetHandle::NULL;
        solid.base.set_parent(Some(self.parent_ref(uuid, BoardItemKind::Text, layer, None)));
        solid.set_shape(Shape::Simple(Box::new(simple_from_outline(&buffer, 0))));
        solid.base.routable = false;
        world.add_solid(node, solid);
        true
    }

    fn add_outlines(&self, world: &mut World<'_>, node: NodeId, buffer: &ShapePolySet, layer: PcbLayerId, uuid: Kiid) {
        for outline in 0..buffer.outline_count() {
            let mut solid = Solid::default();
            solid.base.set_layer(self.pns_layer(layer));
            solid.base.net = crate::router::pns_item::NetHandle::NULL;
            solid.base.set_parent(Some(self.parent_ref(uuid, BoardItemKind::Other, layer, None)));
            solid.set_shape(Shape::Simple(Box::new(simple_from_outline(buffer, outline))));
            solid.base.routable = false;
            world.add_solid(node, solid);
        }
    }

    fn sync_dimension(&self, world: &mut World<'_>, node: NodeId, footprint: Option<&Footprint>, dimension: &Dimension, uuid: Kiid) -> bool {
        let layer = dimension.text.layer;
        if !layer.is_copper() {
            return false;
        }

        let max_error = self.design_settings().max_error;
        let mut corners = ShapePolySet::new();
        dimension_to_polygon(self.board, footprint, dimension, &mut corners, 0, max_error, ErrorLoc::Outside);
        corners.simplify();

        if corners.outline_count() > 0 {
            self.add_outlines(world, node, &corners, layer, uuid);
        }

        if dimension.text.base.visible && !dimension.text.base.text.is_empty() {
            let mut text = ShapePolySet::new();
            text_to_polygon(self.board, footprint, &dimension.text, &mut text, 0, max_error, ErrorLoc::Outside);
            text.simplify();

            if text.outline_count() > 0 {
                self.add_outlines(world, node, &text, layer, uuid);
            }
        }

        corners.outline_count() > 0 || !dimension.text.base.text.is_empty()
    }

    fn sync_barcode(&self, world: &mut World<'_>, node: NodeId, footprint: Option<&Footprint>, barcode: &Barcode) -> bool {
        if !barcode.layer.is_copper() {
            return false;
        }

        let mut corners = ShapePolySet::new();
        barcode.bounding_hull(&barcode.assemble(self.board, footprint), &mut corners, barcode.layer, 0);

        if corners.outline_count() == 0 {
            return false;
        }

        self.add_outlines(world, node, &corners, barcode.layer, barcode.uuid);
        true
    }

    fn sync_graphical_item(&self, world: &mut World<'_>, node: NodeId, shape: &Graphic<'_>) -> bool {
        let layer = shape.layer;
        if layer != EDGE_CUTS && layer != MARGIN && !layer.is_copper() {
            return false;
        }

        let max_error = self.design_settings().max_error;
        let shapes = shape.base.make_effective_shapes(false, false, max_error);
        let compound = shapes.len() > 1;

        for mut geom in shapes {
            let mut solid = Solid::default();

            if layer == EDGE_CUTS || layer == MARGIN {
                solid.base.layers = PnsLayerRange::new(0, self.copper_layer_count() - 1);
                solid.base.routable = false;
            } else {
                solid.base.set_layer(self.pns_layer(layer));
                solid.base.routable = true;
            }

            if layer == EDGE_CUTS {
                match &mut geom {
                    Shape::Segment(segment) => segment.set_width(0),
                    Shape::Arc(arc) => arc.set_width(0),
                    Shape::LineChain(chain) => chain.set_width(0),
                    _ => {}
                }
            }

            solid.anchor_points = shape.connection_points.clone();
            solid.base.net = net_handle(shape.net);
            solid.base.set_parent(Some(self.parent_ref(shape.uuid, BoardItemKind::Other, layer, Some(shape.net))));
            solid.set_shape(geom);

            if compound {
                solid.base.is_compound_shape_primitive = true;
            }

            world.add_solid(node, solid);
        }

        true
    }

    fn sync_drawing(&self, world: &mut World<'_>, node: NodeId, footprint: Option<&Footprint>, drawing: &Drawing) {
        let max_error = self.design_settings().max_error;
        match drawing {
            Drawing::Shape(shape) => {
                let graphic = Graphic {
                    base: &shape.base,
                    layer: shape.layer,
                    net: shape.net,
                    uuid: shape.uuid,
                    connection_points: shape.connection_points(max_error),
                };
                self.sync_graphical_item(world, node, &graphic);
            }
            Drawing::TextBox(textbox) => {
                let as_shape = PcbShape {
                    base: textbox.shape.clone(),
                    layer: textbox.layer,
                    has_solder_mask: false,
                    local_solder_mask_margin: None,
                    net: 0,
                    locked: textbox.locked,
                    uuid: textbox.uuid,
                };
                let graphic = Graphic {
                    base: &textbox.shape,
                    layer: textbox.layer,
                    net: 0,
                    uuid: textbox.uuid,
                    connection_points: as_shape.connection_points(max_error),
                };
                self.sync_graphical_item(world, node, &graphic);
            }
            Drawing::Text(text) => {
                self.sync_text_item(world, node, footprint, text, text.uuid, true);
            }
            Drawing::Table(table) => {
                self.sync_table(world, node, table);
            }
            Drawing::Barcode(barcode) => {
                self.sync_barcode(world, node, footprint, barcode);
            }
            Drawing::Dimension(dimension) => {
                self.sync_dimension(world, node, footprint, dimension, drawing.uuid());
            }
            Drawing::Target(_) | Drawing::ReferenceImage(_) => {}
        }
    }

    pub(super) fn sync(&self, world: &mut World<'_>, node: NodeId) {
        self.resolver.clear_caches();
        let mut worst_clearance = self.rules.with(|expr| max_clearance_value(self.rules.engine(), expr));

        let other_span = crate::router::pns_counters::span(crate::router::pns_counters::Counter::NsSyncOther);
        for drawing in &self.board.drawings {
            self.sync_drawing(world, node, None, drawing);
        }

        for zone in &self.board.zones {
            self.sync_zone(world, node, zone);
        }
        drop(other_span);
        let pads_span = crate::router::pns_counters::span(crate::router::pns_counters::Counter::NsSyncPads);

        for (f, footprint) in self.board.footprints.iter().enumerate() {
            for (p, pad) in footprint.pads.iter().enumerate() {
                for solid in self.sync_pad(pad) {
                    world.add_solid(node, solid);
                }

                let id = BoardId::Pad { footprint: f as u32, pad: p as u32 };
                if let Some((clearance, _)) = clearance_overrides(self.board, id) {
                    worst_clearance = worst_clearance.max(clearance);
                }

                if pad.property == PadProp::Castellated {
                    world.add_edge_exclusion(node, Shape::Segment(pad.effective_hole_shape()));
                }
            }

            for id in [FieldId::Reference, FieldId::Value] {
                if let Some(field) = footprint.fields.iter().find(|field| field.id == id) {
                    self.sync_text_item(world, node, Some(footprint), &field.text, field.text.uuid, field.text.base.visible);
                }
            }

            for zone in &footprint.zones {
                self.sync_zone(world, node, zone);
            }

            for field in &footprint.fields {
                self.sync_text_item(world, node, Some(footprint), &field.text, field.text.uuid, field.text.base.visible);
            }

            for drawing in &footprint.drawings {
                self.sync_drawing(world, node, Some(footprint), drawing);
            }
        }

        drop(pads_span);
        let tracks_span = crate::router::pns_counters::span(crate::router::pns_counters::Counter::NsSyncTracks);
        for track in &self.board.tracks {
            match track {
                BoardTrack::Track(t) => match t.mid {
                    None => {
                        world.add_segment(node, self.sync_track(t), true);
                    }
                    Some(mid) => {
                        world.add_arc(node, self.sync_arc(t, mid), true);
                    }
                },
                BoardTrack::Via(v) => {
                    world.add_via(node, self.sync_via(v));
                }
            }
        }

        drop(tracks_span);
        world.set_max_clearance(node, worst_clearance + self.resolver.clearance_epsilon());
    }
}
