// Port of KiCad 10.0.8 3d-viewer/3d_rendering/opengl/create_scene.cpp.

use super::extruded::{extruded_key, extruded_model};
use crate::model3d::glm::at_height;
use std::collections::BTreeMap;

use kelvin_engine::geom::convert_basic_shapes_to_polygon::transform_circle_to_polygon;
use kelvin_engine::geom::shape::ErrorLoc;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::footprint_hull::transform_hole_to_polygon;
use kelvin_engine::pcb::layer::*;
use kelvin_engine::pcb::model3d::cache::ModelCache;
use kelvin_engine::pcb::model3d::resolver::model_key;
use kelvin_engine::pcb::model3d::viewer::board_adapter::BoardAdapter;
use kelvin_engine::pcb::model3d::viewer::brd_items::has_hole;
use kelvin_engine::pcb::model3d::viewer::object_2d::{convert_polygon_to_triangles, Object2d, RoundSegment2d, Sfvec2f};
use kelvin_engine::pcb::pad::PadAttrib;
use kelvin_engine::pcb::track::{BoardTrack, ViaType};

use super::camera::TrackBall;
use super::circle_texture::SIZE_OF_CIRCLE_TEXTURE;
use super::grid::{generate_3d_grid, grid_size_mm, LineSegment};
use super::layer_triangles::{HoleIndex, RenderList, TriangleDisplayList};
use super::model_3d::{MaterialMode, Model3d};
use super::post_machining::{append_via_barrels, backfill_post_machine, layer_z_pos};

#[derive(Debug, Clone, Default)]
pub struct OpenglScene {
    pub board: Option<RenderList>,
    pub anti_board: Option<RenderList>,
    pub board_with_holes: Option<RenderList>,
    pub post_machine_plugs: Option<RenderList>,
    pub outer_through_holes: Option<RenderList>,
    pub outer_via_through_holes: Option<RenderList>,
    pub outer_through_hole_rings: Option<RenderList>,
    pub outer_layer_holes: BTreeMap<PcbLayerId, Option<RenderList>>,
    pub inner_layer_holes: BTreeMap<PcbLayerId, Option<RenderList>>,
    pub layers: BTreeMap<PcbLayerId, RenderList>,
    pub plated_pads_front: Option<RenderList>,
    pub plated_pads_back: Option<RenderList>,
    pub offboard_pads_front: Option<RenderList>,
    pub offboard_pads_back: Option<RenderList>,
    pub microvia_holes: Option<RenderList>,
    pub pad_holes: Option<RenderList>,
    pub via_front_cover: Option<RenderList>,
    pub via_back_cover: Option<RenderList>,
    pub models: BTreeMap<String, Model3d>,
    pub grids: Vec<Vec<LineSegment>>,
}

pub(crate) fn is_physical_layer(layer: PcbLayerId) -> bool {
    layer.is_copper() || matches!(layer, F_SILKS | B_SILKS | F_MASK | B_MASK | F_ADHES | B_ADHES | F_PASTE | B_PASTE)
}

fn add_top_and_bottom_triangles(dst: &mut TriangleDisplayList, v0: Sfvec2f, v1: Sfvec2f, v2: Sfvec2f, top: f32, bot: f32) {
    dst.layer_bot_triangles.add_triangle(at_height(v0, bot), at_height(v1, bot), at_height(v2, bot));
    dst.layer_top_triangles.add_triangle(at_height(v2, top), at_height(v1, top), at_height(v0, top));
}

fn add_filled_circle(dst: &mut TriangleDisplayList, center: Sfvec2f, radius: f32, z_top: f32, z_bot: f32) {
    let radius = radius * 2.0;
    let texture_factor = (8.0 / SIZE_OF_CIRCLE_TEXTURE as f32) + 1.0;
    let f = (2.0f32.sqrt() / 2.0) * radius * texture_factor;
    let [x, y] = center;
    dst.layer_top_segment_ends.add_triangle([x + f, y, z_top], [x - f, y, z_top], [x, y - f, z_top]);
    dst.layer_top_segment_ends.add_triangle([x - f, y, z_top], [x + f, y, z_top], [x, y + f, z_top]);
    dst.layer_bot_segment_ends.add_triangle([x - f, y, z_bot], [x + f, y, z_bot], [x, y - f, z_bot]);
    dst.layer_bot_segment_ends.add_triangle([x + f, y, z_bot], [x - f, y, z_bot], [x, y + f, z_bot]);
}

pub(super) fn generate_ring(center: Sfvec2f, inner_radius: f32, outer_radius: f32, nr_sides_per_circle: u32, invert_order: bool) -> (Vec<Sfvec2f>, Vec<Sfvec2f>) {
    let mut inner = Vec::with_capacity(nr_sides_per_circle as usize + 2);
    let mut outer = Vec::with_capacity(nr_sides_per_circle as usize + 2);
    let delta = 3600 / nr_sides_per_circle as i32;
    let mut ii = 0;
    while ii < 3600 {
        let angle = (if invert_order { 3600 - ii } else { ii }) as f32 * 2.0 * std::f32::consts::PI / 3600.0;
        let [rotated_dir_x, rotated_dir_y] = [angle.cos(), angle.sin()];
        inner.push([center[0] + rotated_dir_x * inner_radius, center[1] + rotated_dir_y * inner_radius]);
        outer.push([center[0] + rotated_dir_x * outer_radius, center[1] + rotated_dir_y * outer_radius]);
        ii += delta;
    }
    inner.push(inner[0]);
    outer.push(outer[0]);
    (inner, outer)
}

fn add_ring_quads(dst: &mut TriangleDisplayList, inner: &[Sfvec2f], outer: &[Sfvec2f], z_top: f32, z_bot: f32) {
    for i in 0..inner.len() - 1 {
        let (vi0, vi1, vo0, vo1) = (inner[i], inner[i + 1], outer[i], outer[i + 1]);
        dst.layer_top_triangles.add_quad(at_height(vi1, z_top), at_height(vi0, z_top), at_height(vo0, z_top), at_height(vo1, z_top));
        dst.layer_bot_triangles.add_quad(at_height(vi1, z_bot), at_height(vo1, z_bot), at_height(vo0, z_bot), at_height(vi0, z_bot));
    }
}

fn add_round_segment(dst: &mut TriangleDisplayList, seg: &RoundSegment2d, z_top: f32, z_bot: f32) {
    let (left_start, left_end, left_dir) = (seg.left_start, seg.left_end, seg.left_dir);
    let (right_start, right_end, right_dir) = (seg.right_start, seg.right_end, seg.right_dir);
    let radius = seg.radius;
    let (start, end) = (seg.start, seg.end);
    let texture_factor = (12.0 / SIZE_OF_CIRCLE_TEXTURE as f32) + 1.0;
    let texture_factor_f = (6.0 / SIZE_OF_CIRCLE_TEXTURE as f32) + 1.0;
    let radius_of_the_square = (seg.radius_squared * 2.0).sqrt();
    let radius_triangle_factor = (radius_of_the_square - radius) / radius;
    let factor_s = [-right_dir[1] * radius * radius_triangle_factor, right_dir[0] * radius * radius_triangle_factor];
    let factor_e = [-left_dir[1] * radius * radius_triangle_factor, left_dir[0] * radius * radius_triangle_factor];
    let sqrt2 = 2.0f32.sqrt();
    let a = |p: Sfvec2f, f: Sfvec2f, z: f32| [p[0] + texture_factor * f[0], p[1] + texture_factor * f[1], z];
    let tip = |p: Sfvec2f, dir: Sfvec2f, z: f32| {
        [p[0] - texture_factor_f * dir[0] * radius * sqrt2, p[1] - texture_factor_f * dir[1] * radius * sqrt2, z]
    };
    dst.layer_top_segment_ends.add_triangle(a(right_end, factor_s, z_top), a(left_start, factor_e, z_top), tip(start, left_dir, z_top));
    dst.layer_top_segment_ends.add_triangle(a(left_end, factor_e, z_top), a(right_start, factor_s, z_top), tip(end, right_dir, z_top));
    dst.layer_bot_segment_ends.add_triangle(a(left_start, factor_e, z_bot), a(right_end, factor_s, z_bot), tip(start, left_dir, z_bot));
    dst.layer_bot_segment_ends.add_triangle(a(right_start, factor_s, z_bot), a(left_end, factor_e, z_bot), tip(end, right_dir, z_bot));
    let p = |v: Sfvec2f, z: f32| at_height(v, z);
    dst.layer_top_triangles.add_quad(p(right_end, z_top), p(right_start, z_top), p(left_end, z_top), p(left_start, z_top));
    dst.layer_bot_triangles.add_quad(p(right_end, z_bot), p(left_start, z_bot), p(left_end, z_bot), p(right_start, z_bot));
}

pub(super) fn generate_cylinder(dst: &mut TriangleDisplayList, center: Sfvec2f, inner_radius: f32, outer_radius: f32, z_top: f32, z_bot: f32, nr_sides: u32) {
    let (inner, outer) = generate_ring(center, inner_radius, outer_radius, nr_sides, false);
    add_ring_quads(dst, &inner, &outer, z_top, z_bot);
    dst.add_to_middle_contours_points(&outer, z_bot, z_top, true, None);
    dst.add_to_middle_contours_points(&inner, z_bot, z_top, false, None);
}

fn generate_disk(dst: &mut TriangleDisplayList, center: Sfvec2f, radius: f32, z: f32, nr_sides: u32, top: bool) {
    let delta = 2.0 * std::f32::consts::PI / nr_sides as f32;
    for i in 0..nr_sides {
        let (a0, a1) = (delta * i as f32, delta * (i + 1) as f32);
        let p0 = [center[0] + a0.cos() * radius, center[1] + a0.sin() * radius, z];
        let p1 = [center[0] + a1.cos() * radius, center[1] + a1.sin() * radius, z];
        let c = at_height(center, z);
        if top {
            dst.layer_top_triangles.add_triangle(p1, p0, c);
        } else {
            dst.layer_bot_triangles.add_triangle(p0, p1, c);
        }
    }
}

fn generate_dimple(dst: &mut TriangleDisplayList, center: Sfvec2f, radius: f32, z: f32, depth: f32, nr_sides: u32, top: bool) {
    let delta = 2.0 * std::f32::consts::PI / nr_sides as f32;
    let c = at_height(center, if top { z - depth } else { z + depth });
    for i in 0..nr_sides {
        let (a0, a1) = (delta * i as f32, delta * (i + 1) as f32);
        let p0 = [center[0] + a0.cos() * radius, center[1] + a0.sin() * radius, z];
        let p1 = [center[0] + a1.cos() * radius, center[1] + a1.sin() * radius, z];
        if top {
            dst.layer_top_triangles.add_triangle(p0, p1, c);
        } else {
            dst.layer_bot_triangles.add_triangle(p1, p0, c);
        }
    }
}

struct SceneBuilder<'a> {
    adapter: &'a BoardAdapter,
}

impl SceneBuilder<'_> {
    fn layer_z_pos(&self, layer: PcbLayerId) -> (f32, f32) {
        layer_z_pos(self.adapter, layer)
    }

    fn add_object_triangles(&self, dst: &mut TriangleDisplayList, object: &Object2d, z_top: f32, z_bot: f32) {
        match object {
            Object2d::FilledCircle { center, radius } => add_filled_circle(dst, *center, *radius, z_top, z_bot),
            Object2d::Polygon4pt([v0, v1, v2, v3]) => {
                add_top_and_bottom_triangles(dst, *v0, *v2, *v1, z_top, z_bot);
                add_top_and_bottom_triangles(dst, *v2, *v0, *v3, z_top, z_bot);
            }
            Object2d::Ring { center, inner_radius, outer_radius } => {
                let segments = self.adapter.circle_segment_count_3du(outer_radius * 2.0);
                let (inner, outer) = generate_ring(*center, *inner_radius, *outer_radius, segments, false);
                add_ring_quads(dst, &inner, &outer, z_top, z_bot);
            }
            Object2d::Triangle([v1, v2, v3]) => add_top_and_bottom_triangles(dst, *v1, *v2, *v3, z_top, z_bot),
            Object2d::RoundSegment(seg) => add_round_segment(dst, seg, z_top, z_bot),
        }
    }

    fn generate_holes(
        &self,
        holes: &[Object2d],
        poly: &ShapePolySet,
        z_top: f32,
        z_bot: f32,
        invert_faces: bool,
        through_holes: Option<&HoleIndex>,
    ) -> Option<RenderList> {
        if holes.is_empty() {
            return None;
        }
        let mut triangles = TriangleDisplayList::default();
        for object in holes {
            match object {
                Object2d::FilledCircle { center, radius } => add_filled_circle(&mut triangles, *center, *radius, z_top, z_bot),
                Object2d::RoundSegment(seg) => add_round_segment(&mut triangles, seg, z_top, z_bot),
                _ => unreachable!("a hole container holds circles and round segments"),
            }
        }
        if poly.outline_count() > 0 {
            triangles.add_to_middle_contours(poly, z_bot, z_top, self.adapter.biu_to_3d_units, invert_faces, through_holes);
        }
        Some(RenderList::new(&triangles, true, z_bot, z_top))
    }

    fn generate_layer_list(
        &self,
        container: Option<&[Object2d]>,
        poly_list: Option<&ShapePolySet>,
        layer: PcbLayerId,
        through_holes: Option<&HoleIndex>,
    ) -> Option<RenderList> {
        let objects = container.filter(|objects| !objects.is_empty())?;
        let (z_top, z_bot) = self.layer_z_pos(layer);
        let mut triangles = TriangleDisplayList::default();
        for object in objects {
            self.add_object_triangles(&mut triangles, object, z_top, z_bot);
        }
        if let Some(poly) = poly_list.filter(|poly| poly.outline_count() > 0) {
            triangles.add_to_middle_contours(poly, z_bot, z_top, self.adapter.biu_to_3d_units, false, through_holes);
        }
        Some(RenderList::new(&triangles, true, z_bot, z_top))
    }

    fn generate_empty_layer_list(&self, layer: PcbLayerId) -> RenderList {
        let (z_top, z_bot) = self.layer_z_pos(layer);
        RenderList::new(&TriangleDisplayList::default(), true, z_bot, z_top)
    }

    fn create_board(&self, board_poly: &ShapePolySet, through_holes: Option<&HoleIndex>) -> Option<RenderList> {
        let mut container = Vec::new();
        let mut poly = board_poly.clone();
        convert_polygon_to_triangles(&mut poly, &mut container, self.adapter.biu_to_3d_units as f32);
        if container.is_empty() {
            return None;
        }
        let (layer_z_top, layer_z_bot) = (1.0, 0.0);
        let mut triangles = TriangleDisplayList::default();
        for object in &container {
            let Object2d::Triangle([v1, v2, v3]) = object else { unreachable!("a triangulation holds triangles") };
            add_top_and_bottom_triangles(&mut triangles, *v1, *v2, *v3, layer_z_top, layer_z_bot);
        }
        if board_poly.outline_count() == 0 {
            return None;
        }
        triangles.add_to_middle_contours(board_poly, layer_z_bot, layer_z_top, self.adapter.biu_to_3d_units, false, through_holes);
        Some(RenderList::new(&triangles, true, layer_z_top, layer_z_top))
    }

    fn vias(&self) -> impl Iterator<Item = &kelvin_engine::pcb::track::Via> {
        self.adapter.board.tracks.iter().filter_map(|track| match track {
            BoardTrack::Via(via) => Some(via),
            BoardTrack::Track(_) => None,
        })
    }

    fn via_drill_value(&self, via: &kelvin_engine::pcb::track::Via) -> i32 {
        let board = &self.adapter.board;
        via.drill_value(&board.legacy, board.net_name(via.net))
    }

    fn generate_via_barrels(&self, plating_thickness_3d: f32, unit_scale: f32) -> Option<RenderList> {
        if self.adapter.layers.via_count == 0 || !self.adapter.cfg.render_show_plated_barrels {
            return None;
        }
        let mut triangles = TriangleDisplayList::default();
        append_via_barrels(self.adapter, &mut triangles, plating_thickness_3d, unit_scale);
        Some(RenderList::new(&triangles, false, 0.0, 0.0))
    }

    fn generate_plated_hole_shells(&self, plating_thickness: i32, unit_scale: f32, anti_board_polys: &ShapePolySet) -> Option<RenderList> {
        let layers = &self.adapter.layers;
        if layers.hole_count == 0 && layers.via_count == 0 {
            return None;
        }
        let max_error = self.adapter.max_error();
        let mut tht_outer_holes_poly = ShapePolySet::new();
        let mut tht_inner_holes_poly = ShapePolySet::new();
        let mut capped_outer_vias_poly = ShapePolySet::new();
        let mut capped_inner_vias_poly = ShapePolySet::new();
        for via in self.vias() {
            if via.via_type == ViaType::Through {
                let capped = via.padstack.drill.is_capped == Some(true);
                let drill = via.padstack.drill.size.x;
                transform_circle_to_polygon(if capped { &mut capped_outer_vias_poly } else { &mut tht_outer_holes_poly }, via.pos, drill / 2 + plating_thickness, max_error, ErrorLoc::Inside);
                transform_circle_to_polygon(if capped { &mut capped_inner_vias_poly } else { &mut tht_inner_holes_poly }, via.pos, drill / 2, max_error, ErrorLoc::Inside);
            }
        }
        for footprint in &self.adapter.board.footprints {
            for pad in &footprint.pads {
                if pad.attribute != PadAttrib::Npth {
                    if !has_hole(pad) {
                        continue;
                    }
                    transform_hole_to_polygon(pad, &mut tht_outer_holes_poly, plating_thickness, max_error, ErrorLoc::Inside);
                    transform_hole_to_polygon(pad, &mut tht_inner_holes_poly, 0, max_error, ErrorLoc::Inside);
                }
            }
        }
        tht_outer_holes_poly.boolean_subtract(&tht_inner_holes_poly);
        tht_outer_holes_poly.boolean_subtract(anti_board_polys);
        tht_outer_holes_poly.boolean_add(&capped_outer_vias_poly);
        tht_inner_holes_poly.boolean_add(&capped_inner_vias_poly);
        let mut holes_container = Vec::new();
        let mut triangulated = tht_outer_holes_poly.clone();
        convert_polygon_to_triangles(&mut triangulated, &mut holes_container, unit_scale);
        if holes_container.is_empty() || !self.adapter.cfg.render_show_plated_barrels {
            return None;
        }
        let (layer_z_top, _) = self.layer_z_pos(F_CU);
        let (_, layer_z_bot) = self.layer_z_pos(B_CU);
        let mut triangles = TriangleDisplayList::default();
        for object in &holes_container {
            let Object2d::Triangle([v1, v2, v3]) = object else { unreachable!("a triangulation holds triangles") };
            add_top_and_bottom_triangles(&mut triangles, *v1, *v2, *v3, layer_z_top, layer_z_bot);
        }
        if tht_outer_holes_poly.outline_count() == 0 {
            return None;
        }
        triangles.add_to_middle_contours(&tht_outer_holes_poly, layer_z_bot, layer_z_top, f64::from(unit_scale), false, None);
        Some(RenderList::new(&triangles, true, layer_z_top, layer_z_top))
    }

    fn generate_via_covers(&self, plating_thickness_3d: f32, unit_scale: f32) -> (Option<RenderList>, Option<RenderList>) {
        if self.adapter.layers.via_count == 0 {
            return (None, None);
        }
        let board = &self.adapter.board;
        let mut front_cover = TriangleDisplayList::default();
        let mut back_cover = TriangleDisplayList::default();
        for via in self.vias() {
            let drill = self.via_drill_value(via);
            let holediameter = drill as f32 * unit_scale;
            let hole_radius = holediameter / 2.0 + 2.0 * plating_thickness_3d;
            let center = [via.pos.x as f32 * unit_scale, -via.pos.y as f32 * unit_scale];
            let seg = self.adapter.circle_segment_count(drill);
            let (top_layer, bottom_layer) = via.layer_pair();
            let (ztop, _) = self.layer_z_pos(top_layer);
            let (_, zbot) = self.layer_z_pos(bottom_layer);
            let padstack = &via.padstack;
            let front_covering = padstack.front_covering == Some(true) || via.is_tented(F_MASK, board);
            let back_covering = padstack.back_covering == Some(true) || via.is_tented(B_MASK, board);
            let front_plugged = padstack.front_plugging == Some(true);
            let back_plugged = padstack.back_plugging == Some(true);
            let filled = padstack.drill.is_filled == Some(true) || padstack.drill.is_capped == Some(true);
            let has_front_post_machining = padstack.front_post_machining.mode.is_some();
            let has_back_post_machining = padstack.back_post_machining.mode.is_some();
            let has_front_backdrill = padstack.secondary_drill.start == F_CU;
            let has_back_backdrill = padstack.secondary_drill.start == B_CU;
            let depth = hole_radius * 0.3;
            if front_covering && !has_front_post_machining && !has_front_backdrill {
                if filled || !front_plugged {
                    generate_disk(&mut front_cover, center, hole_radius, ztop, seg, true);
                } else {
                    generate_dimple(&mut front_cover, center, hole_radius, ztop, depth, seg, true);
                }
            }
            if back_covering && !has_back_post_machining && !has_back_backdrill {
                if filled || !back_plugged {
                    generate_disk(&mut back_cover, center, hole_radius, zbot, seg, false);
                } else {
                    generate_dimple(&mut back_cover, center, hole_radius, zbot, depth, seg, false);
                }
            }
        }
        let front = (!front_cover.layer_top_triangles.vertexs.is_empty()).then(|| RenderList::new(&front_cover, false, 0.0, 0.0));
        let back = (!back_cover.layer_bot_triangles.vertexs.is_empty()).then(|| RenderList::new(&back_cover, false, 0.0, 0.0));
        (front, back)
    }
}

pub fn load_3d_models(adapter: &BoardAdapter, cache: &mut ModelCache) -> BTreeMap<String, Model3d> {
    let mut models = BTreeMap::new();
    let render = &adapter.cfg;
    if !render.render_show_footprints_normal && !render.render_show_footprints_insert && !render.render_show_footprints_virtual {
        return models;
    }
    let material_mode = MaterialMode::from_setting(render.render_material_mode);
    for footprint in &adapter.board.footprints {
        if adapter.is_footprint_shown(footprint)
            && let Some(extruded) = extruded_model(adapter, footprint)
        {
            models.insert(extruded_key(footprint), Model3d::new(&extruded, material_mode));
        }
        let origin = cache.origin(&adapter.board, footprint);
        for model in footprint.models.iter().filter(|model| model.show && !model.filename.is_empty()) {
            let key = model_key(&adapter.board, footprint, &model.filename);
            if models.contains_key(key) {
                continue;
            }
            if let Some(loaded) = cache.get_model(&model.filename, &origin) {
                models.insert(key.to_owned(), Model3d::new(loaded, material_mode));
            }
        }
    }
    models
}

pub fn reload(adapter: &BoardAdapter, camera: &mut TrackBall) -> OpenglScene {
    let builder = SceneBuilder { adapter };
    let layers = &adapter.layers;
    let cfg = &adapter.cfg;
    camera.set_board_look_at_pos(adapter.board_center);
    let grids = (1..=4).filter_map(grid_size_mm).map(|size| generate_3d_grid(adapter, size)).collect();
    let th_ids = HoleIndex::new(&layers.th_ids);
    let mut scene = OpenglScene { board: builder.create_board(&adapter.board_poly, Some(&th_ids)), grids, ..OpenglScene::default() };
    let half = i32::MAX / 2;
    let mut anti_board_polys = ShapePolySet::new();
    anti_board_polys.new_outline();
    for corner in [V2::new(-half, -half), V2::new(half, -half), V2::new(half, half), V2::new(-half, half)] {
        anti_board_polys.append(corner, -1, -1);
    }
    anti_board_polys.outline_mut(0).set_closed(true);
    anti_board_polys.boolean_subtract(&adapter.board_poly);
    scene.anti_board = builder.create_board(&anti_board_polys, None);
    let mut board_poly_with_holes = adapter.board_poly.clone_drop_triangulation();
    board_poly_with_holes.boolean_subtract(&layers.th_od_polys);
    board_poly_with_holes.boolean_subtract(&layers.npth_od_polys);
    for cut in [
        &layers.front_counterbore_polys,
        &layers.back_counterbore_polys,
        &layers.front_countersink_polys,
        &layers.back_countersink_polys,
        &layers.backdrill_polys,
        &layers.tertiary_drill_polys,
    ] {
        if cut.outline_count() > 0 {
            board_poly_with_holes.boolean_subtract(cut);
        }
    }
    scene.board_with_holes = builder.create_board(&board_poly_with_holes, Some(&th_ids));
    scene.post_machine_plugs = backfill_post_machine(adapter);
    let mut outer_poly_tht = layers.th_od_polys.clone_drop_triangulation();
    if layers.npth_od_polys.outline_count() > 0 {
        outer_poly_tht.boolean_add(&layers.npth_od_polys);
    }
    outer_poly_tht.boolean_intersection(&adapter.board_poly);
    scene.outer_through_holes = builder.generate_holes(&layers.th_ods, &outer_poly_tht, 1.0, 0.0, false, Some(&th_ids));
    scene.outer_via_through_holes = builder.generate_holes(&layers.via_th_ods, &layers.via_th_od_polys, 1.0, 0.0, false, None);
    if cfg.render_clip_silk_on_via_annulus {
        scene.outer_through_hole_rings = builder.generate_holes(&layers.via_annuli, &layers.via_annuli_polys, 1.0, 0.0, false, None);
    }
    for (layer, poly) in &layers.layer_hole_od_polys {
        let (z_top, z_bot) = builder.layer_z_pos(*layer);
        scene.outer_layer_holes.insert(*layer, builder.generate_holes(&layers.layer_hole_map[layer], poly, z_top, z_bot, false, None));
    }
    for (layer, poly) in &layers.layer_hole_id_polys {
        let (z_top, z_bot) = builder.layer_z_pos(*layer);
        scene.inner_layer_holes.insert(*layer, builder.generate_holes(&layers.layer_hole_map[layer], poly, z_top, z_bot, false, None));
    }
    let plating_thickness = adapter.hole_plating_thickness();
    let unit_scale = adapter.biu_to_3d_units as f32;
    let plating_thickness_3d = plating_thickness as f32 * unit_scale;
    scene.microvia_holes = builder.generate_via_barrels(plating_thickness_3d, unit_scale);
    scene.pad_holes = builder.generate_plated_hole_shells(plating_thickness, unit_scale, &anti_board_polys);
    (scene.via_front_cover, scene.via_back_cover) = builder.generate_via_covers(plating_thickness_3d, unit_scale);
    let visibility_flags = adapter.visible_layers();
    for (layer, container) in &layers.layer_map {
        if !adapter.is_3d_layer_enabled(*layer, &visibility_flags) {
            continue;
        }
        let mut poly_list_subtracted;
        let mut poly_list = None;
        if cfg.render_opengl_copper_thickness {
            if let Some(poly) = layers.layers_poly.get(layer) {
                poly_list_subtracted = poly.clone();
                if is_physical_layer(*layer) {
                    poly_list_subtracted.boolean_intersection(&adapter.board_poly);
                }
                if *layer != B_MASK && *layer != F_MASK {
                    poly_list_subtracted.boolean_subtract(&layers.th_od_polys);
                    poly_list_subtracted.boolean_subtract(&layers.npth_od_polys);
                    if *layer == F_CU {
                        poly_list_subtracted.boolean_subtract(&layers.front_counterbore_polys);
                        poly_list_subtracted.boolean_subtract(&layers.front_countersink_polys);
                    } else if *layer == B_CU {
                        poly_list_subtracted.boolean_subtract(&layers.back_counterbore_polys);
                        poly_list_subtracted.boolean_subtract(&layers.back_countersink_polys);
                    }
                }
                if cfg.render_subtract_mask_from_silk {
                    if *layer == B_SILKS && let Some(mask) = layers.layers_poly.get(&B_MASK) {
                        poly_list_subtracted.boolean_subtract(mask);
                    } else if *layer == F_SILKS && let Some(mask) = layers.layers_poly.get(&F_MASK) {
                        poly_list_subtracted.boolean_subtract(mask);
                    }
                }
                poly_list = Some(poly_list_subtracted);
            }
        }
        if let Some(list) = builder.generate_layer_list(Some(container), poly_list.as_ref(), *layer, Some(&th_ids)) {
            scene.layers.insert(*layer, list);
        }
    }
    if adapter.differentiate_plated_copper() {
        let plated = |polys: &Option<ShapePolySet>, cuts: [&ShapePolySet; 3]| {
            polys.as_ref().map(|polys| {
                let mut poly = polys.clone_drop_triangulation();
                poly.boolean_intersection(&adapter.board_poly);
                poly.boolean_subtract(&layers.th_od_polys);
                poly.boolean_subtract(&layers.npth_od_polys);
                for cut in cuts {
                    poly.boolean_subtract(cut);
                }
                poly
            })
        };
        let front_cuts = [&layers.front_counterbore_polys, &layers.front_countersink_polys, &layers.tertiary_drill_polys];
        let back_cuts = [&layers.back_counterbore_polys, &layers.back_countersink_polys, &layers.backdrill_polys];
        if let Some(poly) = plated(&layers.front_plated_copper_polys, front_cuts) {
            scene.plated_pads_front = builder.generate_layer_list(layers.plated_pads_front.as_deref(), Some(&poly), F_CU, None);
            if !scene.layers.contains_key(&F_CU) {
                scene.layers.insert(F_CU, builder.generate_empty_layer_list(F_CU));
            }
        }
        if let Some(poly) = plated(&layers.back_plated_copper_polys, back_cuts) {
            scene.plated_pads_back = builder.generate_layer_list(layers.plated_pads_back.as_deref(), Some(&poly), B_CU, None);
            if !scene.layers.contains_key(&B_CU) {
                scene.layers.insert(B_CU, builder.generate_empty_layer_list(B_CU));
            }
        }
    }
    if cfg.render_opengl_show_off_board_silk {
        scene.offboard_pads_front = builder.generate_layer_list(layers.offboard_pads_front.as_deref(), None, F_CU, None);
        scene.offboard_pads_back = builder.generate_layer_list(layers.offboard_pads_back.as_deref(), None, B_CU, None);
    }
    scene
}
