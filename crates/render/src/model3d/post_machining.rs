// Port of KiCad 10.0.8 3d-viewer/3d_rendering/opengl/create_scene.cpp (generateInvCone, appendPostMachiningGeometry,
// backfillPostMachine and the post-machining parts of generateViaBarrels).

use crate::model3d::glm::at_height;
use kelvin_engine::pcb::layer::*;
use kelvin_engine::pcb::model3d::viewer::board_adapter::BoardAdapter;
use kelvin_engine::pcb::model3d::viewer::object_2d::Sfvec2f;
use kelvin_engine::pcb::padstack::{DrillShape, PostMachining, PostMachiningMode};
use kelvin_engine::pcb::pad::PadAttrib;
use kelvin_engine::pcb::model3d::viewer::brd_items::has_hole;
use kelvin_engine::pcb::track::BoardTrack;

use super::create_scene::{generate_cylinder, generate_ring};
use super::layer_triangles::{RenderList, TriangleDisplayList};

pub(super) fn layer_z_pos(adapter: &BoardAdapter, layer: PcbLayerId) -> (f32, f32) {
    let bot = adapter.layer_bottom_z_pos(layer);
    let top = adapter.layer_top_z_pos(layer);
    if top < bot { (bot, top) } else { (top, bot) }
}

fn generate_inv_cone(dst: &mut TriangleDisplayList, center: Sfvec2f, inner_radius: f32, outer_radius: f32, z_top: f32, z_bot: f32, nr_sides: u32, angle_tenths: i32) {
    let radial_diff = outer_radius - inner_radius;
    let mut angle_rad = (f64::from(angle_tenths) / 10.0 * std::f64::consts::PI / 180.0) as f32;
    if angle_rad < 0.01 {
        angle_rad = 0.01;
    }
    let mut inner_height = radial_diff / angle_rad.tan();
    let total_height = z_top - z_bot;
    if inner_height > total_height {
        inner_height = total_height;
    }
    let z_inner_top = z_bot + inner_height;
    let (inner, outer) = generate_ring(center, inner_radius, outer_radius, nr_sides, false);
    for i in 0..inner.len() - 1 {
        let (vi0, vi1, vo0, vo1) = (inner[i], inner[i + 1], outer[i], outer[i + 1]);
        dst.layer_top_triangles.add_quad(at_height(vi1, z_inner_top), at_height(vi0, z_inner_top), at_height(vo0, z_top), at_height(vo1, z_top));
        dst.layer_bot_triangles.add_quad(at_height(vi1, z_bot), at_height(vo1, z_bot), at_height(vo0, z_bot), at_height(vi0, z_bot));
    }
    dst.add_to_middle_contours_points(&outer, z_bot, z_top, true, None);
    dst.add_to_middle_contours_points(&inner, z_bot, z_inner_top, false, None);
}

pub(super) struct Machining {
    pub center: Sfvec2f,
    pub mode: PostMachiningMode,
    pub size: i32,
    pub depth: i32,
    pub hole_inner_radius: f32,
    pub z_surface: f32,
    pub is_front: bool,
}

pub(super) fn append_post_machining_geometry(adapter: &BoardAdapter, dst: &mut TriangleDisplayList, at: &Machining, plating_thickness_3d: f32, unit_scale: f32) -> Option<f32> {
    if !adapter.cfg.render_show_plated_barrels {
        return None;
    }
    if plating_thickness_3d <= 0.0 || at.hole_inner_radius <= 0.0 || at.size <= 0 || at.depth <= 0 {
        return None;
    }
    let radius = at.size as f32 * 0.5 * unit_scale;
    let depth = at.depth as f32 * unit_scale;
    if radius <= at.hole_inner_radius || depth <= 0.0 {
        return None;
    }
    let z_end = if at.is_front { at.z_surface - depth } else { at.z_surface + depth };
    let z_top = at.z_surface.max(z_end);
    let z_bot = at.z_surface.min(z_end);
    let diameter_biu = at.size.max(1.max((at.hole_inner_radius * 2.0 / unit_scale) as i32));
    let nr_segments = 12.max(adapter.circle_segment_count(diameter_biu));
    if at.mode == PostMachiningMode::Counterbore {
        generate_cylinder(dst, at.center, radius, radius + plating_thickness_3d, z_top, z_bot, nr_segments);
        return Some(z_end);
    }
    let (inner_top, outer_top) = generate_ring(at.center, radius, radius + plating_thickness_3d, nr_segments, false);
    let (inner_bot, outer_bot) = generate_ring(at.center, at.hole_inner_radius, at.hole_inner_radius + plating_thickness_3d, nr_segments, false);
    let point = |v: Sfvec2f, z: f32| at_height(v, z);
    for i in 0..inner_top.len() - 1 {
        dst.layer_middle_contours_quads.add_quad(point(inner_top[i + 1], z_top), point(inner_top[i], z_top), point(inner_bot[i], z_bot), point(inner_bot[i + 1], z_bot));
        dst.layer_middle_contours_quads.add_quad(point(outer_top[i + 1], z_top), point(outer_top[i], z_top), point(outer_bot[i], z_bot), point(outer_bot[i + 1], z_bot));
    }
    Some(z_end)
}

fn machined(props: &PostMachining) -> Option<PostMachiningMode> {
    props.mode
}

pub(super) fn append_via_barrels(adapter: &BoardAdapter, dst: &mut TriangleDisplayList, plating_thickness_3d: f32, unit_scale: f32) {
    let board = &adapter.board;
    for track in &board.tracks {
        let BoardTrack::Via(via) = track else { continue };
        let padstack = &via.padstack;
        let backdrilled = padstack.secondary_drill.size.x > 0;
        let tertiary_drilled = padstack.tertiary_drill.size.x > 0;
        let front_machined = machined(&padstack.front_post_machining).is_some();
        let back_machined = machined(&padstack.back_post_machining).is_some();
        if via.via_type == kelvin_engine::pcb::track::ViaType::Through && !backdrilled && !front_machined && !back_machined {
            continue;
        }
        let drill = via.drill_value(&board.legacy, board.net_name(via.net));
        let hole_inner_radius = drill as f32 * unit_scale / 2.0;
        let nr_segments = adapter.circle_segment_count(drill);
        let center = [via.pos.x as f32 * unit_scale, -via.pos.y as f32 * unit_scale];
        let (top_layer, bottom_layer) = via.layer_pair();
        let ztop = layer_z_pos(adapter, top_layer).0;
        let zbot = layer_z_pos(adapter, bottom_layer).1;
        let mut ztop_plated = ztop;
        let mut zbot_plated = zbot;
        if backdrilled {
            let z_end = layer_z_pos(adapter, padstack.secondary_drill.end).0;
            zbot_plated = zbot_plated.max(z_end);
        }
        if tertiary_drilled {
            let z_end = layer_z_pos(adapter, padstack.tertiary_drill.end).1;
            ztop_plated = ztop_plated.min(z_end);
        }
        for (props, is_front) in [(&padstack.front_post_machining, true), (&padstack.back_post_machining, false)] {
            if !(if is_front { front_machined } else { back_machined }) {
                continue;
            }
            let Some(mode) = machined(props) else { continue };
            let at = Machining { center, mode, size: props.size, depth: props.depth, hole_inner_radius, z_surface: if is_front { ztop } else { zbot }, is_front };
            if let Some(z_end) = append_post_machining_geometry(adapter, dst, &at, plating_thickness_3d, unit_scale) {
                if is_front {
                    ztop_plated = ztop_plated.min(z_end);
                } else {
                    zbot_plated = zbot_plated.max(z_end);
                }
            }
        }
        generate_cylinder(dst, center, hole_inner_radius, hole_inner_radius + plating_thickness_3d, ztop_plated, zbot_plated, nr_segments);
    }
    let pad_front_surface = adapter.layer_bottom_z_pos(F_CU) + adapter.front_copper_thickness_3du * 0.99;
    let pad_back_surface = adapter.layer_bottom_z_pos(B_CU) - adapter.back_copper_thickness_3du * 0.99;
    for footprint in &board.footprints {
        for pad in &footprint.pads {
            if pad.attribute == PadAttrib::Npth || !has_hole(pad) || pad.padstack.drill.shape != DrillShape::Circle {
                continue;
            }
            let center = [pad.pos.x as f32 * unit_scale, -pad.pos.y as f32 * unit_scale];
            let hole_inner_radius = pad.padstack.drill.size.x as f32 * 0.5 * unit_scale;
            for (props, is_front) in [(&pad.padstack.front_post_machining, true), (&pad.padstack.back_post_machining, false)] {
                let Some(mode) = machined(props) else { continue };
                let at = Machining { center, mode, size: props.size, depth: props.depth, hole_inner_radius, z_surface: if is_front { pad_front_surface } else { pad_back_surface }, is_front };
                append_post_machining_geometry(adapter, dst, &at, plating_thickness_3d, unit_scale);
            }
        }
    }
}

pub(super) fn backfill_post_machine(adapter: &BoardAdapter) -> Option<RenderList> {
    let board = &adapter.board;
    let unit_scale = adapter.biu_to_3d_units as f32;
    let plating_thickness = adapter.hole_plating_thickness();
    let board_top = adapter.layer_bottom_z_pos(F_CU);
    let board_bot = adapter.layer_bottom_z_pos(B_CU);
    let normalize_z = |abs_z: f32| {
        let thickness = board_top - board_bot;
        if thickness <= 0.0 { 0.5 } else { (abs_z - board_bot) / thickness }
    };
    let mut plugs = TriangleDisplayList::default();
    for track in &board.tracks {
        let BoardTrack::Via(via) = track else { continue };
        let drill = via.drill_value(&board.legacy, board.net_name(via.net));
        let hole_inner_radius = drill as f32 * unit_scale / 2.0;
        let hole_outer_radius = hole_inner_radius + plating_thickness as f32 * unit_scale;
        let center = [via.pos.x as f32 * unit_scale, -via.pos.y as f32 * unit_scale];
        let nr_segments = adapter.circle_segment_count(drill);
        let (top_layer, bottom_layer) = via.layer_pair();
        let via_z_top = layer_z_pos(adapter, top_layer).0;
        let via_z_bot = layer_z_pos(adapter, bottom_layer).1;
        let padstack = &via.padstack;
        let secondary_radius = padstack.secondary_drill.size.x.max(0) as f32 * 0.5 * unit_scale;
        let tertiary_radius = padstack.tertiary_drill.size.x.max(0) as f32 * 0.5 * unit_scale;
        if secondary_radius > hole_outer_radius || tertiary_radius > hole_outer_radius {
            let mut plug_start_layer = F_CU;
            let mut plug_end_layer = B_CU;
            if secondary_radius > hole_outer_radius {
                plug_end_layer = padstack.secondary_drill.end;
            }
            if tertiary_radius > hole_outer_radius {
                plug_start_layer = padstack.tertiary_drill.start;
            }
            let plug_z_bot = layer_z_pos(adapter, plug_end_layer).1;
            let plug_z_top = layer_z_pos(adapter, plug_start_layer).0;
            generate_cylinder(&mut plugs, center, hole_outer_radius, secondary_radius.max(tertiary_radius), plug_z_top, plug_z_bot, nr_segments);
        }
        for (props, is_front) in [(&padstack.front_post_machining, true), (&padstack.back_post_machining, false)] {
            let Some(mode) = machined(props) else { continue };
            plug_post_machining(&mut plugs, props, mode, is_front, center, hole_outer_radius, via_z_top, via_z_bot, unit_scale, nr_segments, &normalize_z);
        }
    }
    for footprint in &board.footprints {
        for pad in &footprint.pads {
            if !has_hole(pad) || pad.padstack.drill.shape != DrillShape::Circle {
                continue;
            }
            let center = [pad.pos.x as f32 * unit_scale, -pad.pos.y as f32 * unit_scale];
            let hole_inner_radius = pad.padstack.drill.size.x as f32 * 0.5 * unit_scale;
            let hole_outer_radius = hole_inner_radius + plating_thickness as f32 * unit_scale;
            let nr_segments = adapter.circle_segment_count(pad.padstack.drill.size.x);
            let pad_z_top = layer_z_pos(adapter, F_CU).0;
            let pad_z_bot = layer_z_pos(adapter, B_CU).1;
            for (props, is_front) in [(&pad.padstack.front_post_machining, true), (&pad.padstack.back_post_machining, false)] {
                let Some(mode) = machined(props) else { continue };
                plug_post_machining(&mut plugs, props, mode, is_front, center, hole_outer_radius, pad_z_top, pad_z_bot, unit_scale, nr_segments, &normalize_z);
            }
        }
    }
    let any = !plugs.layer_top_triangles.vertexs.is_empty() || !plugs.layer_bot_triangles.vertexs.is_empty() || !plugs.layer_middle_contours_quads.vertexs.is_empty();
    any.then(|| RenderList::new(&plugs, true, 1.0, 1.0))
}

#[allow(clippy::too_many_arguments)]
fn plug_post_machining(
    plugs: &mut TriangleDisplayList,
    props: &PostMachining,
    mode: PostMachiningMode,
    is_front: bool,
    center: Sfvec2f,
    hole_outer_radius: f32,
    z_top: f32,
    z_bot: f32,
    unit_scale: f32,
    nr_segments: u32,
    normalize_z: &dyn Fn(f32) -> f32,
) {
    let radius = props.size as f32 * 0.5 * unit_scale;
    let depth = props.depth as f32 * unit_scale;
    if radius <= hole_outer_radius || depth <= 0.0 {
        return;
    }
    let (top, bottom) = if is_front { (normalize_z(z_top - depth), normalize_z(z_bot)) } else { (normalize_z(z_top), normalize_z(z_bot + depth)) };
    if top <= bottom {
        return;
    }
    if mode == PostMachiningMode::Countersink {
        generate_inv_cone(plugs, center, hole_outer_radius, radius, top, bottom, nr_segments, props.angle);
    } else {
        generate_cylinder(plugs, center, hole_outer_radius, radius, top, bottom, nr_segments);
    }
}
