use kelvin_engine::geom::V2;
use kelvin_engine::pcb::layer::{F_CU, PcbLayerId};
use kelvin_render::model3d::marks::Sheet;
use kelvin_render::{Emphasis, Handle, Scene};
use rune::Color;

use super::picture::{BARELY, Picture, Unit};

pub(super) const BINS: usize = 48;
const HEAT_COVER: f32 = 0.75;
const VEIL_FROM: f32 = 0.3;
const TRAIL_COVER: f32 = 0.6;
const RING_SIDES: u32 = 48;
const RING_INK: [f32; 4] = [0.05, 0.05, 0.05, 1.0];
const RING_PAPER: [f32; 4] = [1.0, 1.0, 1.0, 1.0];

pub(super) fn ramp_at(ramp: &[Color; 4], share: f64) -> Color {
    let at = share.clamp(0.0, 1.0) as f32 * 3.0;
    let from = (at.floor() as usize).min(2);
    ramp[from].mix(ramp[from + 1], at - from as f32)
}

type Triangle = ([V2; 3], u32);

fn layers_of(picture: &Picture, trail: Option<&Picture>, on_top: PcbLayerId) -> Vec<PcbLayerId> {
    let mut order = picture.draw_order(on_top);
    for layer in trail.iter().flat_map(|trail| trail.draw_order(on_top)) {
        if !order.contains(&layer) {
            order.insert(0, layer);
        }
    }
    order
}

fn palette_of(picture: &Picture, ramp: &[Color; 4]) -> Vec<[f32; 4]> {
    let cover = |share: f64| match picture.unit {
        Unit::Celsius if share < BARELY => 0.0,
        Unit::Celsius => VEIL_FROM + (HEAT_COVER - VEIL_FROM) * share as f32,
        Unit::Millivolts if picture.veiled && share < BARELY => 0.0,
        Unit::Millivolts if picture.veiled => VEIL_FROM + (1.0 - VEIL_FROM) * share as f32,
        Unit::Millivolts => 1.0,
    };
    let mut palette = vec![[0.0; 4]];
    palette.extend((0..BINS).map(|bin| bin as f64 / (BINS - 1) as f64).map(|share| ramp_at(ramp, share).premul_srgb(cover(share))));
    palette.push(ramp_at(ramp, 0.0).premul_srgb(TRAIL_COVER));
    palette
}

fn tinted(picture: &Picture, trail: Option<&Picture>, palette: &[[f32; 4]], layer: PcbLayerId) -> Vec<(u32, Vec<Triangle>)> {
    let path: Vec<_> = trail.iter().flat_map(|trail| &trail.patches).filter(|patch| patch.layer == layer).flat_map(|patch| patch.triangles.iter().zip(patch.outline_bits()).map(|(triangle, edges)| (patch.corners(triangle), edges))).collect();
    let mut bins = vec![Vec::new(); BINS];
    for patch in picture.patches.iter().filter(|patch| patch.layer == layer) {
        for (triangle, edges) in patch.triangles.iter().zip(patch.outline_bits()) {
            let value = triangle.iter().map(|&index| patch.values[index as usize]).sum::<f64>() / 3.0;
            let bin = (picture.share(patch, value) * (BINS - 1) as f64).round() as usize;
            bins[bin].push((patch.corners(triangle), edges));
        }
    }
    let shown = bins.into_iter().enumerate().filter(|(bin, _)| palette[bin + 1][3] > 0.0).map(|(bin, triangles)| (bin as u32 + 1, triangles));
    std::iter::once((BINS as u32 + 1, path)).chain(shown).filter(|(_, triangles)| !triangles.is_empty()).collect()
}

pub(super) fn paint(scene: &mut Scene, picture: &Picture, trail: Option<&Picture>, ramp: &[Color; 4], on_top: PcbLayerId) -> Vec<Handle> {
    let order = layers_of(picture, trail, on_top);
    let palette = palette_of(picture, ramp);
    let mut handles = Vec::new();
    for (&layer, id) in order.iter().zip(scene.overlay_layers(order.len())) {
        scene.set_layer_palette(id, palette.clone());
        for (tint, triangles) in tinted(picture, trail, &palette, layer) {
            let handle = scene.insert_triangles(id, &triangles);
            scene.set_tint(handle, tint);
            scene.set_emphasis(handle, Emphasis::Keep);
            handles.push(handle);
        }
    }
    handles
}

pub(super) fn rings(places: &[([i32; 2], i32)]) -> Sheet {
    let mut triangles = Vec::new();
    for &([x, y], radius) in places {
        for (inner, outer, colour) in [(radius, radius + radius / 8, RING_PAPER), (radius + radius / 8, radius + radius / 5, RING_INK)] {
            let at = |side: u32, reach: i32| {
                let angle = f64::from(side) / f64::from(RING_SIDES) * std::f64::consts::TAU;
                [x + (angle.cos() * f64::from(reach)) as i32, y + (angle.sin() * f64::from(reach)) as i32]
            };
            for side in 0..RING_SIDES {
                triangles.push(([at(side, inner), at(side, outer), at(side + 1, outer)], colour));
                triangles.push(([at(side, inner), at(side + 1, outer), at(side + 1, inner)], colour));
            }
        }
    }
    Sheet { layer: F_CU, triangles }
}

pub(super) fn sheets(picture: &Picture, trail: Option<&Picture>, ramp: &[Color; 4], on_top: PcbLayerId) -> Vec<Sheet> {
    let palette = palette_of(picture, ramp);
    let coloured = |layer: PcbLayerId| {
        let groups = tinted(picture, trail, &palette, layer);
        let triangles = groups.iter().flat_map(|(tint, triangles)| triangles.iter().map(|(corners, _)| (corners.map(|corner| [corner.x, corner.y]), palette[*tint as usize])));
        Sheet { layer, triangles: triangles.collect() }
    };
    layers_of(picture, trail, on_top).into_iter().map(coloured).collect()
}
