// Port of KiCad 10.0.8 3d-viewer/3d_rendering/raytracing/light.h.

use crate::model3d::glm::{length, normalize, scale, sub, Vec3};

pub struct LightParameters {
    pub vector_to_light: Vec3,
    pub light_color: Vec3,
    pub distance: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LightKind {
    Point { position: Vec3, color: Vec3, att_constant: f32, att_linear: f32, att_exp: f32 },
    Directional { inv_direction: Vec3, color: Vec3 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Light {
    pub kind: LightKind,
    pub cast_shadow: bool,
}

impl Light {
    pub fn point(position: Vec3, color: Vec3) -> Light {
        Light { kind: LightKind::Point { position, color, att_constant: 0.9, att_linear: 0.0005, att_exp: 0.001 }, cast_shadow: true }
    }

    pub fn directional([direction_r, direction_g, direction_b]: Vec3, color: Vec3) -> Light {
        Light { kind: LightKind::Directional { inv_direction: normalize([-direction_r, -direction_g, -direction_b]), color }, cast_shadow: true }
    }

    pub fn set_direction(&mut self, [direction_x, direction_y, direction_z]: Vec3) {
        if let LightKind::Directional { inv_direction, .. } = &mut self.kind {
            *inv_direction = [-direction_x, -direction_y, -direction_z];
        }
    }

    pub fn get_light_parameters(&self, hit_point: Vec3) -> LightParameters {
        match &self.kind {
            LightKind::Point { position, color, att_constant, att_linear, att_exp } => {
                let vector_light = sub(*position, hit_point);
                let distance = length(vector_light);
                let vector_to_light = scale(vector_light, 1.0 / distance);
                let att = 1.0 / (att_constant + att_linear * distance + att_exp * distance * distance);
                let light_color = if att <= 0.0 { [0.0; 3] } else { scale(*color, att) };
                LightParameters { vector_to_light, light_color, distance }
            }
            LightKind::Directional { inv_direction, color } => LightParameters { vector_to_light: *inv_direction, light_color: *color, distance: f32::INFINITY },
        }
    }
}
