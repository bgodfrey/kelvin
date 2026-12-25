// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/openems/openems_board_extractor.h.

pub mod export;
mod extract;
mod fdtd;
mod grid;
mod mesh;
mod ports;
pub mod settings;
pub mod solver;

pub use extract::extract_board_em_model;

use super::layer::{B_CU, PcbLayerId};
use settings::PortConfig;

pub type Point = (f64, f64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackupKind {
    Copper,
    Dielectric,
}

#[derive(Debug, Clone)]
pub struct StackupLayer {
    pub kind: StackupKind,
    pub layer: PcbLayerId,
    pub material: String,
    pub thickness_mm: f64,
    pub epsilon_r: f64,
    pub loss_tangent: f64,
    pub z_bottom_mm: f64,
    pub z_top_mm: f64,
}

impl StackupLayer {
    fn z_mid_mm(&self) -> f64 {
        0.5 * (self.z_bottom_mm + self.z_top_mm)
    }
}

#[derive(Debug, Clone)]
pub struct CopperSegment {
    pub layer: PcbLayerId,
    pub start: Point,
    pub end: Point,
    pub width_mm: f64,
    pub net_name: String,
    pub uuid: String,
}

#[derive(Debug, Clone)]
pub struct CopperVia {
    pub pos: Point,
    pub diameter_mm: f64,
    pub top_layer: PcbLayerId,
    pub bottom_layer: PcbLayerId,
}

#[derive(Debug, Clone)]
pub struct CopperPad {
    pub pos: Point,
    pub size_mm: Point,
    pub is_round: bool,
    pub is_through: bool,
    pub layer: PcbLayerId,
    pub footprint_ref: String,
    pub pad_number: String,
    pub net_name: String,
    pub uuid: String,
}

#[derive(Debug, Clone)]
pub struct CopperPoly {
    pub layer: PcbLayerId,
    pub vertices_mm: Vec<Point>,
    pub net_name: String,
}

#[derive(Debug, Clone, Default)]
pub struct RectilinearMesh {
    pub x_lines_mm: Vec<f64>,
    pub y_lines_mm: Vec<f64>,
    pub z_lines_mm: Vec<f64>,
}

impl RectilinearMesh {
    pub fn total_cells(&self) -> usize {
        self.x_lines_mm.len() * self.y_lines_mm.len() * self.z_lines_mm.len()
    }
}

#[derive(Debug, Clone, Default)]
pub struct BoardEmModel {
    pub board_name: String,
    pub min_mm: Point,
    pub max_mm: Point,
    pub z_min_mm: f64,
    pub z_max_mm: f64,
    pub stackup: Vec<StackupLayer>,
    pub segments: Vec<CopperSegment>,
    pub vias: Vec<CopperVia>,
    pub pads: Vec<CopperPad>,
    pub polygons: Vec<CopperPoly>,
    pub ports: Vec<PortConfig>,
    pub mesh: RectilinearMesh,
}

impl BoardEmModel {
    fn copper(&self) -> impl Iterator<Item = &StackupLayer> {
        self.stackup.iter().filter(|layer| layer.kind == StackupKind::Copper)
    }

    fn dielectrics(&self) -> impl Iterator<Item = &StackupLayer> {
        self.stackup.iter().filter(|layer| layer.kind == StackupKind::Dielectric)
    }

    pub fn copper_layer_z_mid_mm(&self, layer: PcbLayerId) -> f64 {
        match self.copper().find(|found| found.layer == layer) {
            Some(found) => found.z_mid_mm(),
            None if layer == B_CU => self.z_min_mm,
            None => self.z_max_mm,
        }
    }
}
