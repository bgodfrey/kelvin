use std::collections::{BTreeMap, HashMap};

use bytemuck::{Pod, Zeroable};
use kelvin_engine::pcb::layer::{PcbLayerId, B_CU, B_MASK, B_SILKS, F_CU, F_MASK, F_SILKS};
use kelvin_engine::pcb::model3d::s3d_model::SMaterial;
use kelvin_engine::pcb::model3d::viewer::board_adapter::{BoardAdapter, Sfvec4f};
use kelvin_engine::pcb::model3d::viewer::object_2d::Object2d;

use super::super::create_scene::OpenglScene;
use super::super::layer_triangles::{RenderList, Vertex};
use super::super::model_3d::{Model3d, ModelVertex};

const TEXELS_PER_MM_MAX: f32 = 40.0;
const SURFACE_SIDE_MAX: f32 = 6144.0;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct BakeShape {
    pub a: [f32; 2],
    pub b: [f32; 2],
    pub radius: f32,
    pub inner: f32,
}

#[derive(Debug, Clone, Default)]
pub struct BakeLayer {
    pub triangles: Vec<[f32; 2]>,
    pub shapes: Vec<BakeShape>,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct SurfaceVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Finish {
    Gold,
    Tin,
    Silver,
    Copper,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PartMaterial {
    pub metallic: f32,
    pub roughness: f32,
    pub clearcoat: f32,
    pub transparent: bool,
}

#[derive(Debug, Clone)]
pub struct MeshPart {
    pub first_index: u32,
    pub index_count: u32,
    pub material: PartMaterial,
}

#[derive(Debug, Clone)]
pub struct StudioMesh {
    pub first_index: u32,
    pub parts: Vec<MeshPart>,
    pub bbox_min: [f32; 3],
    pub bbox_max: [f32; 3],
}

#[derive(Debug, Clone)]
pub struct StudioScene {
    pub origin: [f32; 2],
    pub extent: [f32; 2],
    pub surface_size: [u32; 2],
    pub units_per_mm: f32,
    pub sides: [[BakeLayer; 4]; 2],
    pub board: Vec<SurfaceVertex>,
    pub faces: Vec<SurfaceVertex>,
    pub metal: Vec<SurfaceVertex>,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub surface_z: [f32; 2],
    pub mask_color: [Sfvec4f; 2],
    pub silk_color: [Sfvec4f; 2],
    pub body_color: Sfvec4f,
    pub finish: Finish,
    pub manufactured: bool,
    pub meshes: Vec<StudioMesh>,
    pub mesh_of: HashMap<String, usize>,
}

fn push_object(layer: &mut BakeLayer, object: &Object2d) {
    match object {
        Object2d::Triangle(v) => layer.triangles.extend(v),
        Object2d::Polygon4pt([v0, v1, v2, v3]) => layer.triangles.extend([*v0, *v1, *v2, *v0, *v2, *v3]),
        Object2d::FilledCircle { center, radius } => layer.shapes.push(BakeShape { a: *center, b: *center, radius: *radius, inner: 0.0 }),
        Object2d::Ring { center, inner_radius, outer_radius } => {
            layer.shapes.push(BakeShape { a: *center, b: *center, radius: *outer_radius, inner: *inner_radius })
        }
        Object2d::RoundSegment(seg) => layer.shapes.push(BakeShape { a: seg.start, b: seg.end, radius: seg.radius, inner: 0.0 }),
    }
}

fn bake_layer<'a>(objects: impl IntoIterator<Item = &'a Object2d>) -> BakeLayer {
    let mut layer = BakeLayer::default();
    for object in objects {
        push_object(&mut layer, object);
    }
    layer
}

pub type AsMadeLayers = BTreeMap<PcbLayerId, Vec<Object2d>>;

fn side_layers(adapter: &BoardAdapter, as_made: Option<&AsMadeLayers>, copper: PcbLayerId, mask: PcbLayerId, silk: PcbLayerId, plated: Option<&Vec<Object2d>>, body: BakeLayer) -> [BakeLayer; 4] {
    let copper_objects = adapter.layers.layer_map.get(&copper).into_iter().flatten().chain(plated.into_iter().flatten());
    let made = |layer: PcbLayerId| as_made.and_then(|made| made.get(&layer)).or_else(|| adapter.layers.layer_map.get(&layer)).into_iter().flatten();
    [bake_layer(copper_objects), bake_layer(made(mask)), bake_layer(made(silk)), body]
}

fn body_layer(board: Option<&RenderList>, cover: Option<&Vec<Vertex>>) -> BakeLayer {
    let triangles = board.map(|list| &list.top_triangles).into_iter().chain(cover).flatten().map(|vertex| [vertex.position[0], vertex.position[1]]).collect();
    BakeLayer { triangles, shapes: Vec::new() }
}

fn face(origin: [f32; 2], extent: [f32; 2], z: f32, up: f32) -> [SurfaceVertex; 6] {
    let corner = |x: f32, y: f32| SurfaceVertex { position: [origin[0] + x * extent[0], origin[1] + y * extent[1], z], normal: [0.0, 0.0, up] };
    let (a, b, c, d) = (corner(0.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0), corner(0.0, 1.0));
    if up > 0.0 { [a, b, c, a, c, d] } else { [a, c, b, a, d, c] }
}

fn surface_vertices(list: &RenderList, map_z: impl Fn(f32) -> f32) -> Vec<SurfaceVertex> {
    [&list.top_triangles, &list.bot_triangles, &list.middle_contours_quads]
        .into_iter()
        .flatten()
        .map(|vertex: &Vertex| SurfaceVertex { position: [vertex.position[0], vertex.position[1], map_z(vertex.position[2])], normal: vertex.normal })
        .collect()
}

fn finish_of(copper: Sfvec4f) -> Finish {
    let [r, g, b, _] = copper;
    if r - b > 0.25 && g - b > 0.12 && (r - g) < 0.35 {
        Finish::Gold
    } else if r - g > 0.15 && r - b > 0.25 {
        Finish::Copper
    } else if (r + g + b) / 3.0 > 0.8 {
        Finish::Silver
    } else {
        Finish::Tin
    }
}

pub fn classify(material: &SMaterial, lamp: bool) -> PartMaterial {
    let [r, g, b] = material.diffuse;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let saturation = if max > 0.0 { (max - min) / max } else { 0.0 };
    let specular = material.specular.iter().sum::<f32>() / 3.0;
    let shiny_grey = saturation < 0.25 && specular > 0.35 && material.shininess > 0.25 && luminance > 0.3;
    let gold = r > 0.6 && r - b > 0.25 && g > b && r >= g && saturation > 0.25 && saturation < 0.7 && luminance > 0.45;
    let grey_metal = saturation < 0.12 && (0.5..0.9).contains(&luminance);
    if material.transparency > 0.05 {
        return PartMaterial { metallic: 0.0, roughness: 0.08, clearcoat: 0.0, transparent: true };
    }
    if lamp && saturation > 0.5 && !gold {
        return PartMaterial { metallic: 0.0, roughness: 0.1, clearcoat: 1.0, transparent: false };
    }
    if gold || grey_metal || shiny_grey {
        return PartMaterial { metallic: 1.0, roughness: if gold { 0.28 } else { 0.32 }, clearcoat: 0.0, transparent: false };
    }
    if luminance < 0.2 {
        return PartMaterial { metallic: 0.0, roughness: 0.55, clearcoat: 0.15, transparent: false };
    }
    let ceramic = r > g && g > b && saturation > 0.2 && saturation < 0.55;
    PartMaterial { metallic: 0.0, roughness: if ceramic { 0.42 } else { 0.5 }, clearcoat: 0.0, transparent: false }
}

impl StudioScene {
    pub fn new(adapter: &BoardAdapter, scene: &OpenglScene, as_made: Option<&AsMadeLayers>) -> StudioScene {
        let manufactured = as_made.is_some();
        let bbox = &adapter.board_bounding_box;
        let units_per_mm = (adapter.biu_to_3d_units * 1e6) as f32;
        let size_mm = [(bbox.max[0] - bbox.min[0]) / units_per_mm, (bbox.max[1] - bbox.min[1]) / units_per_mm];
        let texels_per_mm = (SURFACE_SIDE_MAX / size_mm[0].max(size_mm[1]).max(1.0)).min(TEXELS_PER_MM_MAX);
        let margin = 2.0 / texels_per_mm * units_per_mm;
        let origin = [bbox.min[0] - margin, bbox.min[1] - margin];
        let extent = [bbox.max[0] - bbox.min[0] + 2.0 * margin, bbox.max[1] - bbox.min[1] + 2.0 * margin];
        let surface_size = extent.map(|e| ((e / units_per_mm * texels_per_mm).ceil() as u32).clamp(16, SURFACE_SIDE_MAX as u32));
        let layers = &adapter.layers;
        let board_list = scene.board_with_holes.as_ref();
        let sides = [
            side_layers(adapter, as_made, F_CU, F_MASK, F_SILKS, layers.plated_pads_front.as_ref(), body_layer(board_list, scene.via_front_cover.as_ref().map(|cover| &cover.top_triangles))),
            side_layers(adapter, as_made, B_CU, B_MASK, B_SILKS, layers.plated_pads_back.as_ref(), body_layer(board_list, scene.via_back_cover.as_ref().map(|cover| &cover.bot_triangles))),
        ];
        let top = adapter.layer_zcoord_top.get(&F_MASK).copied().unwrap_or(adapter.board_body_thickness_3du / 2.0);
        let bottom = adapter.layer_zcoord_bottom.get(&B_MASK).copied().unwrap_or(-adapter.board_body_thickness_3du / 2.0);
        let board = scene.board_with_holes.as_ref().map(|list| surface_vertices(list, |z| bottom + z * (top - bottom))).unwrap_or_default();
        let mut metal = Vec::new();
        for list in [&scene.pad_holes, &scene.microvia_holes].into_iter().flatten() {
            metal.extend(surface_vertices(list, |z| z));
        }
        let mut faces = Vec::new();
        if let Some(list) = board_list {
            faces.extend(face(origin, extent, top, 1.0));
            faces.extend(face(origin, extent, bottom, -1.0));
            faces.extend(list.middle_contours_quads.iter().map(|vertex| SurfaceVertex { position: [vertex.position[0], vertex.position[1], bottom + vertex.position[2] * (top - bottom)], normal: vertex.normal }));
        }
        let mut studio = StudioScene {
            origin,
            extent,
            surface_size,
            units_per_mm,
            sides,
            board,
            faces,
            metal,
            bounds_min: [bbox.min[0], bbox.min[1], bottom],
            bounds_max: [bbox.max[0], bbox.max[1], top],
            surface_z: [top, bottom],
            mask_color: [adapter.solder_mask_color_top, adapter.solder_mask_color_bot],
            silk_color: [adapter.silk_screen_color_top, adapter.silk_screen_color_bot],
            body_color: adapter.board_body_color,
            finish: finish_of(adapter.copper_color),
            manufactured,
            meshes: Vec::new(),
            mesh_of: HashMap::new(),
        };
        let mut first_index = 0;
        for (name, model) in &scene.models {
            studio.add_model(name, model, first_index);
            first_index += model.indices.len() as u32;
        }
        studio
    }

    fn add_model(&mut self, name: &str, model: &Model3d, first_index: u32) {
        let file = name.rsplit(['/', '\\']).next().unwrap_or(name).to_ascii_uppercase();
        let lamp = file.starts_with("LED") || file.contains("_LED");
        let parts = model
            .materials
            .iter()
            .filter(|material| material.render_idx_count > 0)
            .map(|material| MeshPart { first_index: material.render_idx_buffer_offset, index_count: material.render_idx_count, material: classify(&material.material, lamp) })
            .collect();
        self.mesh_of.insert(name.to_owned(), self.meshes.len());
        self.meshes.push(StudioMesh { first_index, parts, bbox_min: model.model_bbox.min, bbox_max: model.model_bbox.max });
    }

    pub fn shape_count(&self) -> usize {
        self.sides.iter().flatten().map(|layer| layer.shapes.len() + layer.triangles.len() / 3).sum()
    }
}

pub fn model_arrays(scene: &OpenglScene) -> (Vec<ModelVertex>, Vec<u32>) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for model in scene.models.values() {
        let base = vertices.len() as u32;
        vertices.extend_from_slice(&model.vertices);
        indices.extend(model.indices.iter().map(|index| index + base));
    }
    (vertices, indices)
}
