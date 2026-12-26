// Port of the extruded body parts of KiCad 11.0.0-rc1 3d-viewer/3d_rendering/opengl/create_scene.cpp and render_3d_opengl.cpp.
use std::sync::Arc;

use super::raytracing::color_space::convert_srgb_to_linear;
use super::raytracing::material::Material;
use super::raytracing::object_3d::Object3d;
use super::raytracing::scene_materials::RaytraceMaterials;
use super::raytracing::shapes_3d::triangle::Triangle;
use kelvin_engine::geom::V2;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::pcb::extruded::{ExtrudedBody, ExtrusionMaterial, extrusion_outline, extrusion_pin_outlines};
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::model3d::s3d_model::{S3dModel, SMaterial, SMesh};
use kelvin_engine::pcb::model3d::viewer::board_adapter::BoardAdapter;
use kelvin_engine::pcb::model3d::viewer::board_item_ref::BoardItemRef;
use kelvin_engine::pcb::model3d::viewer::object_2d::{Object2d, convert_polygon_to_triangles};

const PIN_PROTRUSION_NM: f32 = 1.0e6;

pub(super) fn extruded_key(footprint: &Footprint) -> String {
    format!("extruded:{}", footprint.uuid)
}

fn body_material(body: &ExtrudedBody) -> SMaterial {
    let [red, green, blue, alpha] = body.rgba().map(|channel| channel as f32);
    let diffuse = [red, green, blue];
    let (ambient, specular, shininess) = surface(body.material, diffuse);
    SMaterial { ambient, diffuse, emissive: [0.0; 3], specular, shininess, transparency: 1.0 - alpha }
}

fn surface(material: ExtrusionMaterial, color: [f32; 3]) -> ([f32; 3], [f32; 3], f32) {
    let (ambient, specular, shininess) = match material {
        ExtrusionMaterial::Plastic => (0.1, [0.4; 3], 0.3),
        ExtrusionMaterial::Matte => (0.1, [0.05; 3], 0.05),
        ExtrusionMaterial::Metal => (0.15, color.map(|c| c * 0.5 + 0.4), 0.5),
        ExtrusionMaterial::Copper => (0.1, color.map(|c| c * 0.75 + 0.25), 0.4),
    };
    (color.map(|c| c * ambient), specular, shininess)
}

pub(super) fn raytrace_triangles(adapter: &BoardAdapter, materials: &RaytraceMaterials, footprint_index: usize) -> Vec<Object3d> {
    let footprint = &adapter.board.footprints[footprint_index];
    if !adapter.is_footprint_shown(footprint) {
        return Vec::new();
    }
    let (Some(body), Some(model)) = (footprint.extruded.as_deref(), extruded_model(adapter, footprint)) else { return Vec::new() };
    let [red, green, blue, alpha] = body.rgba().map(|channel| channel as f32);
    let body_color = convert_srgb_to_linear([red, green, blue]);
    let (ambient, specular, shininess) = surface(body.material, body_color);
    let body_material = Arc::new(Material::new(ambient, [0.0; 3], specular, shininess * 128.0, 0.0, 0.0, &materials.defaults));
    let pin_color = convert_srgb_to_linear([0.75; 3]);
    let looks = [(body_material, body_color, 1.0 - alpha), (materials.copper.clone(), pin_color, 0.0)];
    let mut triangles = Vec::new();
    for mesh in &model.meshes {
        let (material, color, transparency) = &looks[mesh.material_idx as usize];
        for (corners, normals) in mesh.positions.chunks_exact(3).zip(mesh.normals.chunks_exact(3)) {
            let mut triangle = Triangle::object_with_vertex_normals(corners[0], corners[2], corners[1], normals[0], normals[2], normals[1]);
            triangle.board_item = Some(BoardItemRef::Footprint(footprint_index as u32));
            triangle.set_material(material.clone());
            triangle.set_color(*color);
            triangle.model_transparency = *transparency;
            triangles.push(triangle);
        }
    }
    triangles
}

fn triangle(mesh: &mut SMesh, corners: [[f32; 3]; 3], normal: [f32; 3]) {
    for corner in corners {
        mesh.face_idx.push(mesh.positions.len() as u32);
        mesh.positions.push(corner);
        mesh.normals.push(normal);
    }
}

fn prism(mesh: &mut SMesh, outline: &ShapePolySet, scale: f32, bottom: f32, top: f32) {
    let mut caps = Vec::new();
    convert_polygon_to_triangles(&mut outline.clone_drop_triangulation(), &mut caps, scale);
    for object in &caps {
        let Object2d::Triangle([a, b, c]) = *object else { continue };
        let clockwise = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]) < 0.0;
        let [b, c] = if clockwise { [c, b] } else { [b, c] };
        triangle(mesh, [a, b, c].map(|p| [p[0], p[1], top]), [0.0, 0.0, 1.0]);
        triangle(mesh, [a, c, b].map(|p| [p[0], p[1], bottom]), [0.0, 0.0, -1.0]);
    }
    let point = |p: V2| [(f64::from(p.x) * f64::from(scale)) as f32, (-f64::from(p.y) * f64::from(scale)) as f32];
    for polygon in outline.cpolygons() {
        for (contour, chain) in polygon.iter().enumerate() {
            let mut ring: Vec<[f32; 2]> = chain.cpoints().iter().map(|&p| point(p)).collect();
            let edges = |ring: &[[f32; 2]]| (0..ring.len()).map(|i| (ring[i], ring[(i + 1) % ring.len()])).collect::<Vec<_>>();
            let area: f32 = edges(&ring).iter().map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum();
            if (area < 0.0) == (contour == 0) {
                ring.reverse();
            }
            for (a, b) in edges(&ring) {
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let length = dx.hypot(dy);
                if length == 0.0 {
                    continue;
                }
                let normal = [dy / length, -dx / length, 0.0];
                let [low_a, low_b, high_a, high_b] = [[a[0], a[1], bottom], [b[0], b[1], bottom], [a[0], a[1], top], [b[0], b[1], top]];
                triangle(mesh, [low_a, low_b, high_b], normal);
                triangle(mesh, [low_a, high_b, high_a], normal);
            }
        }
    }
}

pub(super) fn extruded_model(adapter: &BoardAdapter, footprint: &Footprint) -> Option<S3dModel> {
    let body = footprint.extruded.as_deref().filter(|body| body.show)?;
    let outline = extrusion_outline(&adapter.board, footprint, body)?;
    let scale = adapter.biu_to_3d_units as f32;
    let back = footprint.is_flipped();
    let surface = adapter.footprint_z_pos(back);
    let (low, high) = body.z_range();
    let [low, high] = [low, high].map(|mm| (mm * 1e6) as f32 * scale);
    let (bottom, top) = if back { (surface - high, surface - low) } else { (surface + low, surface + high) };
    let empty = |material_idx| SMesh { positions: Vec::new(), normals: Vec::new(), colors: None, face_idx: Vec::new(), material_idx };
    let (mut shell, mut pins) = (empty(0), empty(1));
    prism(&mut shell, &outline, scale, bottom.min(top), bottom.max(top));
    if body.standoff > 0 {
        let (pin_outlines, peg_outlines) = extrusion_pin_outlines(footprint, body);
        let opposite = adapter.footprint_z_pos(!back);
        let protrusion = PIN_PROTRUSION_NM * scale;
        let gap = body.standoff as f32 * scale;
        let shift = (body.offset[2] * 1e6) as f32 * scale;
        let (pin_bottom, pin_top) = if back {
            (surface - gap - shift, opposite + protrusion - shift)
        } else {
            (opposite - protrusion + shift, surface + gap + shift)
        };
        prism(&mut pins, &pin_outlines, scale, pin_bottom, pin_top);
        prism(&mut shell, &peg_outlines, scale, pin_bottom, pin_top);
    }
    let pin_material = SMaterial { ambient: [adapter.copper_color[0], adapter.copper_color[1], adapter.copper_color[2]].map(|c| c * 0.1), diffuse: [0.75; 3], emissive: [0.0; 3], specular: [0.85; 3], shininess: 0.6, transparency: 0.0 };
    Some(S3dModel { materials: vec![body_material(body), pin_material], meshes: vec![shell, pins] })
}
