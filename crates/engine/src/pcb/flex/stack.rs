use crate::pcb::board::Board;
use crate::pcb::board_stackup::board_stackup;
use crate::pcb::layer::{B_ADHES, B_CRTYD, B_CU, B_FAB, B_MASK, B_PASTE, B_SILKS, F_ADHES, F_CRTYD, F_CU, F_FAB, F_MASK, F_PASTE, F_SILKS, PcbLayerId};
use crate::pcb::setup::StackupItemType;

use super::{Region, StackKey};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Layer(PcbLayerId),
    Dielectric(i32),
    TopCover(usize),
    BottomCover(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Slab {
    pub part: Part,
    pub material: String,
    pub low: f64,
    pub high: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stack {
    pub slabs: Vec<Slab>,
}

fn master_slabs(board: &Board) -> Result<Vec<Slab>, String> {
    let stackup = board_stackup(board);
    let mut parts = Vec::new();
    for item in &stackup.items {
        if !matches!(item.item_type, StackupItemType::Copper | StackupItemType::Dielectric | StackupItemType::SolderMask) {
            continue;
        }
        let part = match item.item_type {
            StackupItemType::Dielectric => Part::Dielectric(item.dielectric_layer_id),
            _ => Part::Layer(item.layer),
        };
        let thickness: i32 = item.sublayers.iter().map(|sublayer| sublayer.thickness).sum();
        if thickness <= 0 {
            return Err(format!("{} has a zero or negative thickness", describe(part)));
        }
        let material = item.sublayers.iter().map(|sublayer| sublayer.material.as_str()).filter(|material| !material.is_empty()).collect::<Vec<_>>().join(" ");
        let material = if material.is_empty() { item.type_name.clone() } else { material };
        parts.push((part, material, f64::from(thickness)));
    }
    let whole: f64 = parts.iter().map(|(_, _, thickness)| thickness).sum();
    let mut z = whole / 2.0;
    let mut slabs = Vec::new();
    for (part, material, thickness) in parts {
        slabs.push(Slab { part, material, low: z - thickness, high: z });
        z -= thickness;
    }
    Ok(slabs)
}

fn describe(part: Part) -> String {
    match part {
        Part::Layer(layer) => layer.name(),
        Part::Dielectric(id) => format!("dielectric {id}"),
        Part::TopCover(index) => format!("top cover {}", index + 1),
        Part::BottomCover(index) => format!("bottom cover {}", index + 1),
    }
}

impl Stack {
    pub fn base(board: &Board) -> Stack {
        Stack { slabs: master_slabs(board).unwrap_or_default() }
    }

    pub fn of(board: &Board, region: &Region) -> Result<Stack, String> {
        let master = master_slabs(board)?;
        let at = |key: StackKey| -> Option<usize> {
            master.iter().position(|slab| match (key, slab.part) {
                (StackKey::Layer(layer), Part::Layer(slab_layer)) => slab_layer == layer,
                (StackKey::Dielectric(id), Part::Dielectric(slab_id)) => slab_id == id,
                _ => false,
            })
        };
        let top = at(region.top).ok_or_else(|| format!("the stack has no {}", region.top.text()))?;
        let bottom = at(region.bottom).ok_or_else(|| format!("the stack has no {}", region.bottom.text()))?;
        if top > bottom {
            return Err(format!("{} is below {}", region.top.text(), region.bottom.text()));
        }
        let cut: Vec<Slab> = master[top..=bottom].to_vec();
        if !cut.iter().any(|slab| matches!(slab.part, Part::Layer(layer) if layer.is_copper())) {
            return Err("no copper is left in the stack".to_string());
        }
        let mut slabs = Vec::new();
        let mut z = cut.first().map(|slab| slab.high).unwrap_or(0.0);
        for (index, ply) in region.top_cover.iter().enumerate() {
            if ply.thickness <= 0 {
                return Err(format!("{} has a zero or negative thickness", describe(Part::TopCover(index))));
            }
            let thickness = f64::from(ply.thickness);
            slabs.push(Slab { part: Part::TopCover(index), material: ply.material.clone(), low: z, high: z + thickness });
            z += thickness;
        }
        slabs.reverse();
        slabs.extend(cut);
        let mut z = slabs.last().map(|slab| slab.low).unwrap_or(0.0);
        for (index, ply) in region.bottom_cover.iter().enumerate() {
            if ply.thickness <= 0 {
                return Err(format!("{} has a zero or negative thickness", describe(Part::BottomCover(index))));
            }
            let thickness = f64::from(ply.thickness);
            slabs.push(Slab { part: Part::BottomCover(index), material: ply.material.clone(), low: z - thickness, high: z });
            z -= thickness;
        }
        Ok(Stack { slabs })
    }

    pub fn top(&self) -> f64 {
        self.slabs.iter().map(|slab| slab.high).reduce(f64::max).unwrap_or(0.0)
    }

    pub fn bottom(&self) -> f64 {
        self.slabs.iter().map(|slab| slab.low).reduce(f64::min).unwrap_or(0.0)
    }

    pub fn thickness(&self) -> f64 {
        self.top() - self.bottom()
    }

    pub fn copper(&self) -> Vec<PcbLayerId> {
        self.slabs
            .iter()
            .filter_map(|slab| match slab.part {
                Part::Layer(layer) if layer.is_copper() => Some(layer),
                _ => None,
            })
            .collect()
    }

    pub fn has(&self, layer: PcbLayerId) -> bool {
        if matches!(layer, F_MASK | F_PASTE | F_SILKS | F_ADHES | F_CRTYD | F_FAB) {
            return self.copper().contains(&F_CU);
        }
        if matches!(layer, B_MASK | B_PASTE | B_SILKS | B_ADHES | B_CRTYD | B_FAB) {
            return self.copper().contains(&B_CU);
        }
        self.slabs.iter().any(|slab| matches!(slab.part, Part::Layer(slab_layer) if slab_layer == layer))
    }

    pub fn copper_span(&self) -> (f64, f64) {
        let copper = |slab: &&Slab| matches!(slab.part, Part::Layer(layer) if layer.is_copper());
        let low = self.slabs.iter().filter(copper).map(|slab| slab.low).reduce(f64::min).unwrap_or(0.0);
        let high = self.slabs.iter().filter(copper).map(|slab| slab.high).reduce(f64::max).unwrap_or(0.0);
        (low, high)
    }

    pub fn neutral(&self) -> f64 {
        let (low, high) = self.copper_span();
        (low + high) / 2.0
    }
}

pub fn neutral_radius(stack: &Stack, radius: f64, towards_front: bool) -> f64 {
    let surface = if towards_front { stack.top() } else { stack.bottom() };
    radius + (surface - stack.neutral()).abs()
}

pub fn arc_length(neutral_radius: f64, angle_degrees: f64) -> f64 {
    neutral_radius * angle_degrees.abs().to_radians()
}

pub fn strain(stack: &Stack, neutral_radius: f64) -> f64 {
    let (low, high) = stack.copper_span();
    ((high - low) / 2.0) / neutral_radius
}

pub fn least_radius(stack: &Stack, allowed_strain: f64, towards_front: bool) -> f64 {
    let (low, high) = stack.copper_span();
    let surface = if towards_front { stack.top() } else { stack.bottom() };
    let offset = (surface - stack.neutral()).abs();
    ((high - low) / 2.0 / allowed_strain - offset).max(0.0)
}
