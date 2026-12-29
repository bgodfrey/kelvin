use std::path::{Path, PathBuf};

use kelvin_render::model3d::pbr::scene::{Made, PartMaterial};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Material {
    Plastic,
    Satin,
    Gloss,
    Clear,
    Frosted,
    Rubber,
    Aluminium,
    AluminiumBrushed,
    AluminiumPolished,
    Anodised,
    AnodisedGloss,
    Brass,
    BrassPolished,
    Copper,
    CopperPolished,
    Steel,
    SteelPolished,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Process {
    Fdm,
    Resin,
    Nylon,
    Cnc,
    MetalPrint,
    Cast,
    Molded,
}

impl Process {
    pub(super) fn air(self) -> f64 {
        match self {
            Self::Nylon | Self::Cast | Self::MetalPrint => 0.25,
            Self::Fdm | Self::Resin | Self::Cnc | Self::Molded => 0.15,
        }
    }
}

impl Material {
    pub fn look(self) -> Made {
        let (metallic, roughness, clearcoat, transparent) = match self {
            Self::Plastic => (0.0, 0.62, 0.0, false),
            Self::Satin => (0.0, 0.38, 0.0, false),
            Self::Gloss => (0.0, 0.2, 1.0, false),
            Self::Clear => (0.0, 0.04, 0.0, true),
            Self::Frosted => (0.0, 0.45, 0.0, true),
            Self::Rubber => (0.0, 0.9, 0.0, false),
            Self::Aluminium | Self::Anodised => (1.0, 0.46, 0.0, false),
            Self::AluminiumBrushed => (1.0, 0.28, 0.0, false),
            Self::AnodisedGloss => (1.0, 0.2, 0.0, false),
            Self::Brass | Self::Copper | Self::Steel => (1.0, 0.34, 0.0, false),
            Self::AluminiumPolished | Self::BrassPolished | Self::CopperPolished | Self::SteelPolished => (1.0, 0.07, 0.0, false),
        };
        Made { surface: PartMaterial { metallic, roughness, clearcoat, transparent }, brushed: self == Self::AluminiumBrushed }
    }

    pub fn is_metal(self) -> bool {
        self.look().surface.metallic > 0.0
    }

    pub(super) fn density(self) -> f64 {
        match self {
            Self::Aluminium | Self::AluminiumBrushed | Self::AluminiumPolished | Self::Anodised | Self::AnodisedGloss => 2.70,
            Self::Brass | Self::BrassPolished => 8.50,
            Self::Copper | Self::CopperPolished => 8.96,
            Self::Steel | Self::SteelPolished => 7.90,
            _ => 1.24,
        }
    }

    fn stock(self) -> &'static str {
        match self {
            Self::Aluminium | Self::AluminiumBrushed | Self::AluminiumPolished | Self::Anodised | Self::AnodisedGloss => "6061 aluminium",
            Self::Brass | Self::BrassPolished => "brass",
            Self::Copper | Self::CopperPolished => "copper",
            Self::Steel | Self::SteelPolished => "304 stainless steel",
            Self::Clear | Self::Frosted => "acrylic or clear polycarbonate",
            Self::Rubber => "a flexible plastic",
            Self::Plastic | Self::Satin | Self::Gloss => "ABS or polycarbonate",
        }
    }

    pub(super) fn unfit(self, process: Process) -> Option<String> {
        let metal = matches!(process, Process::Cnc | Process::MetalPrint);
        if self.is_metal() && !metal {
            return Some("Metal is cut or printed in metal: use process \"cnc\" or \"metal-print\".".into());
        }
        if !self.is_metal() && process == Process::MetalPrint {
            return Some("A metal print needs a metal material, such as \"aluminium\".".into());
        }
        if matches!(self, Self::Clear | Self::Frosted) && matches!(process, Process::Fdm | Process::Nylon) {
            return Some("Filament and nylon prints are not clear: use process \"resin\", \"cnc\", \"cast\" or \"molded\".".into());
        }
        (self == Self::Rubber && process == Process::Cnc).then(|| "Rubber cannot be cut cleanly: use process \"fdm\", \"resin\", \"cast\" or \"molded\".".into())
    }

    pub(super) fn made(self, process: Process) -> String {
        let stock = self.stock();
        let how = match process {
            Process::Fdm => "filament print (FDM), outside face down on the plate, 0.12 to 0.16 mm layers".to_owned(),
            Process::Resin => "resin print (SLA)".to_owned(),
            Process::Nylon => "nylon print (MJF or SLS)".to_owned(),
            Process::Cnc => format!("machined (CNC) from the STEP file in {stock}"),
            Process::MetalPrint => format!("metal print (SLM) in {stock}"),
            Process::Cast => format!("cast from a silicone mold in polyurethane like {stock}"),
            Process::Molded => format!("injection molded in {stock}; the mold maker sets the final draft and split lines"),
        };
        let finish = match (self, process) {
            (_, Process::Molded) if self != Self::Gloss && self != Self::Clear => "fine texture in the mold",
            (_, Process::Molded) => "polished mold",
            (Self::Plastic, _) => "as made",
            (Self::Satin, Process::Nylon) => "dyed",
            (Self::Satin, _) => "sanded, then sprayed matte",
            (Self::Gloss, _) => "filled and sanded smooth, then sprayed in color with a gloss clear coat",
            (Self::Clear, _) => "clear grade, sanded and polished until it is clear",
            (Self::Frosted, _) => "clear grade, finely sanded or bead blasted",
            (Self::Rubber, _) => "flexible grade",
            (Self::Aluminium, _) => "bead blasted and clear anodized",
            (Self::AluminiumBrushed, _) => "brushed and clear anodized",
            (Self::Anodised, _) => "bead blasted and color anodized",
            (Self::AnodisedGloss, _) => "polished and color anodized",
            (Self::AluminiumPolished | Self::SteelPolished, _) => "polished",
            (Self::BrassPolished | Self::CopperPolished, _) => "polished and lacquered",
            (Self::Brass | Self::Copper | Self::Steel, _) => "bead blasted",
        };
        format!("{how}. Finish: {finish}")
    }

    pub(super) fn tone(self) -> Option<&'static str> {
        Some(match self {
            Self::Aluminium | Self::AluminiumBrushed => "#d3d5d8",
            Self::AluminiumPolished => "#e6e8ea",
            Self::Brass | Self::BrassPolished => "#e0bb63",
            Self::Copper | Self::CopperPolished => "#e59a78",
            Self::Steel | Self::SteelPolished => "#c3c5c8",
            Self::Clear | Self::Frosted => "#eef4f6",
            Self::Rubber => "#1f2022",
            Self::Anodised | Self::AnodisedGloss => "#565b63",
            _ => return None,
        })
    }
}

pub fn finishes(project: &Path) -> Vec<(PathBuf, Made)> {
    let Some(saved) = super::saved(project) else { return Vec::new() };
    let materials: super::Request = serde_json::from_value(saved.request).unwrap_or_default();
    super::models(project).into_iter().map(|file| {
        let material = file.file_stem().and_then(|name| materials.materials.get(&*name.to_string_lossy())).copied().unwrap_or(Material::Plastic);
        (file, material.look())
    }).collect()
}
