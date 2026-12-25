use kelvin_engine::pcb::model3d::s3d_model::SMaterial;

use crate::model3d::synth::Finish;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Textures {
    pub base_color: usize,
    pub metallic_roughness: usize,
    pub normal: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clearcoat {
    pub factor: f32,
    pub roughness: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub name: String,
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub double_sided: bool,
    pub textures: Option<Textures>,
    pub clearcoat: Option<Clearcoat>,
}

impl Material {
    pub fn solid(name: &str, srgb: [f32; 3], metallic: f32, roughness: f32) -> Material {
        let [r, g, b] = srgb.map(linear);
        Material { name: name.to_owned(), base_color: [r, g, b, 1.0], metallic, roughness, double_sided: false, textures: None, clearcoat: None }
    }
}

pub fn linear(value: f32) -> f32 {
    let v = value.clamp(0.0, 1.0);
    if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

#[derive(Default)]
pub struct Materials {
    pub list: Vec<Material>,
}

impl Materials {
    pub fn add(&mut self, material: Material) -> usize {
        let same = |existing: &Material| Material { name: String::new(), ..existing.clone() } == Material { name: String::new(), ..material };
        if let Some(index) = self.list.iter().position(same) {
            return index;
        }
        self.list.push(material);
        self.list.len() - 1
    }
}

pub fn of_model(source: &SMaterial, opacity: f32) -> Material {
    let alpha = ((1.0 - source.transparency) * opacity).clamp(0.0, 1.0);
    let mut material = match Finish::of(source) {
        Some(finish) => Material::solid(finish.name, finish.srgb(), f32::from(finish.metallic) / 100.0, f32::from(finish.roughness) / 100.0),
        None => estimated(source),
    };
    material.base_color[3] = if alpha > 0.995 { 1.0 } else { alpha };
    material
}

fn estimated(source: &SMaterial) -> Material {
    let [r, g, b] = source.diffuse.map(|v| v.clamp(0.0, 1.0));
    let (high, low) = (r.max(g).max(b), r.min(g).min(b));
    let saturation = if high > 0.0 { (high - low) / high } else { 0.0 };
    let shine = source.specular.iter().sum::<f32>() / 3.0;
    let golden = r >= g && g > b && saturation > 0.3 && high > 0.5 && g / r.max(1e-3) > 0.62 && g / r.max(1e-3) < 0.95;
    let silver = saturation < 0.12 && high > 0.45 && high < 0.93;
    if golden && (shine > 0.2 || b / r.max(1e-3) > 0.2) {
        Material::solid("Gold coloured metal", [r, g, b], 1.0, 0.34)
    } else if silver && shine > 0.12 {
        Material::solid("Silver coloured metal", [r, g, b], 1.0, 0.4)
    } else if high < 0.22 {
        Material::solid("Dark body", [r, g, b], 0.0, 0.52)
    } else {
        let gloss = (source.shininess * 1.6).clamp(0.0, 1.0);
        Material::solid("Body", [r, g, b], 0.0, 0.62 - 0.25 * gloss)
    }
}
