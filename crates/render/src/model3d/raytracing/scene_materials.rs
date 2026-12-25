// Port of KiCad 10.0.8 3d-viewer/3d_rendering/raytracing/create_scene.cpp (TransparencyControl and
// RENDER_3D_RAYTRACE_BASE::setupMaterials).

use std::sync::Arc;

use kelvin_engine::pcb::model3d::viewer::board_adapter::BoardAdapter;

use super::color_space::convert_srgb_to_linear;
use super::material::{Material, MaterialDefaults, MaterialGenerator};
use crate::model3d::glm::{scale, Vec3};

const IU_PER_MM: f32 = 1_000_000.0;

pub fn transparency_control(gray_color_value: f32, transparency: f32) -> f32 {
    let aaa = transparency * transparency * transparency;
    let mut ca = 1.0 - transparency;
    ca = 1.00 - 1.05 * ca * ca * ca;
    (gray_color_value * ca + aaa).min(1.0).max(0.0)
}

pub struct RaytraceMaterials {
    pub defaults: MaterialDefaults,
    pub copper: Arc<Material>,
    pub non_plated_copper: Arc<Material>,
    pub paste: Arc<Material>,
    pub silk_s: Arc<Material>,
    pub solder_mask: Arc<Material>,
    pub epoxy_board: Arc<Material>,
    pub floor: Arc<Material>,
    pub plastic: Option<MaterialGenerator>,
    pub shiny_plastic: Option<MaterialGenerator>,
    pub brushed_metal: Option<MaterialGenerator>,
}

fn rgb([r, g, b, _]: [f32; 4]) -> Vec3 {
    [r, g, b]
}

fn clamp3(v: Vec3, low: f32, high: f32) -> Vec3 {
    v.map(|c| c.max(low).min(high))
}

fn product(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] * b[i])
}

pub fn setup_materials(adapter: &BoardAdapter) -> RaytraceMaterials {
    let cfg = &adapter.cfg;
    let defaults = MaterialDefaults {
        refraction_ray_count: cfg.render_raytrace_nrsamples_refractions as u32,
        reflection_ray_count: cfg.render_raytrace_nrsamples_reflections as u32,
        refraction_recursion_count: cfg.render_raytrace_recursivelevel_refractions as u32,
        reflection_recursion_count: cfg.render_raytrace_recursivelevel_reflections as u32,
    };
    let mm_to_3d_units = IU_PER_MM * adapter.biu_to_3d_units as f32;
    let procedural = cfg.render_raytrace_procedural_textures;
    let board_material = MaterialGenerator::board_normal(0.40 * mm_to_3d_units);
    let copper_material = MaterialGenerator::copper_normal(4.0 * mm_to_3d_units, Some(board_material.clone()));
    let plated_copper_material = MaterialGenerator::plated_copper_normal(0.5 * mm_to_3d_units);
    let solder_mask_material = MaterialGenerator::solder_mask_normal(Some(board_material.clone()));
    let silk_screen_material = MaterialGenerator::silk_screen_normal(0.25 * mm_to_3d_units);
    let generator = |value: &MaterialGenerator| procedural.then(|| value.clone());

    let copper_specular_linear = convert_srgb_to_linear(clamp3(scale(rgb(adapter.copper_color), 0.5).map(|c| c + 0.25), 0.0, 1.0));
    let mut copper = Material::new(convert_srgb_to_linear(scale(rgb(adapter.copper_color), 0.3)), [0.0; 3], copper_specular_linear, 0.4 * 128.0, 0.0, 0.0, &defaults);
    copper.generator = generator(&plated_copper_material);

    let mut non_plated_copper =
        Material::new(convert_srgb_to_linear([0.191, 0.073, 0.022]), [0.0; 3], [0.256, 0.137, 0.086], 0.15 * 128.0, 0.0, 0.0, &defaults);
    non_plated_copper.generator = generator(&copper_material);

    let paste_linear = convert_srgb_to_linear(rgb(adapter.solder_paste_color));
    let paste = Material::new(product(paste_linear, paste_linear), [0.0; 3], product(paste_linear, paste_linear), 0.10 * 128.0, 0.0, 0.0, &defaults);

    let silk_top_linear = convert_srgb_to_linear(rgb(adapter.silk_screen_color_top));
    let mut silk_s = Material::new(
        convert_srgb_to_linear([0.11; 3]),
        [0.0; 3],
        clamp3(silk_top_linear.map(|c| 1.0 - c), 0.0, 0.10),
        0.078125 * 128.0,
        0.0,
        0.0,
        &defaults,
    );
    silk_s.generator = generator(&silk_screen_material);

    let mask = adapter.solder_mask_color_top;
    let solder_mask_gray = (mask[0] + mask[1] + mask[2]) / 3.0;
    let solder_mask_transparency = transparency_control(solder_mask_gray, 1.0 - mask[3]);
    let min_solder_mask_shininess = 0.85 * 128.0;
    let max_solder_mask_shininess = 512.0;
    let solder_mask_shininess = min_solder_mask_shininess + (max_solder_mask_shininess - min_solder_mask_shininess) * (1.0 - solder_mask_gray);
    let solder_mask_reflection = (solder_mask_gray * 0.3).max(0.02).min(0.16);
    let mut solder_mask = Material::new(
        scale(convert_srgb_to_linear(rgb(mask)), 0.10),
        [0.0; 3],
        [(solder_mask_gray * 2.0).max(0.30).min(1.0); 3],
        solder_mask_shininess,
        solder_mask_transparency,
        solder_mask_reflection,
        &defaults,
    );
    solder_mask.cast_shadows = true;
    solder_mask.refraction_ray_count = 1;
    solder_mask.generator = generator(&solder_mask_material);

    let mut epoxy_board = Material::new(
        convert_srgb_to_linear([16.0 / 255.0, 14.0 / 255.0, 10.0 / 255.0]),
        [0.0; 3],
        convert_srgb_to_linear([10.0 / 255.0, 8.0 / 255.0, 10.0 / 255.0]),
        0.1 * 128.0,
        1.0 - adapter.board_body_color[3],
        0.0,
        &defaults,
    );
    epoxy_board.absorbance = 10.0;
    epoxy_board.generator = generator(&board_material);

    let bg_top = convert_srgb_to_linear(rgb(adapter.bg_color_top));
    let mut floor = Material::new(scale(bg_top, 0.125), [0.0; 3], bg_top.map(|c| (1.0 - c) / 3.0), 0.10 * 128.0, 1.0, 0.50, &defaults);
    floor.cast_shadows = false;
    floor.reflection_recursion_count = 1;

    RaytraceMaterials {
        defaults,
        copper: Arc::new(copper),
        non_plated_copper: Arc::new(non_plated_copper),
        paste: Arc::new(paste),
        silk_s: Arc::new(silk_s),
        solder_mask: Arc::new(solder_mask),
        epoxy_board: Arc::new(epoxy_board),
        floor: Arc::new(floor),
        plastic: generator(&MaterialGenerator::plastic_normal(0.05 * mm_to_3d_units)),
        shiny_plastic: generator(&MaterialGenerator::plastic_shine_normal(0.1 * mm_to_3d_units)),
        brushed_metal: generator(&MaterialGenerator::brushed_metal_normal(0.05 * mm_to_3d_units)),
    }
}
