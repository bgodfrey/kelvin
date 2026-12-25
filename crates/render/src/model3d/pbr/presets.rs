use bytemuck::{Pod, Zeroable};
use kelvin_engine::pcb::export::step::component::srgb_to_linear;

use super::super::glm::{cross, normalize, Vec3};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Preset {
    #[default]
    Auto,
    BlackGlass,
    Stone,
    Sun,
    Colour,
    Porcelain,
    DarkLab,
    WarmDesk,
    Diagonal,
}

impl Preset {
    pub const ALL: [Preset; 9] = [Preset::Auto, Preset::BlackGlass, Preset::Stone, Preset::Sun, Preset::Colour, Preset::Porcelain, Preset::DarkLab, Preset::WarmDesk, Preset::Diagonal];

    pub fn name(self) -> &'static str {
        match self {
            Preset::Auto => "Automatic",
            Preset::BlackGlass => "Black glass",
            Preset::Stone => "Stone",
            Preset::Sun => "Sun",
            Preset::Colour => "Colour",
            Preset::Porcelain => "Bright hero",
            Preset::DarkLab => "Dark rim",
            Preset::WarmDesk => "Warm macro",
            Preset::Diagonal => "Tight diagonal",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Preset::Auto => "auto",
            Preset::BlackGlass => "black-glass",
            Preset::Stone => "stone",
            Preset::Sun => "sun",
            Preset::Colour => "colour",
            Preset::Porcelain => "porcelain",
            Preset::DarkLab => "dark",
            Preset::WarmDesk => "warm",
            Preset::Diagonal => "diagonal",
        }
    }

    pub fn from_key(key: &str) -> Option<Preset> {
        Preset::ALL.into_iter().find(|preset| preset.key() == key)
    }

    pub fn backdrop(self) -> [[f32; 3]; 2] {
        match self {
            Preset::Auto => [[0.64, 0.67, 0.72], [0.09, 0.11, 0.14]],
            Preset::BlackGlass => [[0.10, 0.18, 0.22], [0.005, 0.008, 0.015]],
            Preset::Stone => [[0.23, 0.23, 0.22], [0.051, 0.050, 0.048]],
            Preset::Sun => [[1.0, 0.97, 0.90], [0.92, 0.79, 0.61]],
            Preset::Colour => [[0.66, 0.30, 0.48], [0.26, 0.07, 0.14]],
            Preset::Porcelain => [[0.947, 0.951, 0.962], [0.685, 0.715, 0.756]],
            Preset::DarkLab => [[0.29, 0.323, 0.382], [0.045, 0.057, 0.083]],
            Preset::Diagonal => [[0.39, 0.46, 0.55], [0.12, 0.15, 0.19]],
            Preset::WarmDesk => [[0.957, 0.876, 0.76], [0.61, 0.473, 0.392]],
        }
    }

    pub fn next(self) -> Preset {
        let at = Preset::ALL.iter().position(|preset| *preset == self).unwrap_or(0);
        Preset::ALL[(at + 1) % Preset::ALL.len()]
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct Softbox {
    center: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct EnvUniform {
    boxes: [Softbox; 6],
    zenith: [f32; 4],
    horizon: [f32; 4],
    ground: [f32; 4],
    params: [f32; 4],
}

pub struct Lighting {
    pub env: EnvUniform,
    pub key_dir: Vec3,
    pub key_color: [f32; 3],
    pub key_softness: f32,
    pub key_shadow: f32,
    pub diffuse_scale: f32,
    pub specular_scale: f32,
    pub exposure: f32,
    pub backdrop_top: [f32; 3],
    pub backdrop_bottom: [f32; 3],
    pub vignette: f32,
    pub contact_shadow: f32,
    pub soft_shadow: f32,
    pub mask_gain: f32,
    pub mask_gloss: f32,
}

struct Light {
    toward: Vec3,
    half_width: f32,
    half_height: f32,
    softness: f32,
    radiance: [f32; 3],
    falloff: f32,
}

fn softbox(light: &Light) -> Softbox {
    let center = normalize(light.toward);
    let helper = if center[2].abs() > 0.95 { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] };
    let right = normalize(cross(helper, center));
    let [up_x, up_y, up_z] = cross(center, right);
    Softbox {
        center: [center[0], center[1], center[2], light.softness],
        right: [right[0], right[1], right[2], light.half_width],
        up: [up_x, up_y, up_z, light.half_height],
        color: [light.radiance[0], light.radiance[1], light.radiance[2], light.falloff],
    }
}

fn env(lights: &[Light], zenith: [f32; 4], [horizon_r, horizon_g, horizon_b]: [f32; 3], ground: [f32; 4]) -> EnvUniform {
    let mut uniform = EnvUniform { zenith, horizon: [horizon_r, horizon_g, horizon_b, 0.0], ground, ..EnvUniform::default() };
    for (slot, light) in uniform.boxes.iter_mut().zip(lights) {
        *slot = softbox(light);
    }
    uniform.params[0] = lights.len().min(6) as f32;
    uniform
}

fn scaled(color: [f32; 3], factor: f32) -> [f32; 3] {
    color.map(|c| c * factor)
}

fn linear(c: [f32; 3]) -> [f32; 3] {
    c.map(srgb_to_linear)
}

impl Preset {
    pub fn hero_glow(self, mask: [f32; 4]) -> bool {
        matches!(self.resolve(mask), Self::BlackGlass | Self::Stone | Self::DarkLab)
    }

    pub(super) fn resolve(self, [r, g, b, _]: [f32; 4]) -> Preset {
        if self != Self::Auto { return self; }
        if r.max(g).max(b) < 0.20 { Self::Sun }
        else if r > g.max(b) * 1.25 { Self::Colour }
        else if r.min(g).min(b) > 0.52 { Self::Stone }
        else { Self::BlackGlass }
    }

    pub(super) fn ground(self, [r, g, b, _]: [f32; 4]) -> [f32; 3] {
        if self == Self::Colour {
            if b > r.max(g) { [0.34, 0.074, 0.024] }
            else if g > r { [0.18, 0.039, 0.20] }
            else { [0.015, 0.134, 0.21] }
        } else {
            linear(self.backdrop()[1])
        }
    }

    pub fn lighting(self) -> Lighting {
        match self {
            Self::Auto | Self::BlackGlass | Self::Stone | Self::Sun | Self::Colour => {
                let mut rig = match self {
                    Self::Sun => Self::WarmDesk,
                    Self::Colour => Self::Porcelain,
                    _ => Self::DarkLab,
                }.lighting();
                let [top, bottom] = self.backdrop();
                rig.backdrop_top = linear(top);
                rig.backdrop_bottom = linear(bottom);
                if self == Self::Sun || self == Self::Stone {
                    rig.key_dir = normalize([-0.87, 0.32, 0.48]);
                    rig.key_softness = 0.06;
                    rig.key_shadow = 0.94;
                }
                rig
            }
            Preset::Porcelain | Preset::Diagonal => {
                let key_dir = normalize([-0.77, -0.28, 0.81]);
                Lighting {
                    env: env(
                        &[
                            Light { toward: [0.87, -0.25, 0.58], half_width: 0.62, half_height: 0.32, softness: 0.46, radiance: [2.1, 2.32, 2.7], falloff: 0.8 },
                            Light { toward: key_dir, half_width: 0.54, half_height: 0.72, softness: 0.36, radiance: [5.6, 5.4, 5.1], falloff: 0.7 },
                            Light { toward: [0.91, 0.67, 0.23], half_width: 0.09, half_height: 0.83, softness: 0.3, radiance: [6.8, 7.4, 8.5], falloff: 0.45 },
                            Light { toward: [-0.28, 0.9, 0.16], half_width: 0.83, half_height: 0.08, softness: 0.45, radiance: [5.8, 5.2, 4.6], falloff: 0.48 },
                            Light { toward: [0.32, 0.70, 0.72], half_width: 0.91, half_height: 0.44, softness: 0.67, radiance: [1.48, 1.46, 1.41], falloff: 0.95 },
                        ],
                        [0.24, 0.26, 0.3, 0.8],
                        [0.12, 0.135, 0.16],
                        [0.24, 0.25, 0.27, 0.45],
                    ),
                    key_dir,
                    key_color: [2.95, 2.85, 2.72],
                    key_softness: 4.0,
                    key_shadow: 0.95,
                    diffuse_scale: 0.64,
                    specular_scale: 0.92,
                    exposure: 1.04,
                    backdrop_top: linear(self.backdrop()[0]),
                    backdrop_bottom: linear(self.backdrop()[1]),
                    vignette: 0.48,
                    contact_shadow: 0.78,
                    soft_shadow: 0.46,
                    mask_gain: 1.48,
                    mask_gloss: 0.34,
                }
            }
            Preset::DarkLab => {
                let key_dir = normalize([-0.75, -0.35, 0.55]);
                Lighting {
                    env: env(
                        &[
                            Light { toward: key_dir, half_width: 0.4, half_height: 0.55, softness: 0.25, radiance: [6.0, 6.1, 6.4], falloff: 0.5 },
                            Light { toward: [0.75, 0.7, 0.25], half_width: 0.07, half_height: 0.8, softness: 0.4, radiance: [4.6, 5.0, 5.9], falloff: 0.2 },
                            Light { toward: [-0.45, 0.85, 0.3], half_width: 0.07, half_height: 0.8, softness: 0.4, radiance: [3.6, 3.9, 4.6], falloff: 0.2 },
                            Light { toward: [0.25, 0.64, 0.73], half_width: 0.86, half_height: 0.46, softness: 0.72, radiance: [2.6, 2.35, 2.05], falloff: 0.85 },
                            Light { toward: [0.05, 0.96, 0.21], half_width: 0.95, half_height: 0.09, softness: 0.35, radiance: [5.1, 7.8, 11.5], falloff: 0.5 },
                        ],
                        [0.14, 0.17, 0.22, 0.6],
                        [0.03, 0.032, 0.038],
                        [0.012, 0.012, 0.014, 0.3],
                    ),
                    key_dir,
                    key_color: [3.05, 3.15, 3.4],
                    key_softness: 5.0,
                    key_shadow: 0.9,
                    diffuse_scale: 1.0,
                    specular_scale: 1.0,
                    exposure: 1.1,
                    backdrop_top: linear(self.backdrop()[0]),
                    backdrop_bottom: linear(self.backdrop()[1]),
                    vignette: 0.6,
                    contact_shadow: 0.6,
                    soft_shadow: 0.45,
                    mask_gain: 1.65,
                    mask_gloss: 0.3,
                }
            }
            Preset::WarmDesk => {
                let key_dir = normalize([-0.85, 0.2, 0.5]);
                Lighting {
                    env: env(
                        &[
                            Light { toward: key_dir, half_width: 0.6, half_height: 0.7, softness: 0.4, radiance: scaled([1.0, 0.9, 0.76], 7.5), falloff: 0.35 },
                            Light { toward: [0.45, 0.4, 0.8], half_width: 0.6, half_height: 0.6, softness: 0.5, radiance: scaled([1.0, 0.93, 0.84], 1.6), falloff: 0.5 },
                            Light { toward: [0.8, -0.4, 0.3], half_width: 0.15, half_height: 0.5, softness: 0.5, radiance: scaled([1.0, 0.85, 0.68], 4.5), falloff: 0.3 },
                        ],
                        [0.30, 0.27, 0.23, 0.6],
                        [0.45, 0.37, 0.29],
                        [0.22, 0.15, 0.09, 0.25],
                    ),
                    key_dir,
                    key_color: scaled([1.0, 0.88, 0.72], 2.3),
                    key_softness: 7.0,
                    key_shadow: 0.85,
                    diffuse_scale: 0.95,
                    specular_scale: 1.0,
                    exposure: 1.15,
                    backdrop_top: linear(self.backdrop()[0]),
                    backdrop_bottom: linear(self.backdrop()[1]),
                    vignette: 0.55,
                    contact_shadow: 0.6,
                    soft_shadow: 0.4,
                    mask_gain: 1.45,
                    mask_gloss: 0.38,
                }
            }
        }
    }
}
