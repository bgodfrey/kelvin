// Port of KiCad 10.0.8 3d-viewer/3d_rendering/raytracing/render_3d_raytrace_base.cpp (render, renderTracing,
// renderBlockTracing, renderRayPackets, renderAntiAliasPackets, postProcessShading, postProcessBlurFinish, shadeHit,
// initializeBlockPositions and IntersectBoardItem), raytracing/raypacket.cpp (the ray generation of RAYPACKET), 3d_math.h
// (Refract) and render_3d_raytrace_ram.cpp (the output buffer). The ray packet is 64 rays that the tracer intersects one
// by one with the whole BVH: the frustum culling of bvh_packet_traversal.cpp only skips rays that miss anyway. The
// random numbers come from one generator per block, so a picture is the same on each run. The blocks run in rows,
// not on the Hilbert curve of the C++, because the picture is written when all blocks are done.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

use super::color_space::{convert_linear_to_srgb, convert_srgb_to_linear};
use super::fastmath::FastRand;
use super::hit_info::HitInfo;
use super::light::Light;
use super::post_shader::PostShaderSsao;
use super::ray::Ray;
use super::scene::RaytraceScene;
use kelvin_engine::pcb::model3d::viewer::board_adapter::BoardAdapter;
use kelvin_engine::pcb::model3d::viewer::board_item_ref::BoardItemRef;
use crate::model3d::camera::{ProjectionType, TrackBall};
use crate::model3d::glm::{add, dot, normalize, scale, sub, Vec3};
use crate::model3d::raytrace_buffer::real_buffer;

const RAYPACKET_DIM: usize = 8;
const RAYPACKET_RAYS_PER_PACKET: usize = RAYPACKET_DIM * RAYPACKET_DIM;
const DISP_FACTOR: f32 = 0.075;

type Vec4 = [f32; 4];

#[derive(Debug, Clone)]
pub struct TraceSettings {
    pub anti_aliasing: bool,
    pub shadows: bool,
    pub post_processing: bool,
    pub reflections: bool,
    pub refractions: bool,
    pub nrsamples_shadows: u32,
    pub spread_shadows: f32,
    pub spread_reflections: f32,
    pub spread_refractions: f32,
}

impl TraceSettings {
    pub fn from_adapter(adapter: &BoardAdapter) -> TraceSettings {
        let cfg = &adapter.cfg;
        TraceSettings {
            anti_aliasing: cfg.render_raytrace_anti_aliasing,
            shadows: cfg.render_raytrace_shadows,
            post_processing: cfg.render_raytrace_post_processing,
            reflections: cfg.render_raytrace_reflections,
            refractions: cfg.render_raytrace_refractions,
            nrsamples_shadows: cfg.render_raytrace_nrsamples_shadows.max(1) as u32,
            spread_shadows: cfg.render_raytrace_spread_shadows,
            spread_reflections: cfg.render_raytrace_spread_reflections,
            spread_refractions: cfg.render_raytrace_spread_refractions,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TracedPicture {
    pub size: [u32; 2],
    pub offset: [u32; 2],
    pub rgba: Vec<u8>,
}

fn v4_add(a: Vec4, b: Vec4) -> Vec4 {
    std::array::from_fn(|i| a[i] + b[i])
}

fn v4_scale(a: Vec4, factor: f32) -> Vec4 {
    a.map(|c| c * factor)
}

fn v4_mul(a: Vec4, b: Vec4) -> Vec4 {
    std::array::from_fn(|i| a[i] * b[i])
}

fn v4_min(a: Vec4, limit: f32) -> Vec4 {
    a.map(|c| c.min(limit))
}

fn premultiply_alpha(input: Vec4) -> Vec4 {
    [input[0] * input[3], input[1] * input[3], input[2] * input[3], input[3]]
}

fn convert_srgba_to_linear([r, g, b, a]: Vec4) -> Vec4 {
    let [r, g, b] = convert_srgb_to_linear([r, g, b]);
    [r, g, b, a]
}

fn convert_linear_to_srgba([r, g, b, a]: Vec4) -> Vec4 {
    let [r, g, b] = convert_linear_to_srgb([r, g, b]);
    [r, g, b, a]
}

pub fn refract(in_vector: Vec3, normal: Vec3, rin_over_rout: f32) -> Option<Vec3> {
    let cos_theta_i = -dot(normal, in_vector);
    let sin2_theta_i = (1.0 - cos_theta_i * cos_theta_i).max(0.0);
    let sin2_theta_t = rin_over_rout * rin_over_rout * sin2_theta_i;
    if sin2_theta_t >= 1.0 {
        return None;
    }
    let cos_theta_t = (1.0 - sin2_theta_t).sqrt();
    Some(normalize(add(scale(in_vector, rin_over_rout), scale(normal, rin_over_rout * cos_theta_i - cos_theta_t))))
}

#[derive(Clone, Copy)]
struct PacketHit {
    hit_info: HitInfo,
    hit_result: bool,
}

fn packet_init() -> PacketHit {
    PacketHit { hit_info: HitInfo { t_hit: f32::INFINITY, acc_node_info: 0, hit_normal: [0.0; 3], shadow_factor: 1.0, ..HitInfo::default() }, hit_result: false }
}

struct Tracer<'a> {
    scene: &'a RaytraceScene,
    lights: Vec<Light>,
    camera: &'a TrackBall,
    settings: &'a TraceSettings,
    bg_top: Vec4,
    bg_bottom: Vec4,
    window_size: [u32; 2],
    offset: [u32; 2],
}

struct BlockPixels {
    pixels: [[u8; 4]; RAYPACKET_RAYS_PER_PACKET],
    ssao: Option<Vec<([f32; 3], Vec4, Vec3, f32, f32)>>,
}

fn final_color(color: Vec4, apply_color_space_conversion: bool) -> [u8; 4] {
    let color = if apply_color_space_conversion { convert_linear_to_srgba(color) } else { color };
    color.map(|c| ((c * 255.0) as i32).clamp(0, 255) as u8)
}

impl Tracer<'_> {
    fn intersect(&self, ray: &Ray, hit_info: &mut HitInfo) -> bool {
        self.scene.accelerator.intersect(&self.scene.container.objects, ray, hit_info)
    }

    fn intersect_p(&self, ray: &Ray, max_distance: f32) -> bool {
        self.scene.accelerator.intersect_p(&self.scene.container.objects, ray, max_distance)
    }

    fn shade_hit(&self, bg_color: Vec4, ray: &Ray, hit_info: &mut HitInfo, is_inside_object: bool, recursive_level: u32, is_test_shadow: bool, rng: &mut FastRand) -> Vec4 {
        let object = &self.scene.container.objects[hit_info.hit_object.expect("a hit has an object")];
        let material = &object.material;
        let mut out_color = [
            material.emissive_color[0] + material.ambient_color[0],
            material.emissive_color[1] + material.ambient_color[1],
            material.emissive_color[2] + material.ambient_color[2],
            1.0,
        ];
        if recursive_level > 7 {
            return out_color;
        }
        let hit_point = add(hit_info.hit_point, scale(hit_info.hit_normal, self.scene.non_copper_layer_thickness * 0.6));
        let diffuse = object.diffuse_color(hit_info);
        let diffuse_color_obj = [diffuse[0], diffuse[1], diffuse[2], 1.0];
        let mut shadow_att_factor_sum = 0.0;
        let mut nr_lights_that_can_cast_shadows = 0u32;
        for light in &self.lights {
            let parameters = light.get_light_parameters(hit_point);
            let (vector_to_light, color_of_light, dist_to_light) = (parameters.vector_to_light, parameters.light_color, parameters.distance);
            let n_dot_l = dot(hit_info.hit_normal, vector_to_light);
            if n_dot_l >= f32::EPSILON {
                let mut shadow_att_factor_light = 1.0;
                if is_test_shadow && light.cast_shadow {
                    nr_lights_that_can_cast_shadows += 1;
                    if recursive_level > 0 {
                        let ray_to_light = Ray::init(hit_point, vector_to_light);
                        if self.intersect_p(&ray_to_light, dist_to_light) {
                            shadow_att_factor_light = 0.0;
                        }
                    } else {
                        let samples = self.settings.nrsamples_shadows;
                        let shadow_inc_factor = 1.0 / samples as f32;
                        for i in 0..samples {
                            let ray_to_light = if i == 0 {
                                Ray::init(hit_point, vector_to_light)
                            } else {
                                let unif_vector = rng.uniform_random_hemisphere_direction();
                                Ray::init(hit_point, normalize(add(vector_to_light, scale(unif_vector, self.settings.spread_shadows))))
                            };
                            if self.intersect_p(&ray_to_light, dist_to_light) {
                                shadow_att_factor_light -= shadow_inc_factor;
                            }
                        }
                    }
                    shadow_att_factor_sum += shadow_att_factor_light;
                }
                let [shaded_r, shaded_g, shaded_b] = material.shade(ray, hit_info, n_dot_l, diffuse, vector_to_light, color_of_light, shadow_att_factor_light);
                out_color = v4_add(out_color, [shaded_r, shaded_g, shaded_b, 1.0]);
            }
        }
        hit_info.shadow_factor = if nr_lights_that_can_cast_shadows > 0 { (shadow_att_factor_sum / (nr_lights_that_can_cast_shadows as f32 * 1.0)).max(0.0) } else { 1.0 };
        out_color = v4_min(out_color, 1.0);
        if material.reflection > 0.0 && self.settings.reflections && recursive_level < material.reflection_recursion_count {
            let samples = material.reflection_ray_count;
            let mut sum_color = [0.0f32; 4];
            let reflect_vector = sub(ray.dir, scale(hit_info.hit_normal, 2.0 * dot(ray.dir, hit_info.hit_normal)));
            for i in 0..samples {
                let reflected_ray = if i == 0 {
                    Ray::init(hit_point, reflect_vector)
                } else {
                    Ray::init(hit_point, normalize(add(reflect_vector, scale(rng.uniform_random_hemisphere_direction(), self.settings.spread_reflections))))
                };
                let mut reflected_hit = HitInfo { t_hit: f32::INFINITY, ..HitInfo::default() };
                if self.intersect(&reflected_ray, &mut reflected_hit) {
                    let shaded = self.shade_hit(bg_color, &reflected_ray, &mut reflected_hit, false, recursive_level + 1, is_test_shadow, rng);
                    let specular = [material.specular_color[0], material.specular_color[1], material.specular_color[2], 1.0];
                    let falloff = material.reflection * (1.0 / (1.0 + 0.75 * reflected_hit.t_hit * reflected_hit.t_hit));
                    sum_color = v4_add(sum_color, v4_scale(v4_mul(v4_add(diffuse_color_obj, specular), shaded), falloff));
                }
            }
            out_color = v4_add(out_color, v4_scale(sum_color, 1.0 / samples as f32));
        }
        let obj_transparency = object.model_transparency;
        if obj_transparency > 0.0 && self.settings.refractions && recursive_level < material.refraction_recursion_count {
            let air_index = 1.000_293;
            let glass_index = 1.49;
            let air_over_glass = air_index / glass_index;
            let glass_over_air = glass_index / air_index;
            let refraction_ratio = if is_inside_object { glass_over_air } else { air_over_glass };
            if let Some(refracted_vector) = refract(ray.dir, hit_info.hit_normal, refraction_ratio) {
                let start_point = ray.at(hit_info.t_hit + self.scene.non_copper_layer_thickness * 0.25);
                let samples = material.refraction_ray_count;
                let mut sum_color = [0.0f32; 4];
                for i in 0..samples {
                    let refracted_ray = if i == 0 {
                        Ray::init(start_point, refracted_vector)
                    } else {
                        Ray::init(start_point, normalize(add(refracted_vector, scale(rng.uniform_random_hemisphere_direction(), self.settings.spread_refractions))))
                    };
                    let mut refracted_hit = HitInfo { t_hit: f32::INFINITY, ..HitInfo::default() };
                    let mut refracted_color = bg_color;
                    if self.intersect(&refracted_ray, &mut refracted_hit) {
                        refracted_color = self.shade_hit(bg_color, &refracted_ray, &mut refracted_hit, !is_inside_object, recursive_level + 1, false, rng);
                        let absorbance: Vec4 = std::array::from_fn(|c| (1.0 - diffuse_color_obj[c]) * (1.0 - obj_transparency) * material.absorbance * refracted_hit.t_hit);
                        let transparency: Vec4 = absorbance.map(|a| 1.0 / (a + 1.0));
                        sum_color = v4_add(sum_color, v4_mul(refracted_color, transparency));
                    } else {
                        sum_color = v4_add(sum_color, refracted_color);
                    }
                }
                out_color = v4_add(v4_scale(out_color, 1.0 - obj_transparency), v4_scale(sum_color, obj_transparency / samples as f32));
            } else {
                out_color = v4_add(v4_scale(out_color, 1.0 - obj_transparency), v4_scale(bg_color, obj_transparency));
            }
        }
        out_color
    }

    fn init_rays(&self, window_position: [f32; 2], displacement: [f32; 2], rng: &mut FastRand) -> [Ray; RAYPACKET_RAYS_PER_PACKET] {
        std::array::from_fn(|i| {
            let (x, y) = (i % RAYPACKET_DIM, i / RAYPACKET_DIM);
            let position = [window_position[0] + x as f32 + rng.rand_float() * displacement[0], window_position[1] + y as f32 + rng.rand_float() * displacement[1]];
            let (origin, direction) = self.camera.make_ray_f(position);
            Ray::init(origin, direction)
        })
    }

    fn intersect_packet(&self, rays: &[Ray; RAYPACKET_RAYS_PER_PACKET]) -> ([PacketHit; RAYPACKET_RAYS_PER_PACKET], bool) {
        let mut hits = [packet_init(); RAYPACKET_RAYS_PER_PACKET];
        let mut any_hit = false;
        for (ray, hit) in rays.iter().zip(hits.iter_mut()) {
            if self.intersect(ray, &mut hit.hit_info) {
                hit.hit_result = true;
                any_hit = true;
            }
        }
        (hits, any_hit)
    }

    fn render_ray_packets(&self, bg_color_y: &[Vec4; RAYPACKET_DIM], rays: &[Ray; RAYPACKET_RAYS_PER_PACKET], hits: &mut [PacketHit; RAYPACKET_RAYS_PER_PACKET], is_test_shadow: bool, rng: &mut FastRand) -> [Vec4; RAYPACKET_RAYS_PER_PACKET] {
        std::array::from_fn(|i| {
            let y = i / RAYPACKET_DIM;
            if hits[i].hit_result { self.shade_hit(bg_color_y[y], &rays[i], &mut hits[i].hit_info, false, 0, is_test_shadow, rng) } else { bg_color_y[y] }
        })
    }

    fn render_anti_alias_packets(&self, bg_color_y: &[Vec4; RAYPACKET_DIM], hit_x0y0: &[PacketHit], hit_aa_x1y1: &[PacketHit], rays: &[Ray], out: &mut [Vec4], rng: &mut FastRand) {
        let is_test_shadow = self.settings.shadows;
        for y in 0..RAYPACKET_DIM {
            for x in 0..RAYPACKET_DIM {
                let i = y * RAYPACKET_DIM + x;
                let ray_aa = &rays[i];
                let mut hit_aa = HitInfo { t_hit: f32::INFINITY, acc_node_info: 0, ..HitInfo::default() };
                let mut hitted = false;
                let idx0y1 = x + RAYPACKET_DIM * (y + 1);
                let idx1y1 = (x + 1) + RAYPACKET_DIM * (y + 1);
                let nodex0y0 = hit_x0y0[i].hit_info.acc_node_info;
                let node_aa_x0y0 = hit_aa_x1y1[i].hit_info.acc_node_info;
                let nodex1y0 = if x < RAYPACKET_DIM - 1 { hit_x0y0[i + 1].hit_info.acc_node_info } else { 0 };
                let nodex0y1 = if y < RAYPACKET_DIM - 1 && idx0y1 < RAYPACKET_RAYS_PER_PACKET { hit_x0y0[idx0y1].hit_info.acc_node_info } else { 0 };
                let nodex1y1 = if x < RAYPACKET_DIM - 1 && y < RAYPACKET_DIM - 1 && idx1y1 < RAYPACKET_RAYS_PER_PACKET { hit_x0y0[idx1y1].hit_info.acc_node_info } else { 0 };
                if (nodex0y0 != nodex1y0 && nodex1y0 != 0) || (nodex0y0 != nodex0y1 && nodex0y1 != 0) || (nodex0y0 != nodex1y1 && nodex1y1 != 0) || nodex0y0 != node_aa_x0y0 {
                    let try_node = |node: u32, hit_aa: &mut HitInfo, hitted: &mut bool| {
                        *hitted |= self.scene.accelerator.intersect_from_node(&self.scene.container.objects, ray_aa, hit_aa, node);
                    };
                    if nodex0y0 != 0 {
                        try_node(nodex0y0, &mut hit_aa, &mut hitted);
                    }
                    if nodex1y0 != 0 && nodex0y0 != nodex1y0 {
                        try_node(nodex1y0, &mut hit_aa, &mut hitted);
                    }
                    if nodex0y1 != 0 && nodex0y0 != nodex0y1 && nodex1y0 != nodex0y1 {
                        try_node(nodex0y1, &mut hit_aa, &mut hitted);
                    }
                    if nodex1y1 != 0 && nodex0y0 != nodex1y1 && nodex0y1 != nodex1y1 && nodex1y0 != nodex1y1 {
                        try_node(nodex1y1, &mut hit_aa, &mut hitted);
                    }
                    if node_aa_x0y0 != 0 && nodex0y0 != node_aa_x0y0 && nodex0y1 != node_aa_x0y0 && nodex1y0 != node_aa_x0y0 && nodex1y1 != node_aa_x0y0 {
                        try_node(node_aa_x0y0, &mut hit_aa, &mut hitted);
                    }
                    if hitted {
                        out[i] = self.shade_hit(bg_color_y[y], ray_aa, &mut hit_aa, false, 0, is_test_shadow, rng);
                    } else if self.intersect(ray_aa, &mut hit_aa) {
                        out[i] = self.shade_hit(bg_color_y[y], ray_aa, &mut hit_aa, false, 0, is_test_shadow, rng);
                    }
                }
            }
        }
    }

    fn render_block_tracing(&self, [block_pos_x, block_pos_y]: [u32; 2], block_index: usize) -> BlockPixels {
        let mut rng = FastRand::new(0x9E37_79B9u32.wrapping_mul(block_index as u32 + 1));
        let [block_pos_i_x, block_pos_i_y] = [(block_pos_x + self.offset[0]) as i32, (block_pos_y + self.offset[1]) as i32];
        let rand_disp = if self.camera.projection_type == ProjectionType::Ortho { [0.0, 0.0] } else { [DISP_FACTOR, DISP_FACTOR] };
        let rays = self.init_rays([block_pos_i_x as f32 + rand_disp[0], block_pos_i_y as f32 + rand_disp[1]], rand_disp, &mut rng);
        let mut bg_color = [[0.0f32; 4]; RAYPACKET_DIM];
        for (y, color) in (0..).zip(&mut bg_color) {
            let pos_y_factor = (block_pos_i_y + y) as f32 / self.window_size[1] as f32;
            *color = v4_add(v4_scale(self.bg_top, pos_y_factor), v4_scale(self.bg_bottom, 1.0 - pos_y_factor));
        }
        let post = self.settings.post_processing;
        let (mut hits_x0y0, any_hit) = self.intersect_packet(&rays);
        if !any_hit {
            let mut pixels = [[0u8; 4]; RAYPACKET_RAYS_PER_PACKET];
            let mut ssao = post.then(Vec::new);
            for y in 0..RAYPACKET_DIM {
                for x in 0..RAYPACKET_DIM {
                    pixels[y * RAYPACKET_DIM + x] = final_color(bg_color[y], !post);
                    if let Some(ssao) = ssao.as_mut() {
                        ssao.push(([0.0; 3], bg_color[y], [0.0; 3], 0.0, 1.0));
                    }
                }
            }
            return BlockPixels { pixels, ssao };
        }
        let mut hit_color_x0y0 = self.render_ray_packets(&bg_color, &rays, &mut hits_x0y0, self.settings.shadows, &mut rng);
        if self.settings.anti_aliasing {
            let rays_aa_x1y1 = self.init_rays([block_pos_i_x as f32 + 0.5, block_pos_i_y as f32 + 0.5], rand_disp, &mut rng);
            let (mut hits_aa_x1y1, any_aa) = self.intersect_packet(&rays_aa_x1y1);
            let hit_color_aa_x1y1: [Vec4; RAYPACKET_RAYS_PER_PACKET] = if !any_aa {
                std::array::from_fn(|i| bg_color[i / RAYPACKET_DIM])
            } else {
                self.render_ray_packets(&bg_color, &rays_aa_x1y1, &mut hits_aa_x1y1, self.settings.shadows, &mut rng)
            };
            let average: [Vec4; RAYPACKET_RAYS_PER_PACKET] = std::array::from_fn(|i| v4_scale(v4_add(hit_color_x0y0[i], hit_color_aa_x1y1[i]), 0.5));
            let mut hit_color_aa_x1y0 = average;
            let mut hit_color_aa_x0y1 = average;
            let mut hit_color_aa_x0y1_half = average;
            let rays_x1y0 = self.init_rays([block_pos_i_x as f32 + 0.5 - rand_disp[0], block_pos_i_y as f32 + rand_disp[1]], rand_disp, &mut rng);
            let rays_x0y1 = self.init_rays([block_pos_i_x as f32 + rand_disp[0], block_pos_i_y as f32 + 0.5 - rand_disp[1]], rand_disp, &mut rng);
            let rays_half = self.init_rays([block_pos_i_x as f32 + 0.25 - rand_disp[0], block_pos_i_y as f32 + 0.25 - rand_disp[1]], rand_disp, &mut rng);
            self.render_anti_alias_packets(&bg_color, &hits_x0y0, &hits_aa_x1y1, &rays_x1y0, &mut hit_color_aa_x1y0, &mut rng);
            self.render_anti_alias_packets(&bg_color, &hits_x0y0, &hits_aa_x1y1, &rays_x0y1, &mut hit_color_aa_x0y1, &mut rng);
            self.render_anti_alias_packets(&bg_color, &hits_x0y0, &hits_aa_x1y1, &rays_half, &mut hit_color_aa_x0y1_half, &mut rng);
            for i in 0..RAYPACKET_RAYS_PER_PACKET {
                let sum = v4_add(v4_add(v4_add(v4_add(hit_color_x0y0[i], hit_color_aa_x1y1[i]), hit_color_aa_x1y0[i]), hit_color_aa_x0y1[i]), hit_color_aa_x0y1_half[i]);
                hit_color_x0y0[i] = v4_scale(sum, 1.0 / 5.0);
            }
        }
        let mut pixels = [[0u8; 4]; RAYPACKET_RAYS_PER_PACKET];
        let mut ssao = post.then(Vec::new);
        for i in 0..RAYPACKET_RAYS_PER_PACKET {
            let color = hit_color_x0y0[i];
            if let Some(ssao) = ssao.as_mut() {
                if hits_x0y0[i].hit_result {
                    let hit = &hits_x0y0[i].hit_info;
                    ssao.push((hit.hit_normal, color, rays[i].at(hit.t_hit), hit.t_hit, hit.shadow_factor));
                } else {
                    ssao.push(([0.0; 3], color, [0.0; 3], 0.0, 1.0));
                }
            }
            pixels[i] = final_color(color, !post);
        }
        BlockPixels { pixels, ssao }
    }
}

impl TracedPicture {
    pub fn top_down_rgba(&self) -> Vec<u8> {
        let stride = self.size[0] as usize * 4;
        self.rgba.chunks(stride).rev().flatten().copied().collect()
    }
}

pub fn render_picture(scene: &RaytraceScene, camera: &TrackBall, settings: &TraceSettings, bg_color_top: Vec4, bg_color_bottom: Vec4, window_size: [u32; 2], threads: usize, cancel: &AtomicBool) -> Option<TracedPicture> {
    let (real_size, offset) = real_buffer((window_size[0], window_size[1]))?;
    let (real_size, offset) = ([real_size.0, real_size.1], [offset.0, offset.1]);
    let mut lights = scene.lights.clone();
    if let Some(index) = scene.camera_light {
        lights[index].set_direction(camera.dir);
    }
    let tracer = Tracer {
        scene,
        lights,
        camera,
        settings,
        bg_top: convert_srgba_to_linear(premultiply_alpha(bg_color_top)),
        bg_bottom: convert_srgba_to_linear(premultiply_alpha(bg_color_bottom)),
        window_size,
        offset,
    };
    let blocks_x = real_size[0] as usize / RAYPACKET_DIM;
    let blocks_y = real_size[1] as usize / RAYPACKET_DIM;
    let block_count = blocks_x * blocks_y;
    let next_block = AtomicUsize::new(0);
    let results: Mutex<Vec<(usize, BlockPixels)>> = Mutex::new(Vec::with_capacity(block_count));
    std::thread::scope(|scope| {
        for _ in 0..threads.max(1) {
            scope.spawn(|| {
                let mut local = Vec::new();
                loop {
                    let index = next_block.fetch_add(1, Ordering::Relaxed);
                    if index >= block_count || cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let block_pos = [(index % blocks_x * RAYPACKET_DIM) as u32, (index / blocks_x * RAYPACKET_DIM) as u32];
                    local.push((index, tracer.render_block_tracing(block_pos, index)));
                }
                results.lock().expect("a worker does not panic while it holds the lock").extend(local);
            });
        }
    });
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    let width = real_size[0] as usize;
    let mut rgba = vec![0u8; width * real_size[1] as usize * 4];
    let mut shader = settings.post_processing.then(|| PostShaderSsao::new(real_size));
    for (index, block) in results.into_inner().expect("the lock is not poisoned") {
        let [block_pos_x, block_pos_y] = [index % blocks_x * RAYPACKET_DIM, index / blocks_x * RAYPACKET_DIM];
        for y in 0..RAYPACKET_DIM {
            for x in 0..RAYPACKET_DIM {
                let i = y * RAYPACKET_DIM + x;
                let at = ((block_pos_y + y) * width + block_pos_x + x) * 4;
                rgba[at..at + 4].copy_from_slice(&block.pixels[i]);
                if let (Some(shader), Some(ssao)) = (shader.as_mut(), block.ssao.as_ref()) {
                    let (normal, color, position, depth, shadow) = ssao[i];
                    shader.set_pixel_data((block_pos_x + x) as u32, (block_pos_y + y) as u32, normal, color, position, depth, shadow);
                }
            }
        }
    }
    if let Some(mut shader) = shader {
        shader.is_using_shadows = settings.shadows;
        let height = real_size[1] as usize;
        let shaded_rows: Mutex<Vec<(usize, Vec<Vec3>)>> = Mutex::new(Vec::with_capacity(height));
        let next_row = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..threads.max(1) {
                scope.spawn(|| {
                    loop {
                        let y = next_row.fetch_add(1, Ordering::Relaxed);
                        if y >= height {
                            break;
                        }
                        let mut rng = FastRand::new(y as u32 + 1);
                        let row: Vec<Vec3> = (0..width).map(|x| shader.shade([x as i32, y as i32], &mut rng)).collect();
                        shaded_rows.lock().expect("a worker does not panic while it holds the lock").push((y, row));
                    }
                });
            }
        });
        for (y, row) in shaded_rows.into_inner().expect("the lock is not poisoned") {
            for (x, value) in row.into_iter().enumerate() {
                shader.shaded_buffer[y * width + x] = value;
            }
        }
        let next_row = AtomicUsize::new(0);
        let output_rows: Mutex<Vec<(usize, Vec<[u8; 4]>)>> = Mutex::new(Vec::with_capacity(height));
        std::thread::scope(|scope| {
            for _ in 0..threads.max(1) {
                scope.spawn(|| {
                    loop {
                        let y = next_row.fetch_add(1, Ordering::Relaxed);
                        if y >= height {
                            break;
                        }
                        let row: Vec<[u8; 4]> = (0..width)
                            .map(|x| {
                                let blurred = shader.blur([x as i32, y as i32]);
                                let origin = convert_linear_to_srgba(shader.color_at_not_protected(x as i32, y as i32));
                                final_color(shader.apply_shade_color(origin, blurred), false)
                            })
                            .collect();
                        output_rows.lock().expect("a worker does not panic while it holds the lock").push((y, row));
                    }
                });
            }
        });
        for (y, row) in output_rows.into_inner().expect("the lock is not poisoned") {
            for (x, pixel) in row.into_iter().enumerate() {
                rgba[(y * width + x) * 4..(y * width + x) * 4 + 4].copy_from_slice(&pixel);
            }
        }
    }
    Some(TracedPicture { size: real_size, offset, rgba })
}

pub fn intersect_board_item(scene: &RaytraceScene, ray: &Ray) -> Option<BoardItemRef> {
    let mut hit_info = HitInfo { t_hit: f32::INFINITY, ..HitInfo::default() };
    if scene.accelerator.intersect(&scene.container.objects, ray, &mut hit_info) {
        return hit_info.hit_object.and_then(|index| scene.container.objects[index].board_item);
    }
    None
}
