// Port of KiCad 10.0.8 3d-viewer/3d_rendering/raytracing/material.cpp (MATERIAL, BLINN_PHONG_MATERIAL and the procedural
// normal generators).

use std::f32::consts::PI;
use std::sync::LazyLock;

use crate::model3d::glm::{add, dot, normalize, scale, sub, Vec3};

use super::hit_info::HitInfo;
use super::perlin_noise::PerlinNoise;
use super::ray::Ray;

const AMBIENT_FACTOR: f32 = 1.0 / 6.0;
const SPECULAR_FACTOR: f32 = 1.0;

static PERLIN_NOISE: LazyLock<PerlinNoise> = LazyLock::new(|| PerlinNoise::with_seed(0));

#[derive(Debug, Clone, PartialEq)]
pub enum MaterialGenerator {
    BoardNormal { scale: f32 },
    CopperNormal { scale: f32, board_normal_generator: Option<Box<MaterialGenerator>> },
    PlatedCopperNormal { scale: f32 },
    SolderMaskNormal { copper_normal_generator: Option<Box<MaterialGenerator>> },
    PlasticNormal { scale: f32 },
    PlasticShineNormal { scale: f32 },
    BrushedMetalNormal { scale: f32 },
    SilkScreenNormal { scale: f32 },
}

impl MaterialGenerator {
    pub fn board_normal(scale: f32) -> MaterialGenerator {
        MaterialGenerator::BoardNormal { scale: (2.0 * PI) / scale }
    }

    pub fn copper_normal(scale: f32, board_normal_generator: Option<MaterialGenerator>) -> MaterialGenerator {
        MaterialGenerator::CopperNormal { scale: 1.0 / scale, board_normal_generator: board_normal_generator.map(Box::new) }
    }

    pub fn plated_copper_normal(scale: f32) -> MaterialGenerator {
        MaterialGenerator::PlatedCopperNormal { scale: 1.0 / scale }
    }

    pub fn solder_mask_normal(copper_normal_generator: Option<MaterialGenerator>) -> MaterialGenerator {
        MaterialGenerator::SolderMaskNormal { copper_normal_generator: copper_normal_generator.map(Box::new) }
    }

    pub fn plastic_normal(scale: f32) -> MaterialGenerator {
        MaterialGenerator::PlasticNormal { scale: 1.0 / scale }
    }

    pub fn plastic_shine_normal(scale: f32) -> MaterialGenerator {
        MaterialGenerator::PlasticShineNormal { scale: 1.0 / scale }
    }

    pub fn brushed_metal_normal(scale: f32) -> MaterialGenerator {
        MaterialGenerator::BrushedMetalNormal { scale: 1.0 / scale }
    }

    pub fn silk_screen_normal(scale: f32) -> MaterialGenerator {
        MaterialGenerator::SilkScreenNormal { scale: 1.0 / scale }
    }

    pub fn generate(&self, ray: &Ray, hit_info: &HitInfo) -> Vec3 {
        let noise = &*PERLIN_NOISE;
        match self {
            MaterialGenerator::BoardNormal { scale: factor } => {
                let [hit_pos_x, hit_pos_y, hit_pos_z] = scale(hit_info.hit_point, *factor);
                let x = (hit_pos_x.sin().sin() * 1.5).sin() * 0.06;
                let y = (hit_pos_y.sin().sin() * 1.5).sin() * 0.03;
                let z = -(x + y) + hit_pos_z.sin() * 0.06;
                let noise1 = noise.noise_2d(hit_pos_x * 1.0, hit_pos_y * 0.7) - 0.5;
                let noise2 = noise.noise_2d(hit_pos_x * 0.7, hit_pos_y * 1.0) - 0.5;
                let noise3 = noise.noise_2d(hit_pos_x * 0.3, hit_pos_z * 1.0) - 0.5;
                add(scale([noise1, noise2, -noise3], 0.3), [x, y, z])
            }
            MaterialGenerator::CopperNormal { scale: factor, board_normal_generator } => match board_normal_generator {
                Some(generator) => {
                    let board_normal = generator.generate(ray, hit_info);
                    let hit_pos = scale(hit_info.hit_point, *factor);
                    let value = (noise.noise_2d(hit_pos[0] + board_normal[1] + ray.origin[0] * 0.2, hit_pos[1] + board_normal[0]) - 0.5) * 2.0;
                    let scratch_pattern = noise.noise_2d(value + hit_pos[0] / 100.0, hit_pos[1] * 100.0) - 0.5;
                    let x = scratch_pattern * 0.14;
                    let y = (value + value * scratch_pattern) * 0.14;
                    add([x, y, -(x + y)], scale(board_normal, 0.25))
                }
                None => [0.0; 3],
            },
            MaterialGenerator::PlatedCopperNormal { scale: factor } => {
                let hit_pos = scale(hit_info.hit_point, *factor);
                let noise1 = noise.noise_2d(hit_pos[0], hit_pos[1]) - 0.5;
                let noise2 = noise.noise_2d(hit_pos[1], hit_pos[0]) - 0.5;
                scale([noise1, noise2, 0.0], 0.1)
            }
            MaterialGenerator::SolderMaskNormal { copper_normal_generator } => match copper_normal_generator {
                Some(generator) => scale(generator.generate(ray, hit_info), 0.05),
                None => [0.0; 3],
            },
            MaterialGenerator::PlasticNormal { scale: factor } => {
                let [hit_pos_x, hit_pos_y, hit_pos_z] = scale(hit_info.hit_point, *factor);
                let noise1 = noise.noise(hit_pos_x * 1.0, hit_pos_y * 1.1, hit_pos_z * 1.2) - 0.5;
                let noise2 = noise.noise(hit_pos_x * 1.3, hit_pos_y * 1.0, hit_pos_z * 1.5) - 0.5;
                let noise3 = noise.noise(hit_pos_x * 1.0, hit_pos_y * 1.0, hit_pos_z * 1.8) - 0.5;
                let distance_reduction = 1.0 / (hit_info.t_hit + 0.5);
                [noise1 * distance_reduction, noise2 * distance_reduction, noise3 * distance_reduction]
            }
            MaterialGenerator::PlasticShineNormal { scale: factor } => {
                let [hit_pos_x, hit_pos_y, hit_pos_z] = scale(hit_info.hit_point, *factor);
                let noise1 = noise.noise(hit_pos_x * 0.01, hit_pos_y * 0.01, hit_pos_z * 0.01) - 0.5;
                let noise2 = noise.noise(hit_pos_x * 1.0, hit_pos_y * 1.0, hit_pos_z * 1.6) - 0.5;
                let mut noise3 = noise.noise(hit_pos_x * 1.5, hit_pos_y * 1.5, hit_pos_z * 1.0) - 0.5;
                noise3 = noise3 * noise3 * noise3;
                [noise1 * 0.1, noise2 * 0.2, noise3 * 1.0]
            }
            MaterialGenerator::BrushedMetalNormal { scale: factor } => {
                let [hit_pos_x, hit_pos_y, hit_pos_z] = scale(hit_info.hit_point, *factor);
                let noise1 = noise.noise(hit_pos_x * 1.0, hit_pos_y * 1.1, hit_pos_z * 1.2) - 0.5;
                let noise2 = noise.noise(hit_pos_x * 1.3, hit_pos_y * 1.4, hit_pos_z * 1.5) - 0.5;
                let noise3 = noise.noise(hit_pos_x * 0.1, hit_pos_y * 0.1, hit_pos_z * 1.0) - 0.5;
                [noise1 * 0.15 + noise3 * 0.35, noise2 * 0.25, noise1 * noise2 * noise3]
            }
            MaterialGenerator::SilkScreenNormal { scale: factor } => {
                let [hit_pos_x, hit_pos_y, hit_pos_z] = scale(hit_info.hit_point, *factor);
                let noise1 = noise.noise(hit_pos_x * 2.0, hit_pos_y * 2.0, hit_pos_z);
                let noise2 = noise.noise(hit_pos_x * 0.6, hit_pos_y * 0.6, hit_pos_z);
                let [tx, ty] = [noise1 - 0.5, noise2 - 0.5];
                let [tt_x, tt_y] = [tx * tx, ty * ty];
                [tx * tt_x * tt_x * 100.0, ty * tt_y * tt_y * 100.0, 0.0]
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialDefaults {
    pub refraction_ray_count: u32,
    pub reflection_ray_count: u32,
    pub refraction_recursion_count: u32,
    pub reflection_recursion_count: u32,
}

impl Default for MaterialDefaults {
    fn default() -> MaterialDefaults {
        MaterialDefaults { refraction_ray_count: 4, reflection_ray_count: 3, refraction_recursion_count: 2, reflection_recursion_count: 3 }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Material {
    pub ambient_color: Vec3,
    pub emissive_color: Vec3,
    pub specular_color: Vec3,
    pub reflectivity: f32,
    pub transparency: f32,
    pub absorbance: f32,
    pub reflection: f32,
    pub cast_shadows: bool,
    pub refraction_ray_count: u32,
    pub reflection_ray_count: u32,
    pub refraction_recursion_count: u32,
    pub reflection_recursion_count: u32,
    pub generator: Option<MaterialGenerator>,
}

impl Material {
    pub fn default_material(defaults: &MaterialDefaults) -> Material {
        Material {
            ambient_color: [0.2, 0.2, 0.2],
            emissive_color: [0.0, 0.0, 0.0],
            specular_color: [1.0, 1.0, 1.0],
            reflectivity: 50.2,
            transparency: 0.0,
            absorbance: 1.0,
            reflection: 0.0,
            cast_shadows: true,
            refraction_ray_count: defaults.refraction_ray_count,
            reflection_ray_count: defaults.reflection_ray_count,
            refraction_recursion_count: defaults.refraction_recursion_count,
            reflection_recursion_count: defaults.reflection_recursion_count,
            generator: None,
        }
    }

    pub fn new(ambient: Vec3, emissive: Vec3, specular: Vec3, shininess: f32, transparency: f32, reflection: f32, defaults: &MaterialDefaults) -> Material {
        Material {
            ambient_color: scale(ambient, AMBIENT_FACTOR),
            emissive_color: emissive,
            specular_color: specular,
            reflectivity: shininess,
            transparency: transparency.clamp(0.0, 1.0),
            absorbance: 1.0,
            reflection,
            cast_shadows: true,
            refraction_ray_count: defaults.refraction_ray_count,
            reflection_ray_count: defaults.reflection_ray_count,
            refraction_recursion_count: defaults.refraction_recursion_count,
            reflection_recursion_count: defaults.reflection_recursion_count,
            generator: None,
        }
    }

    pub fn generate(&self, normal: &mut Vec3, ray: &Ray, hit_info: &HitInfo) {
        if let Some(generator) = &self.generator {
            *normal = normalize(add(*normal, generator.generate(ray, hit_info)));
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn shade(&self, ray: &Ray, hit_info: &HitInfo, n_dot_l: f32, diffuse_obj_color: Vec3, dir_to_light: Vec3, light_color: Vec3, shadow_attenuation_factor: f32) -> Vec3 {
        if shadow_attenuation_factor > f32::EPSILON {
            let diffuse = scale(light_color, n_dot_l);
            let h = normalize(sub(dir_to_light, ray.dir));
            let n_dot_h = dot(h, hit_info.hit_normal);
            let intensity_specular = n_dot_h.max(0.0).powf(self.reflectivity);
            let lit = std::array::from_fn(|i| diffuse[i] * diffuse_obj_color[i] + SPECULAR_FACTOR * light_color[i] * intensity_specular * self.specular_color[i]);
            return add(self.ambient_color, scale(lit, shadow_attenuation_factor));
        }
        self.ambient_color
    }
}
