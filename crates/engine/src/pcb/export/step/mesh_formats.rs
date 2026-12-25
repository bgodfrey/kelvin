// Port of KiCad 10.0.8 pcbnew/exporters/step/step_pcb_model.cpp (WriteSTL, WritePLY, WriteGLTF); the file layouts are those of the OpenCASCADE writers that KiCad calls.

use super::mesh::{solid_faces, Point, Triangle};
use super::model::{Body, Material};
use crate::geom::xyz::{cross, length, sub};
use crate::geom::V2;
use crate::pcb::export::DateTime;

pub struct OutputName<'a> {
    pub file_name: &'a str,
    pub stem: &'a str,
}

pub(super) fn body_parts(body: &Body, origin: V2) -> Vec<(Material, Vec<Triangle>)> {
    let mut parts: Vec<(Material, Vec<Triangle>)> = body.solids.iter().map(|solid| (body.material, solid_faces(solid, origin).into_iter().flat_map(|face| face.triangles).collect())).collect();
    parts.extend(body.parts.iter().map(|part| (part.material, part.triangles.clone())));
    parts
}

fn normal(triangle: &Triangle) -> Point {
    let [a, b, c] = *triangle;
    let normal = cross(sub(b, a), sub(c, a));
    let length = length(normal);
    if length == 0.0 { [0.0; 3] } else { normal.map(|component| component / length) }
}

fn scientific(value: f64) -> String {
    crate::plot::fmt::exponent(value, 6)
}

pub fn write_stl(bodies: &[Body], origin: V2) -> Vec<u8> {
    let mut text = String::from("solid \n");
    for body in bodies {
        for triangle in body_parts(body, origin).into_iter().flat_map(|(_, triangles)| triangles) {
            let [x, y, z] = normal(&triangle).map(scientific);
            text.push_str(&format!(" facet normal  {x} {y} {z}\n   outer loop\n"));
            for vertex in triangle {
                let [x, y, z] = vertex.map(scientific);
                text.push_str(&format!("     vertex  {x} {y} {z}\n"));
            }
            text.push_str("   endloop\n endfacet\n");
        }
    }
    text.push_str("endsolid \n");
    text.into_bytes()
}

fn colour_byte(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0) as u8
}

pub fn write_ply(bodies: &[Body], origin: V2, name: &OutputName<'_>, generator: &str) -> Vec<u8> {
    let mut vertices = String::new();
    let mut faces = String::new();
    let (mut vertex_count, mut face_count) = (0usize, 0usize);
    for body in bodies {
        for (surface, (material, triangles)) in body_parts(body, origin).into_iter().enumerate() {
            let [red, green, blue, _] = material.color;
            let colour = format!("{} {} {}", colour_byte(red), colour_byte(green), colour_byte(blue));
            for triangle in &triangles {
                let n = normal(triangle);
                for vertex in triangle {
                    vertices.push_str(&format!("{} {} {} {} {} {} {colour}
", vertex[0] as f32, vertex[1] as f32, vertex[2] as f32, n[0] as f32, n[1] as f32, n[2] as f32));
                }
                faces.push_str(&format!("3 {} {} {} {surface}
", vertex_count, vertex_count + 1, vertex_count + 2));
                vertex_count += 3;
                face_count += 1;
            }
        }
    }
    let header = format!(
        "ply\nformat ascii 1.0\ncomment Exported by Kelvin\ncomment pcb_name:comment {}\ncomment source_pcb_file:comment {}\ncomment generator:comment {generator}\ncomment generated_at:comment {}\nelement vertex {vertex_count}\nproperty float x\nproperty float y\nproperty float z\nproperty float nx\nproperty float ny\nproperty float nz\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nelement face {face_count}\nproperty list uchar uint vertex_indices\nproperty uint SurfaceID\nend_header\n",
        name.stem,
        name.file_name,
        DateTime::now().iso8601()
    );
    format!("{header}{vertices}{faces}").into_bytes()
}

fn pad_to_four(bytes: &mut Vec<u8>, filler: u8) {
    while !bytes.len().is_multiple_of(4) {
        bytes.push(filler);
    }
}

fn glb_position([x, y, z]: Point) -> [f32; 3] {
    [x / 1000.0, z / 1000.0, -y / 1000.0].map(|value| value as f32)
}

pub fn write_glb(bodies: &[Body], origin: V2, name: &OutputName<'_>, generator: &str) -> Vec<u8> {
    use serde_json::{json, Value};

    let mut binary: Vec<u8> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();
    let mut views: Vec<Value> = Vec::new();
    let mut materials: Vec<Value> = Vec::new();
    let mut meshes: Vec<Value> = Vec::new();
    let mut nodes: Vec<Value> = vec![json!({ "children": [] })];
    let push_view = |binary: &mut Vec<u8>, views: &mut Vec<Value>, bytes: &[u8], target: u32| -> usize {
        pad_to_four(binary, 0);
        views.push(json!({ "buffer": 0, "byteLength": bytes.len(), "byteOffset": binary.len(), "target": target }));
        binary.extend_from_slice(bytes);
        views.len() - 1
    };
    for body in bodies {
        let mut primitives = Vec::new();
        for (material, triangles) in body_parts(body, origin) {
        if triangles.is_empty() {
            continue;
        }
        let material_index = materials.iter().position(|existing: &Value| existing["pbrMetallicRoughness"]["baseColorFactor"] == json!(material.color) && existing["pbrMetallicRoughness"]["metallicFactor"] == json!(material.metallic) && existing["pbrMetallicRoughness"]["roughnessFactor"] == json!(material.roughness)).unwrap_or_else(|| {
            materials.push(json!({
                "name": format!("mat_{}", materials.len()),
                "pbrMetallicRoughness": { "baseColorFactor": material.color, "metallicFactor": material.metallic, "roughnessFactor": material.roughness },
                "doubleSided": true
            }));
            materials.len() - 1
        });
            let mut positions: Vec<u8> = Vec::new();
            let mut normals: Vec<u8> = Vec::new();
            let mut indices: Vec<u8> = Vec::new();
            let (mut min, mut max) = ([f32::MAX; 3], [f32::MIN; 3]);
            for (triangle_index, triangle) in triangles.iter().enumerate() {
                let n = glb_position(normal(triangle).map(|component| component * 1000.0));
                for (corner, vertex) in triangle.iter().enumerate() {
                    let p = glb_position(*vertex);
                    for axis in 0..3 {
                        min[axis] = min[axis].min(p[axis]);
                        max[axis] = max[axis].max(p[axis]);
                        positions.extend_from_slice(&p[axis].to_le_bytes());
                        normals.extend_from_slice(&n[axis].to_le_bytes());
                    }
                    indices.extend_from_slice(&((triangle_index * 3 + corner) as u32).to_le_bytes());
                }
            }
            let count = triangles.len() * 3;
            let position_view = push_view(&mut binary, &mut views, &positions, 34962);
            let normal_view = push_view(&mut binary, &mut views, &normals, 34962);
            let index_view = push_view(&mut binary, &mut views, &indices, 34963);
            accessors.push(json!({ "bufferView": position_view, "componentType": 5126, "count": count, "max": max, "min": min, "type": "VEC3" }));
            let position_accessor = accessors.len() - 1;
            accessors.push(json!({ "bufferView": normal_view, "componentType": 5126, "count": count, "type": "VEC3" }));
            let normal_accessor = accessors.len() - 1;
            accessors.push(json!({ "bufferView": index_view, "componentType": 5125, "count": count, "type": "SCALAR" }));
            let index_accessor = accessors.len() - 1;
            primitives.push(json!({ "attributes": { "NORMAL": normal_accessor, "POSITION": position_accessor }, "indices": index_accessor, "material": material_index, "mode": 4 }));
        }
        meshes.push(json!({ "name": body.name, "primitives": primitives }));
        nodes.push(json!({ "mesh": meshes.len() - 1, "name": body.name }));
        let child = nodes.len() - 1;
        nodes[0]["children"].as_array_mut().expect("the root node has children").push(json!(child));
    }
    pad_to_four(&mut binary, 0);
    let document = json!({
        "accessors": accessors,
        "asset": { "generator": "Kelvin", "version": "2.0", "extras": { "pcb_name": name.stem, "source_pcb_file": name.file_name, "generator": generator, "generated_at": DateTime::now().iso8601() } },
        "bufferViews": views,
        "buffers": [{ "byteLength": binary.len() }],
        "materials": materials,
        "meshes": meshes,
        "nodes": nodes,
        "scene": 0,
        "scenes": [{ "nodes": [0] }]
    });
    let mut json_bytes = serde_json::to_vec(&document).expect("a JSON value serialises");
    pad_to_four(&mut json_bytes, b' ');
    let total = 12 + 8 + json_bytes.len() + 8 + binary.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(binary.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&binary);
    out
}
