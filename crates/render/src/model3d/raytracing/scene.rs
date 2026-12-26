// Port of KiCad 10.0.8 3d-viewer/3d_rendering/raytracing/create_scene.cpp (createItemsFromContainer, Reload,
// insertHole, addPadsAndVias, load3DModels, getModelMaterial and addModels).

use super::super::extruded::raytrace_triangles;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use rayon::prelude::*;

use kelvin_engine::geom::shape_line_chain::ShapeLineChain;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::geom::V2;
use std::path::PathBuf;

use kelvin_engine::pcb::footprint::Model3d;
use kelvin_engine::pcb::footprint_bbox::{compute_bounding_box, BoardVisibility};
use kelvin_engine::pcb::layer::{
    PcbLayerId, B_ADHES, B_CU, B_MASK, B_PASTE, B_SILKS, CMTS_USER, DWGS_USER, ECO1_USER, ECO2_USER, F_ADHES, F_CU, F_MASK, F_PASTE, F_SILKS,
};
use kelvin_engine::pcb::model3d::cache::ModelCache;
use kelvin_engine::pcb::model3d::resolver::ModelOrigin;
use kelvin_engine::pcb::model3d::viewer::board_adapter::{Bbox3d, BoardAdapter, RANGE_SCALE_3D};
use kelvin_engine::pcb::model3d::viewer::board_item_ref::{BoardItemRef, ItemRuns};
use kelvin_engine::pcb::model3d::viewer::object_2d::{Object2d, Sfvec2f};
use kelvin_engine::pcb::pad::PadAttrib;
use kelvin_engine::pcb::padstack::{DrillShape, PostMachining, PostMachiningMode};
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::pcb::units::mm_to_iu;
use kelvin_engine::settings::layer_id::map_pcb_layer_to_3d_layer;
use kelvin_engine::settings::layer_ids::{LAYER_3D_BOARD, LAYER_3D_SOLDERMASK_BOTTOM, LAYER_3D_SOLDERMASK_TOP, LAYER_3D_USER_1, LAYER_3D_USER_45};

use crate::model3d::render_3d_opengl::spherical_to_cartesian;

use super::bbox_2d::BoundingBox2d;
use super::bbox_3d::BoundingBox3d;
use super::bvh_pbrt::BvhPbrt;
use super::color_space::convert_srgb_to_linear;
use super::container_2d::{BvhContainer2d, LayerItem2d};
use super::container_3d::Container3d;
use super::light::Light;
use super::material::{Material, MaterialGenerator};
use super::object_3d::{Object3d, Shape3d};
use super::polygon_2d::convert_polygon_to_blocks;
use super::scene_materials::{setup_materials, RaytraceMaterials};
use super::shapes_2d::{Object2dTraced, Shape2d};
use super::shapes_3d::cylinder::Cylinder;
use super::shapes_3d::frustum::TruncatedCone;
use super::shapes_3d::layer_item::{Item2d, LayerItem};
use super::shapes_3d::triangle::Triangle;
use crate::model3d::camera::{TrackBall, DEFAULT_MAX_ZOOM};
use crate::model3d::glm::{self, Mat4, Vec3};
use crate::model3d::model_3d::{material_diffuse_to_color_cad, MaterialMode};

const IU_PER_MM: f64 = 1_000_000.0;

pub struct RaytraceScene {
    pub container: Container3d,
    pub accelerator: BvhPbrt,
    pub lights: Vec<Light>,
    pub camera_light: Option<usize>,
    pub non_copper_layer_thickness: f32,
    pub materials: RaytraceMaterials,
}

struct Containers {
    layer_map: BTreeMap<PcbLayerId, BvhContainer2d>,
    layer_hole_map: BTreeMap<PcbLayerId, BvhContainer2d>,
    th_ods: BvhContainer2d,
    th_ids: BvhContainer2d,
    via_annuli: BvhContainer2d,
    front_counterbore_cutouts: BvhContainer2d,
    back_counterbore_cutouts: BvhContainer2d,
    front_countersink_cutouts: BvhContainer2d,
    back_countersink_cutouts: BvhContainer2d,
    backdrill_cutouts: BvhContainer2d,
    tertiary_drill_cutouts: BvhContainer2d,
    plated_pads_front: Option<BvhContainer2d>,
    plated_pads_back: Option<BvhContainer2d>,
    antioutline: BvhContainer2d,
    outline: Vec<Arc<Object2dTraced>>,
}

fn bvh(objects: &[Object2d]) -> BvhContainer2d {
    tagged_bvh(objects, &ItemRuns::default())
}

fn tagged_bvh(objects: &[Object2d], runs: &ItemRuns) -> BvhContainer2d {
    let mut container = BvhContainer2d::new();
    for (index, object) in objects.iter().enumerate() {
        let mut traced = Object2dTraced::from_object(object);
        traced.board_item = runs.item_at(index);
        container.add(traced);
    }
    container.build_bvh();
    container
}

fn rgb([r, g, b, _]: [f32; 4]) -> Vec3 {
    [r, g, b]
}

fn color3(color: &kelvin_engine::settings::color4d::Color4d) -> Vec3 {
    [color.r as f32, color.g as f32, color.b as f32]
}

struct Builder<'a> {
    adapter: &'a BoardAdapter,
    materials: &'a RaytraceMaterials,
    containers: Containers,
    objects: Container3d,
    bevel_thickness_3du: f32,
}

impl Builder<'_> {
    fn add_layer_item(&mut self, item: Item2d, z_min: f32, z_max: f32, material: &Arc<Material>, color: Vec3) {
        let mut object = LayerItem::object(item, z_min, z_max, self.bevel_thickness_3du);
        object.set_material(material.clone());
        object.set_color(convert_srgb_to_linear(color));
        self.objects.add(object);
    }

    fn csg_or_single(object_a: Arc<Object2dTraced>, object_b: Vec<Arc<Object2dTraced>>) -> Item2d {
        if object_b.is_empty() {
            Item2d::Single(object_a)
        } else {
            Item2d::Csg(Box::new(LayerItem2d::new(object_a, object_b)))
        }
    }

    fn intersecting(container: &BvhContainer2d, bbox: &BoundingBox2d) -> Vec<Arc<Object2dTraced>> {
        if container.objects().is_empty() {
            return Vec::new();
        }
        container.get_intersecting_objects(bbox).into_iter().cloned().collect()
    }

    fn intersecting_that_intersect(container: &BvhContainer2d, object_a: &Object2dTraced, bbox: &BoundingBox2d) -> Vec<Arc<Object2dTraced>> {
        Builder::intersecting(container, bbox).into_iter().filter(|hole| object_a.intersects(&hole.bbox)).collect()
    }

    fn create_items_from_container(&mut self, container: &BvhContainer2d, layer_id: PcbLayerId, material: &Arc<Material>, layer_color: Vec3, layer_z_offset: f32) {
        let cfg = &self.adapter.cfg;
        let is_silk = layer_id == B_SILKS || layer_id == F_SILKS;
        let z_bottom = self.adapter.layer_bottom_z_pos(layer_id) - layer_z_offset;
        let z_top = self.adapter.layer_top_z_pos(layer_id) + layer_z_offset;
        let containers = &self.containers;
        let items: Vec<Item2d> = container
            .objects()
            .par_iter()
            .map(|object_a| {
                let bbox = object_a.bbox;
                let mut object_b: Vec<Arc<Object2dTraced>> = Vec::new();
                if !(layer_id == B_PASTE || layer_id == F_PASTE) {
                    if let Some(holes) = containers.layer_hole_map.get(&layer_id) {
                        object_b.extend(Builder::intersecting(holes, &bbox));
                    }
                    let through_hole_outer = if cfg.render_clip_silk_on_via_annulus && is_silk { &containers.via_annuli } else { &containers.th_ods };
                    object_b.extend(Builder::intersecting(through_hole_outer, &bbox));
                    let cutouts: Vec<&BvhContainer2d> = if layer_id == F_CU {
                        vec![&containers.front_counterbore_cutouts, &containers.front_countersink_cutouts, &containers.tertiary_drill_cutouts]
                    } else if layer_id == B_CU {
                        vec![&containers.back_counterbore_cutouts, &containers.back_countersink_cutouts, &containers.backdrill_cutouts]
                    } else {
                        Vec::new()
                    };
                    for cutout in cutouts {
                        object_b.extend(Builder::intersecting(cutout, &bbox));
                    }
                }
                object_b.extend(Builder::intersecting(&containers.antioutline, &bbox));
                if cfg.render_subtract_mask_from_silk && (layer_id == B_SILKS || layer_id == F_SILKS) {
                    let mask_layer = if layer_id == B_SILKS { B_MASK } else { F_MASK };
                    if let Some(mask) = containers.layer_map.get(&mask_layer) {
                        object_b.extend(Builder::intersecting(mask, &bbox));
                    }
                }
                Builder::csg_or_single(object_a.clone(), object_b)
            })
            .collect();
        for item in items {
            self.add_layer_item(item, z_bottom, z_top, material, layer_color);
        }
    }

    fn create_board_body(&mut self) {
        let adapter = self.adapter;
        let z_top = adapter.layer_bottom_z_pos(F_CU);
        let z_bottom = adapter.layer_bottom_z_pos(B_CU);
        let outline = self.containers.outline.clone();
        let epoxy = self.materials.epoxy_board.clone();
        let body_color = rgb(adapter.board_body_color);
        for object_a in &outline {
            let bbox = object_a.bbox;
            let mut object_b = Builder::intersecting_that_intersect(&self.containers.th_ods, object_a, &bbox);
            for cutouts in [
                &self.containers.front_counterbore_cutouts,
                &self.containers.back_counterbore_cutouts,
                &self.containers.front_countersink_cutouts,
                &self.containers.back_countersink_cutouts,
            ] {
                object_b.extend(Builder::intersecting_that_intersect(cutouts, object_a, &bbox));
            }
            for layer in [F_CU, B_CU] {
                if let Some(holes) = self.containers.layer_hole_map.get(&layer) {
                    object_b.extend(Builder::intersecting_that_intersect(holes, object_a, &bbox));
                }
            }
            object_b.extend(Builder::intersecting(&self.containers.antioutline, &bbox));
            self.add_layer_item(Builder::csg_or_single(object_a.clone(), object_b), z_top, z_bottom, &epoxy, body_color);
        }
        let holes: Vec<Arc<Object2dTraced>> = self.containers.th_ods.objects().to_vec();
        for hole in &holes {
            if !self.containers.antioutline.objects().is_empty() && !self.containers.antioutline.get_intersecting_objects(&hole.bbox).is_empty() {
                continue;
            }
            if let Shape2d::FilledCircle { .. } = hole.shape {
                let radius = hole.bbox.extent()[0] * 0.5 * 0.999;
                let mut cylinder = Cylinder::object(hole.centroid, next_down(z_top), next_up(z_bottom), radius);
                cylinder.set_material(epoxy.clone());
                cylinder.set_color(convert_srgb_to_linear(body_color));
                self.objects.add(cylinder);
            }
        }
        self.backfill_post_machine();
    }

    fn create_mask_layers(&mut self, soldermask_top: bool, soldermask_bottom: bool) {
        let adapter = self.adapter;
        if !(soldermask_top || soldermask_bottom) || self.containers.outline.is_empty() {
            return;
        }
        let material = self.materials.solder_mask.clone();
        let outline = self.containers.outline.clone();
        for layer_id in [B_MASK, F_MASK] {
            if (layer_id == F_MASK && !soldermask_top) || (layer_id == B_MASK && !soldermask_bottom) {
                continue;
            }
            if !self.containers.layer_map.contains_key(&layer_id) {
                continue;
            }
            let layer_color = if layer_id == B_MASK { rgb(adapter.solder_mask_color_bot) } else { rgb(adapter.solder_mask_color_top) };
            let z_min = adapter.layer_bottom_z_pos(layer_id);
            let z_max = adapter.layer_top_z_pos(layer_id);
            for object_a in &outline {
                let bbox = object_a.bbox;
                let mut object_b = Builder::intersecting_that_intersect(&self.containers.th_ods, object_a, &bbox);
                object_b.extend(Builder::intersecting(&self.containers.layer_map[&layer_id], &bbox));
                self.add_layer_item(Builder::csg_or_single(object_a.clone(), object_b), z_min, z_max, &material, layer_color);
            }
        }
    }

    fn create_layers(&mut self) {
        let adapter = self.adapter;
        let layer_ids: Vec<PcbLayerId> = self.containers.layer_map.keys().copied().collect();
        for layer_id in layer_ids {
            if layer_id == B_MASK || layer_id == F_MASK {
                continue;
            }
            let mut material = &self.materials.silk_s;
            let mut layer_color = [0.0, 0.0, 0.0];
            if layer_id == B_ADHES || layer_id == F_ADHES {
            } else if layer_id == B_PASTE || layer_id == F_PASTE {
                material = &self.materials.paste;
                layer_color = rgb(adapter.solder_paste_color);
            } else if layer_id == B_SILKS {
                layer_color = rgb(adapter.silk_screen_color_bot);
            } else if layer_id == F_SILKS {
                layer_color = rgb(adapter.silk_screen_color_top);
            } else if layer_id == DWGS_USER {
                layer_color = rgb(adapter.user_drawings_color);
            } else if layer_id == CMTS_USER {
                layer_color = rgb(adapter.user_comments_color);
            } else if layer_id == ECO1_USER {
                layer_color = rgb(adapter.eco1_color);
            } else if layer_id == ECO2_USER {
                layer_color = rgb(adapter.eco2_color);
            } else if layer_id == kelvin_engine::pcb::layer::B_CRTYD || layer_id == kelvin_engine::pcb::layer::F_CRTYD {
            } else if layer_id == kelvin_engine::pcb::layer::B_FAB || layer_id == kelvin_engine::pcb::layer::F_FAB {
            } else {
                let layer_3d = map_pcb_layer_to_3d_layer(layer_id.0);
                if (LAYER_3D_USER_1..=LAYER_3D_USER_45).contains(&layer_3d) {
                    layer_color = rgb(adapter.user_defined_layer_color[(layer_3d - LAYER_3D_USER_1) as usize]);
                } else if adapter.differentiate_plated_copper() {
                    layer_color = [184.0 / 255.0, 115.0 / 255.0, 50.0 / 255.0];
                    material = &self.materials.non_plated_copper;
                } else {
                    layer_color = rgb(adapter.copper_color);
                    material = &self.materials.copper;
                }
            }
            let container = self.containers.layer_map.remove(&layer_id).expect("the layer is in the map");
            self.create_items_from_container(&container, layer_id, &material, layer_color, 0.0);
            self.containers.layer_map.insert(layer_id, container);
        }
    }

    fn insert_hole_via(&mut self, via: &kelvin_engine::pcb::track::Via) {
        let adapter = self.adapter;
        if !adapter.cfg.render_show_plated_barrels {
            return;
        }
        let board = &adapter.board;
        let drill = via.drill_value(&board.legacy, board.net_name(via.net));
        let radius_bui = drill / 2;
        let (top_layer, bottom_layer) = via.layer_pair();
        let unit_scale = adapter.biu_to_3d_units as f32;
        let front_depth = if via.padstack.front_post_machining.mode.is_some() { via.padstack.front_post_machining.depth as f32 * unit_scale } else { 0.0 };
        let back_depth = if via.padstack.back_post_machining.mode.is_some() { via.padstack.back_post_machining.depth as f32 * unit_scale } else { 0.0 };
        let top_z = adapter.layer_bottom_z_pos(top_layer) + adapter.front_copper_thickness_3du - front_depth;
        let bot_z = adapter.layer_bottom_z_pos(bottom_layer) - adapter.back_copper_thickness_3du + back_depth;
        let center = [via.pos.x as f32 * unit_scale, -(via.pos.y as f32) * unit_scale];
        let ring = Object2dTraced::from_object(&Object2d::Ring {
            center,
            inner_radius: radius_bui as f32 * unit_scale,
            outer_radius: (radius_bui + adapter.hole_plating_thickness()) as f32 * unit_scale,
        });
        let copper = &self.materials.copper;
        self.add_layer_item(Item2d::Single(Arc::new(ring)), top_z, bot_z, &copper, rgb(adapter.copper_color));
        let hole_inner_radius = radius_bui as f32 * unit_scale;
        let sides = [(&via.padstack.front_post_machining, front_depth, top_z + front_depth, true), (&via.padstack.back_post_machining, back_depth, bot_z - back_depth, false)];
        for (machining, depth, surface_z, is_front) in sides {
            self.add_post_machining_plating(machining, depth, surface_z, is_front, center, hole_inner_radius);
        }
    }

    fn plating_thickness_3du(&self) -> f32 {
        (f64::from(self.adapter.hole_plating_thickness()) * self.adapter.biu_to_3d_units) as f32
    }

    fn add_post_machining_plating(&mut self, machining: &PostMachining, depth: f32, surface_z: f32, is_front: bool, center: [f32; 2], hole_inner_radius: f32) {
        let radius = 0.5 * machining.size as f32 * self.adapter.biu_to_3d_units as f32;
        if depth <= 0.0 || radius <= hole_inner_radius {
            return;
        }
        match machining.mode {
            Some(PostMachiningMode::Counterbore) => self.add_counterbore_plating(center, radius, depth, surface_z, is_front),
            Some(PostMachiningMode::Countersink) => self.add_countersink_plating(center, radius, hole_inner_radius, surface_z, depth, is_front),
            None => {}
        }
    }

    fn add_counterbore_plating(&mut self, center: [f32; 2], inner_radius: f32, depth: f32, surface_z: f32, is_front: bool) {
        let plating_thickness = self.plating_thickness_3du();
        if plating_thickness <= 0.0 || inner_radius <= 0.0 || depth <= 0.0 {
            return;
        }
        let outer_radius = inner_radius + plating_thickness;
        let z_other = if is_front { surface_z - depth } else { surface_z + depth };
        let ring = Object2dTraced::from_object(&Object2d::Ring { center, inner_radius, outer_radius });
        let copper = &self.materials.copper;
        let color = rgb(self.adapter.copper_color);
        self.add_layer_item(Item2d::Single(Arc::new(ring)), surface_z.min(z_other), surface_z.max(z_other), &copper, color);
    }

    fn add_countersink_plating(&mut self, [center_x, center_y]: [f32; 2], top_inner_radius: f32, bottom_inner_radius: f32, surface_z: f32, depth: f32, is_front: bool) {
        let plating_thickness = self.plating_thickness_3du();
        if plating_thickness <= 0.0 || top_inner_radius <= 0.0 || bottom_inner_radius <= 0.0 || depth <= 0.0 {
            return;
        }
        let top_outer_radius = top_inner_radius + plating_thickness;
        let bottom_outer_radius = bottom_inner_radius + plating_thickness;
        let z_other = if is_front { surface_z - depth } else { surface_z + depth };
        let (z_top, z_bot) = (surface_z.max(z_other), surface_z.min(z_other));
        let largest_diameter = 2.0 * top_inner_radius.max(bottom_inner_radius);
        let segments = self.adapter.circle_segment_count_3du(largest_diameter).max(12);
        let copper_color = convert_srgb_to_linear(rgb(self.adapter.copper_color));
        let point = |radius: f32, angle: f32, z: f32| -> Vec3 { [center_x + angle.cos() * radius, center_y + angle.sin() * radius, z] };
        let step = 2.0 * std::f32::consts::PI / segments as f32;
        let ring_at = |index: u32| {
            let angle = if index == segments { 0.0 } else { step * index as f32 };
            [point(top_inner_radius, angle, z_top), point(bottom_inner_radius, angle, z_bot), point(top_outer_radius, angle, z_top), point(bottom_outer_radius, angle, z_bot)]
        };
        let mut previous = ring_at(0);
        for index in 1..=segments {
            let current = ring_at(index);
            let [inner_top_prev, inner_bot_prev, outer_top_prev, outer_bot_prev] = previous;
            let [inner_top_curr, inner_bot_curr, outer_top_curr, outer_bot_curr] = current;
            self.add_copper_quad(inner_top_prev, inner_top_curr, inner_bot_curr, inner_bot_prev, copper_color);
            self.add_copper_quad(outer_top_prev, outer_bot_prev, outer_bot_curr, outer_top_curr, copper_color);
            self.add_copper_quad(outer_top_prev, outer_top_curr, inner_top_curr, inner_top_prev, copper_color);
            self.add_copper_quad(outer_bot_prev, inner_bot_prev, inner_bot_curr, outer_bot_curr, copper_color);
            previous = current;
        }
    }

    fn add_copper_quad(&mut self, p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, color: Vec3) {
        for (a, b, c) in [(p0, p1, p2), (p0, p2, p3)] {
            let mut triangle = Triangle::object(a, b, c);
            triangle.set_material(self.materials.copper.clone());
            triangle.set_color(color);
            self.objects.add(triangle);
        }
    }

    fn insert_hole_pad(&mut self, pad: &kelvin_engine::pcb::pad::Pad) {
        let adapter = self.adapter;
        if !adapter.cfg.render_show_plated_barrels {
            return;
        }
        let drill = pad.padstack.drill.size;
        if drill.x == 0 || drill.y == 0 {
            return;
        }
        let unit_scale = adapter.biu_to_3d_units as f32;
        let plating = adapter.hole_plating_thickness();
        let front_depth = if pad.padstack.front_post_machining.mode.is_some() { pad.padstack.front_post_machining.depth as f32 * unit_scale } else { 0.0 };
        let back_depth = if pad.padstack.back_post_machining.mode.is_some() { pad.padstack.back_post_machining.depth as f32 * unit_scale } else { 0.0 };
        let top_z = adapter.layer_bottom_z_pos(F_CU) + adapter.front_copper_thickness_3du * 0.99 - front_depth;
        let bot_z = adapter.layer_bottom_z_pos(B_CU) - adapter.back_copper_thickness_3du * 0.99 + back_depth;
        let is_round_hole = drill.x == drill.y;
        let hole_center = [pad.pos.x as f32 * unit_scale, -(pad.pos.y as f32) * unit_scale];
        let mut hole_inner_radius = 0.0;
        let (item_a, anti_outline_hits): (Item2d, Vec<Arc<Object2dTraced>>) = if is_round_hole {
            let inner_radius = drill.x / 2;
            let outer_radius = inner_radius + plating;
            hole_inner_radius = inner_radius as f32 * unit_scale;
            let ring = Object2dTraced::from_object(&Object2d::Ring {
                center: hole_center,
                inner_radius: inner_radius as f32 * unit_scale,
                outer_radius: outer_radius as f32 * unit_scale,
            });
            let hits = Builder::intersecting(&self.containers.antioutline, &ring.bbox);
            if hits.is_empty() {
                (Item2d::Single(Arc::new(ring)), hits)
            } else {
                let inner_circle = Object2dTraced::from_object(&Object2d::FilledCircle { center: hole_center, radius: inner_radius as f32 * unit_scale });
                let outer_circle = Object2dTraced::from_object(&Object2d::FilledCircle { center: hole_center, radius: outer_radius as f32 * unit_scale });
                (Item2d::Csg(Box::new(LayerItem2d::new(Arc::new(outer_circle), vec![Arc::new(inner_circle)]))), hits)
            }
        } else {
            let slot = pad.effective_hole_shape();
            let seg = slot.get_seg();
            let width = slot.width();
            let start = [seg.a.x as f32 * unit_scale, -(seg.a.y as f32) * unit_scale];
            let end = [seg.b.x as f32 * unit_scale, -(seg.b.y as f32) * unit_scale];
            let inner_seg = Object2dTraced::from_round_segment(&kelvin_engine::pcb::model3d::viewer::object_2d::RoundSegment2d::new(start, end, width as f32 * unit_scale));
            let outer_seg = Object2dTraced::from_round_segment(&kelvin_engine::pcb::model3d::viewer::object_2d::RoundSegment2d::new(
                start,
                end,
                (width + plating * 2) as f32 * unit_scale,
            ));
            let item = Item2d::Csg(Box::new(LayerItem2d::new(Arc::new(outer_seg), vec![Arc::new(inner_seg)])));
            let hits = Builder::intersecting(&self.containers.antioutline, &item.bbox());
            (item, hits)
        };
        let mut object_b: Vec<Arc<Object2dTraced>> = Builder::intersecting(&self.containers.th_ids, &item_a.bbox()).into_iter().filter(|hole| item_a.intersects(&hole.bbox)).collect();
        object_b.extend(anti_outline_hits);
        let item = if object_b.is_empty() { item_a } else { Item2d::Csg(Box::new(LayerItem2d::from_item(item_a, object_b))) };
        let copper = &self.materials.copper;
        self.add_layer_item(item, top_z, bot_z, &copper, rgb(adapter.copper_color));
        if is_round_hole {
            let sides = [(&pad.padstack.front_post_machining, front_depth, top_z + front_depth, true), (&pad.padstack.back_post_machining, back_depth, bot_z - back_depth, false)];
            for (machining, depth, surface_z, is_front) in sides {
                self.add_post_machining_plating(machining, depth, surface_z, is_front, hole_center, hole_inner_radius);
            }
        }
    }

    fn backfill_post_machine(&mut self) {
        let adapter = self.adapter;
        let unit_scale = adapter.biu_to_3d_units as f32;
        let plating_3du = adapter.hole_plating_thickness() as f32 * unit_scale;
        let board_z_top = adapter.layer_bottom_z_pos(F_CU);
        let board_z_bot = adapter.layer_bottom_z_pos(B_CU);
        let board = &adapter.board;
        for track in &board.tracks {
            let BoardTrack::Via(via) = track else { continue };
            let hole_inner_radius = via.drill_value(&board.legacy, board.net_name(via.net)) as f32 * unit_scale / 2.0;
            let hole_outer_radius = hole_inner_radius + plating_3du;
            let center = [via.pos.x as f32 * unit_scale, -(via.pos.y as f32) * unit_scale];
            let (top_layer, bottom_layer) = via.layer_pair();
            let via_z_top = adapter.layer_bottom_z_pos(top_layer);
            let via_z_bot = adapter.layer_bottom_z_pos(bottom_layer);
            let secondary = &via.padstack.secondary_drill;
            if secondary.size.x > 0 && secondary.start.0 >= 0 && secondary.end.0 >= 0 {
                let backdrill_radius = secondary.size.x as f32 * 0.5 * unit_scale;
                if backdrill_radius > hole_outer_radius {
                    let secondary_end_z = adapter.layer_bottom_z_pos(secondary.end);
                    let (plug_z_top, plug_z_bot) = if secondary.start == F_CU { (secondary_end_z, via_z_bot) } else { (via_z_top, secondary_end_z) };
                    if plug_z_top > plug_z_bot {
                        self.add_plug_ring(center, hole_outer_radius, backdrill_radius, plug_z_bot, plug_z_top);
                    }
                }
            }
            self.add_post_machining_plugs(center, hole_outer_radius, via_z_top, via_z_bot, &via.padstack.front_post_machining, &via.padstack.back_post_machining);
        }
        for footprint in &board.footprints {
            for pad in &footprint.pads {
                if pad.attribute == PadAttrib::Npth || pad.padstack.drill.size.x <= 0 || pad.padstack.drill.size.y <= 0 || pad.padstack.drill.shape != DrillShape::Circle {
                    continue;
                }
                let center = [pad.pos.x as f32 * unit_scale, -(pad.pos.y as f32) * unit_scale];
                let hole_outer_radius = pad.padstack.drill.size.x as f32 * 0.5 * unit_scale + plating_3du;
                self.add_post_machining_plugs(center, hole_outer_radius, board_z_top, board_z_bot, &pad.padstack.front_post_machining, &pad.padstack.back_post_machining);
            }
        }
    }

    fn add_plug_ring(&mut self, center: [f32; 2], inner_radius: f32, outer_radius: f32, z_min: f32, z_max: f32) {
        let ring = Object2dTraced::from_object(&Object2d::Ring { center, inner_radius, outer_radius });
        let epoxy = &self.materials.epoxy_board;
        let color = rgb(self.adapter.board_body_color);
        self.add_layer_item(Item2d::Single(Arc::new(ring)), z_min, z_max, &epoxy, color);
    }

    fn add_plug_cone(&mut self, center: [f32; 2], z_min: f32, z_max: f32, radius_min: f32, radius_max: f32) {
        let mut cone = TruncatedCone::object(center, z_min, z_max, radius_min, radius_max);
        cone.set_material(self.materials.epoxy_board.clone());
        cone.set_color(convert_srgb_to_linear(rgb(self.adapter.board_body_color)));
        self.objects.add(cone);
    }

    fn countersink_inner_height(machining: &PostMachining, radial_diff: f32, total_height: f32) -> f32 {
        let angle_rad = (machining.angle as f32 / 10.0 * std::f32::consts::PI / 180.0).max(0.01);
        (radial_diff / angle_rad.tan()).min(total_height)
    }

    fn add_post_machining_plugs(&mut self, center: [f32; 2], hole_outer_radius: f32, z_top: f32, z_bot: f32, front: &PostMachining, back: &PostMachining) {
        let unit_scale = self.adapter.biu_to_3d_units as f32;
        if let Some(mode) = front.mode {
            let radius = front.size as f32 * 0.5 * unit_scale;
            let depth = front.depth as f32 * unit_scale;
            if radius > hole_outer_radius && depth > 0.0 {
                let pm_bottom_z = z_top - depth;
                if pm_bottom_z > z_bot {
                    if mode == PostMachiningMode::Countersink {
                        let inner_height = Builder::countersink_inner_height(front, radius - hole_outer_radius, pm_bottom_z - z_bot);
                        let z_inner_top = z_bot + inner_height;
                        self.add_plug_cone(center, z_inner_top, pm_bottom_z, hole_outer_radius, radius);
                        if z_inner_top > z_bot {
                            self.add_plug_ring(center, hole_outer_radius, radius, z_bot, z_inner_top);
                        }
                    } else {
                        self.add_plug_ring(center, hole_outer_radius, radius, z_bot, pm_bottom_z);
                    }
                }
            }
        }
        if let Some(mode) = back.mode {
            let radius = back.size as f32 * 0.5 * unit_scale;
            let depth = back.depth as f32 * unit_scale;
            if radius > hole_outer_radius && depth > 0.0 {
                let pm_top_z = z_bot + depth;
                if z_top > pm_top_z {
                    if mode == PostMachiningMode::Countersink {
                        let inner_height = Builder::countersink_inner_height(back, radius - hole_outer_radius, z_top - pm_top_z);
                        let z_inner_bot = z_top - inner_height;
                        self.add_plug_cone(center, pm_top_z, z_inner_bot, radius, hole_outer_radius);
                        if z_inner_bot < z_top {
                            self.add_plug_ring(center, hole_outer_radius, radius, z_inner_bot, z_top);
                        }
                    } else {
                        self.add_plug_ring(center, hole_outer_radius, radius, pm_top_z, z_top);
                    }
                }
            }
        }
    }

    fn add_pads_and_vias(&mut self) {
        let adapter = self.adapter;
        for track in &adapter.board.tracks {
            if let BoardTrack::Via(via) = track {
                self.insert_hole_via(via);
            }
        }
        for footprint in &adapter.board.footprints {
            for pad in &footprint.pads {
                if pad.attribute != PadAttrib::Npth {
                    self.insert_hole_pad(pad);
                }
            }
        }
    }
}

fn next_up(value: f32) -> f32 {
    super::fastmath::next_float_up(value)
}

fn next_down(value: f32) -> f32 {
    super::fastmath::next_float_down(value)
}

fn board_bounding_box_poly(adapter: &BoardAdapter) -> ShapePolySet {
    let mut bbox = compute_bounding_box(&adapter.board, &BoardVisibility::default(), false, false);
    if bbox.width() == 0 || bbox.height() == 0 {
        bbox = compute_bounding_box(&adapter.board, &BoardVisibility::default(), false, true);
    }
    if bbox.width() == 0 || bbox.height() == 0 {
        bbox.inflate_by(mm_to_iu(1.0));
    }
    let (inflate_x, inflate_y) = ((bbox.width() / 10) as i32, (bbox.height() / 10) as i32);
    bbox.inflate(inflate_x, inflate_y);
    let (origin, end) = (bbox.origin(), bbox.end());
    let chain = ShapeLineChain::from_points(&[origin, V2::new(origin.x, end.y), end, V2::new(end.x, origin.y)], true);
    let mut outline = ShapePolySet::new();
    outline.add_outline(&chain);
    outline
}

fn containers_of(adapter: &BoardAdapter) -> Containers {
    let layers = &adapter.layers;
    let to_bvh = |objects: &Vec<Object2d>| bvh(objects);
    let no_runs = ItemRuns::default();
    Containers {
        layer_map: layers.layer_map.par_iter().map(|(layer, objects)| (*layer, tagged_bvh(objects, layers.layer_item_runs.get(layer).unwrap_or(&no_runs)))).collect(),
        layer_hole_map: layers.layer_hole_map.par_iter().map(|(layer, objects)| (*layer, to_bvh(objects))).collect(),
        th_ods: bvh(&layers.th_ods),
        th_ids: bvh(&layers.th_ids),
        via_annuli: bvh(&layers.via_annuli),
        front_counterbore_cutouts: bvh(&layers.front_counterbore_cutouts),
        back_counterbore_cutouts: bvh(&layers.back_counterbore_cutouts),
        front_countersink_cutouts: bvh(&layers.front_countersink_cutouts),
        back_countersink_cutouts: bvh(&layers.back_countersink_cutouts),
        backdrill_cutouts: bvh(&layers.backdrill_cutouts),
        tertiary_drill_cutouts: bvh(&layers.tertiary_drill_cutouts),
        plated_pads_front: layers.plated_pads_front.as_ref().map(|objects| bvh(objects)),
        plated_pads_back: layers.plated_pads_back.as_ref().map(|objects| bvh(objects)),
        antioutline: BvhContainer2d::new(),
        outline: Vec::new(),
    }
}

fn model_materials(adapter: &BoardAdapter, materials: &RaytraceMaterials, model: &kelvin_engine::pcb::model3d::s3d_model::S3dModel) -> Vec<Arc<Material>> {
    let material_mode = MaterialMode::from_setting(adapter.cfg.render_material_mode);
    model
        .materials
        .iter()
        .map(|material| {
            if material_mode != MaterialMode::Normal {
                return Arc::new(Material::new([0.2; 3], [0.0; 3], [0.0; 3], 0.0, 0.0, 0.0, &materials.defaults));
            }
            let mut reflection_factor = 0.0;
            if (material.shininess - 0.35) > f32::EPSILON {
                reflection_factor = ((material.shininess - 0.35).sqrt() * 0.40 - 0.05).max(0.0).min(0.5);
            }
            let mut blinn = Material::new(
                convert_srgb_to_linear(material.ambient),
                convert_srgb_to_linear(material.emissive),
                convert_srgb_to_linear(material.specular),
                material.shininess * 180.0,
                material.transparency,
                reflection_factor,
                &materials.defaults,
            );
            if adapter.cfg.render_raytrace_procedural_textures {
                let [diffuse_r, diffuse_g, diffuse_b] = material.diffuse;
                let gray = diffuse_r * 0.2126 + diffuse_g * 0.7152 + diffuse_b * 0.0722;
                let (rg, bg, rb) = ((diffuse_r - diffuse_g).abs(), (diffuse_b - diffuse_g).abs(), (diffuse_r - diffuse_b).abs());
                let generator: Option<&MaterialGenerator> = if gray < 0.3 && material.shininess < 0.36 && material.transparency == 0.0 && rg < 0.15 && bg < 0.15 && rb < 0.15 {
                    materials.plastic.as_ref()
                } else if gray > 0.3 && material.shininess < 0.30 && material.transparency == 0.0 && (rg > 0.25 || bg > 0.25 || rb > 0.25) {
                    materials.shiny_plastic.as_ref()
                } else if gray > 0.6 && material.shininess > 0.35 && material.transparency == 0.0 && rg < 0.40 && bg < 0.40 && rb < 0.40 {
                    materials.brushed_metal.as_ref()
                } else {
                    None
                };
                blinn.generator = generator.cloned();
            }
            Arc::new(blinn)
        })
        .collect()
}

fn transform_point(matrix: &Mat4, v: Vec3) -> Vec3 {
    let out = glm::mul_vec4(matrix, [v[0], v[1], v[2], 1.0]);
    [out[0], out[1], out[2]]
}

fn transform_normal(normal_matrix: &[[f32; 4]; 3], n: Vec3) -> Vec3 {
    let mut out = [0.0; 3];
    for (column, value) in normal_matrix.iter().zip(n) {
        for axis in 0..3 {
            out[axis] += column[axis] * value;
        }
    }
    glm::normalize(out)
}

fn load_3d_models(builder: &mut Builder, cache: &mut ModelCache) {
    let adapter = builder.adapter;
    let render = &adapter.cfg;
    if !render.render_show_footprints_normal && !render.render_show_footprints_insert && !render.render_show_footprints_virtual {
        return;
    }
    let material_mode = MaterialMode::from_setting(render.render_material_mode);
    let mut material_map: HashMap<PathBuf, Vec<Arc<Material>>> = HashMap::new();
    let biu = adapter.biu_to_3d_units;
    let origins: Vec<ModelOrigin> = adapter.board.footprints.iter().map(|footprint| cache.origin(&adapter.board, footprint)).collect();
    let shown: Vec<bool> = adapter.board.footprints.iter().map(|footprint| !footprint.models.is_empty() && adapter.is_footprint_shown(footprint)).collect();
    let requests: Vec<(&str, &ModelOrigin)> = adapter
        .board
        .footprints
        .iter()
        .zip(&origins)
        .zip(&shown)
        .filter(|(_, shown)| **shown)
        .flat_map(|((footprint, origin), _)| footprint.models.iter().filter(|model| model.show && !model.filename.is_empty()).map(move |model| (model.filename.as_str(), origin)))
        .collect();
    let resolved = cache.preload_resolved(&requests);
    let mut resolved = resolved.into_iter();
    let mut shown_models: Vec<(usize, Vec<(&Model3d, PathBuf)>)> = Vec::new();
    for (footprint_index, footprint) in adapter.board.footprints.iter().enumerate() {
        if !shown[footprint_index] {
            continue;
        }
        let mut models = Vec::new();
        for model in footprint.models.iter().filter(|model| model.show && !model.filename.is_empty()) {
            let Some((full, mod_time)) = resolved.next().flatten() else { continue };
            let Some(loaded) = cache.resolved_model(&full, mod_time) else { continue };
            material_map.entry(full.clone()).or_insert_with(|| model_materials(adapter, builder.materials, loaded));
            models.push((model, full));
        }
        shown_models.push((footprint_index, models));
    }
    let cache: &ModelCache = cache;
    let footprint_triangles: Vec<Vec<Object3d>> = shown_models
        .par_iter()
        .map(|(footprint_index, models)| {
            let footprint_index = *footprint_index;
            let footprint = &adapter.board.footprints[footprint_index];
            let mut triangles = Vec::new();
            let zpos = adapter.footprint_z_pos(footprint.is_flipped());
            let mut fp_matrix = glm::translation([(f64::from(footprint.pos.x) * biu) as f32, (f64::from(-footprint.pos.y) * biu) as f32, zpos]);
            if !footprint.orient.is_zero() {
                fp_matrix = glm::rotate(&fp_matrix, footprint.orient.as_radians() as f32, [0.0, 0.0, 1.0]);
            }
            if footprint.is_flipped() {
                fp_matrix = glm::rotate(&fp_matrix, std::f32::consts::PI, [0.0, 1.0, 0.0]);
                fp_matrix = glm::rotate(&fp_matrix, std::f32::consts::PI, [0.0, 0.0, 1.0]);
            }
            let modelunit_to_3d_units_factor = (biu * IU_PER_MM) as f32;
            fp_matrix = glm::scale_matrix(&fp_matrix, [modelunit_to_3d_units_factor; 3]);
            for (model, full) in models {
                let Some(loaded) = cache.loaded_model(full) else { continue };
                let [offset, rotation, scale] = [model.offset, model.rotation, model.scale].map(|v| v.map(|x| x as f32));
                let mut model_matrix = glm::translate(&fp_matrix, offset);
                model_matrix = glm::rotate(&model_matrix, -(rotation[2] / 180.0) * std::f32::consts::PI, [0.0, 0.0, 1.0]);
                model_matrix = glm::rotate(&model_matrix, -(rotation[1] / 180.0) * std::f32::consts::PI, [0.0, 1.0, 0.0]);
                model_matrix = glm::rotate(&model_matrix, -(rotation[0] / 180.0) * std::f32::consts::PI, [1.0, 0.0, 0.0]);
                model_matrix = glm::scale_matrix(&model_matrix, scale);
                let opacity = (model.opacity as f32).min(1.0).max(0.0);
                let blinn_materials = &material_map[full];
                let normal_matrix = glm::inverse_transpose3(&model_matrix);
                for mesh in &loaded.meshes {
                    if mesh.face_idx.is_empty() || mesh.positions.is_empty() || mesh.face_idx.len() % 3 != 0 || (mesh.material_idx as usize) >= loaded.materials.len() {
                        continue;
                    }
                    let blinn = &blinn_materials[mesh.material_idx as usize];
                    let fp_transparency = 1.0 - ((1.0 - blinn.transparency) * opacity);
                    let vertex_count = mesh.positions.len() as u32;
                    for face in mesh.face_idx.chunks_exact(3) {
                        let (idx0, idx1, idx2) = (face[0], face[1], face[2]);
                        if idx0 >= vertex_count || idx1 >= vertex_count || idx2 >= vertex_count {
                            continue;
                        }
                        let (i0, i1, i2) = (idx0 as usize, idx1 as usize, idx2 as usize);
                        let vt = [transform_point(&model_matrix, mesh.positions[i0]), transform_point(&model_matrix, mesh.positions[i1]), transform_point(&model_matrix, mesh.positions[i2])];
                        let [nt_x, nt_y, nt_z] = [transform_normal(&normal_matrix, mesh.normals[i0]), transform_normal(&normal_matrix, mesh.normals[i1]), transform_normal(&normal_matrix, mesh.normals[i2])];
                        let mut triangle = Triangle::object_with_vertex_normals(vt[0], vt[2], vt[1], nt_x, nt_z, nt_y);
                        triangle.board_item = Some(BoardItemRef::Footprint(footprint_index as u32));
                        triangle.set_material(blinn.clone());
                        triangle.model_transparency = fp_transparency;
                        let to_linear = |color: Vec3| {
                            if material_mode == MaterialMode::CadMode {
                                convert_srgb_to_linear(material_diffuse_to_color_cad(color))
                            } else {
                                convert_srgb_to_linear(color)
                            }
                        };
                        if let Shape3d::Triangle(shape) = &mut triangle.shape {
                            match &mesh.colors {
                                None => shape.set_color(to_linear(loaded.materials[mesh.material_idx as usize].diffuse)),
                                Some(colors) => shape.set_vertex_colors(to_linear(colors[i0]), to_linear(colors[i1]), to_linear(colors[i2])),
                            }
                        }
                        triangles.push(triangle);
                    }
                }
            }
            triangles
        })
        .collect();
    builder.objects.objects.reserve(footprint_triangles.iter().map(Vec::len).sum());
    let extruded = (0..adapter.board.footprints.len()).flat_map(|index| raytrace_triangles(adapter, builder.materials, index));
    for triangle in footprint_triangles.into_iter().flatten().chain(extruded) {
        builder.objects.add(triangle);
    }
}

fn add_floor(builder: &mut Builder) {
    let adapter = builder.adapter;
    if !adapter.cfg.render_raytrace_backfloor {
        return;
    }
    let Bbox3d { min, max } = adapter.board_bounding_box;
    let mut board_bbox = BoundingBox3d::new(min, max);
    if !board_bbox.is_initialized() {
        return;
    }
    board_bbox.scale(3.0);
    if builder.objects.objects.is_empty() {
        return;
    }
    let mut container_bbox = builder.objects.bbox;
    container_bbox.scale(1.3);
    let center_bbox = container_bbox.center();
    let min_z = container_bbox.min[2].min(board_bbox.min[2]);
    let v1 = [-RANGE_SCALE_3D * 4.0 + center_bbox[0], -RANGE_SCALE_3D * 4.0 + center_bbox[1], min_z + 0.0];
    let v3 = [RANGE_SCALE_3D * 4.0 + center_bbox[0], RANGE_SCALE_3D * 4.0 + center_bbox[1], min_z + 0.0];
    let v2 = [v1[0], v3[1], v1[2]];
    let v4 = [v3[0], v1[1], v1[2]];
    let floor_color = convert_srgb_to_linear(rgb(adapter.bg_color_top));
    let floor = &builder.materials.floor;
    let max_z = container_bbox.max[2].max(board_bbox.max[2]);
    let v5 = [v1[0], v1[1], max_z];
    let v6 = [v2[0], v2[1], max_z];
    let v7 = [v3[0], v3[1], max_z];
    let v8 = [v4[0], v4[1], max_z];
    for (a, b, c) in [(v1, v2, v3), (v3, v4, v1), (v7, v6, v5), (v5, v8, v7)] {
        let mut triangle = Triangle::object(a, b, c);
        triangle.set_material(floor.clone());
        triangle.set_color(floor_color);
        builder.objects.add(triangle);
    }
}

fn create_lights(adapter: &BoardAdapter) -> (Vec<Light>, Option<usize>) {
    let cfg = &adapter.cfg;
    let is_color_zero = |c: Vec3| c[0] < 1.0 / 255.0 && c[1] < 1.0 / 255.0 && c[2] < 1.0 / 255.0;
    let camera_light_color = color3(&cfg.render_raytrace_light_color_camera);
    let top_light_color = color3(&cfg.render_raytrace_light_color_top);
    let bottom_light_color = color3(&cfg.render_raytrace_light_color_bottom);
    let mut lights = Vec::new();
    let mut camera_light = Light::directional([0.0, 0.0, 0.0], camera_light_color);
    camera_light.cast_shadow = false;
    let mut camera_light_index = None;
    if !is_color_zero(camera_light_color) {
        camera_light_index = Some(0);
        lights.push(camera_light);
    }
    let board_center = BoundingBox3d::new(adapter.board_bounding_box.min, adapter.board_bounding_box.max).center();
    if !is_color_zero(top_light_color) {
        lights.push(Light::point([board_center[0], board_center[1], RANGE_SCALE_3D * 2.0], top_light_color));
    }
    if !is_color_zero(bottom_light_color) {
        lights.push(Light::point([board_center[0], board_center[1], -RANGE_SCALE_3D * 2.0], bottom_light_color));
    }
    for (index, color) in cfg.render_raytrace_light_color.iter().enumerate() {
        let light_color = color3(color);
        if is_color_zero(light_color) {
            continue;
        }
        let elevation = (cfg.render_raytrace_light_elevation[index] as f32 + 90.0) / 180.0;
        let azimuth = cfg.render_raytrace_light_azimuth[index] as f32 / 180.0;
        let sc: Sfvec2f = [elevation.clamp(0.0, 1.0), azimuth.clamp(0.0, 2.0)];
        lights.push(Light::directional(spherical_to_cartesian(std::f32::consts::PI * sc[0], std::f32::consts::PI * sc[1]), light_color));
    }
    (lights, camera_light_index)
}

const MIN_DISTANCE_IU: f32 = 4.0 * IU_PER_MM as f32;

fn set_zoom_range(container: &Container3d, adapter: &BoardAdapter, camera: &mut TrackBall) {
    let ratio = (container.bbox.get_max_dimension() / RANGE_SCALE_3D).max(1.0);
    let mut max_zoom = DEFAULT_MAX_ZOOM * ratio;
    let mut min_zoom = (f64::from(MIN_DISTANCE_IU) * adapter.biu_to_3d_units / -f64::from(camera.camera_pos_init[2])) as f32;
    if min_zoom > max_zoom {
        std::mem::swap(&mut min_zoom, &mut max_zoom);
    }
    let zoom_ratio = max_zoom / min_zoom;
    let mut steps = 3 * 3;
    steps -= (zoom_ratio.ln() / 1.26f32.ln()).ceil() as i32;
    steps = steps.max(0);
    let increased_zoom = 1.26f32.powi(steps / 2);
    max_zoom *= increased_zoom;
    min_zoom /= increased_zoom;
    if steps & 1 != 0 {
        min_zoom /= 1.26;
    }
    min_zoom = min_zoom.min(1.0);
    camera.max_zoom = max_zoom;
    camera.min_zoom = min_zoom;
}

pub fn reload(adapter: &BoardAdapter, cache: &mut ModelCache, camera: &mut TrackBall) -> RaytraceScene {
    camera.set_board_look_at_pos(adapter.board_center);
    let materials = setup_materials(adapter);
    let bevel_thickness_3du = (f64::from(mm_to_iu(30.0 / 1000.0)) * adapter.biu_to_3d_units) as f32;
    let layer_flags = adapter.visible_layers();
    let mut containers = containers_of(adapter);
    let biu = adapter.biu_to_3d_units as f32;
    if adapter.board_poly.outline_count() > 0 {
        let div_factor = if adapter.layers.via_count > 0 {
            adapter.layers.average_via_hole_diameter * 18.0
        } else if adapter.layers.hole_count > 0 {
            adapter.layers.average_hole_diameter * 8.0
        } else {
            0.0
        };
        let mut board_poly_copy = adapter.board_poly.clone();
        let mut antiboard_poly = board_bounding_box_poly(adapter);
        antiboard_poly.boolean_subtract(&board_poly_copy);
        antiboard_poly.fracture(true);
        let mut antioutline = Vec::new();
        for index in 0..antiboard_poly.outline_count() {
            convert_polygon_to_blocks(&antiboard_poly, &mut antioutline, biu, -1.0, index);
        }
        for object in antioutline {
            containers.antioutline.add(object);
        }
        containers.antioutline.build_bvh();
        board_poly_copy.fracture(true);
        let mut outline = Vec::new();
        for index in 0..board_poly_copy.outline_count() {
            convert_polygon_to_blocks(&board_poly_copy, &mut outline, biu, div_factor, index);
        }
        containers.outline = outline.into_iter().map(Arc::new).collect();
    }
    let mut builder = Builder { adapter, materials: &materials, containers, objects: Container3d::new(), bevel_thickness_3du };
    if layer_flags.test(LAYER_3D_BOARD) && !builder.containers.outline.is_empty() {
        builder.create_board_body();
    }
    builder.create_layers();
    if adapter.differentiate_plated_copper() {
        let copper = &materials.copper;
        let copper_color = rgb(adapter.copper_color);
        if let Some(container) = builder.containers.plated_pads_front.take() {
            let offset = adapter.front_copper_thickness_3du * 0.1;
            builder.create_items_from_container(&container, F_CU, &copper, copper_color, offset);
        }
        if let Some(container) = builder.containers.plated_pads_back.take() {
            let offset = -adapter.back_copper_thickness_3du * 0.1;
            builder.create_items_from_container(&container, B_CU, &copper, copper_color, offset);
        }
    }
    builder.create_mask_layers(layer_flags.test(LAYER_3D_SOLDERMASK_TOP), layer_flags.test(LAYER_3D_SOLDERMASK_BOTTOM));
    builder.add_pads_and_vias();
    load_3d_models(&mut builder, cache);
    add_floor(&mut builder);
    let (lights, camera_light) = create_lights(adapter);
    let container = builder.objects;
    if !container.objects.is_empty() {
        set_zoom_range(&container, adapter, camera);
    }
    let accelerator = BvhPbrt::new(&container);
    RaytraceScene { container, accelerator, lights, camera_light, non_copper_layer_thickness: adapter.non_copper_layer_thickness_3du, materials }
}
