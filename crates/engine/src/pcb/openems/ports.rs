// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/openems/openems_board_extractor.cpp (AutoDetectPorts,
// FindBestReferenceLayer, IsGroundLikeNet).

use super::settings::{PortConfig, PortType};
use super::{BoardEmModel, CopperPad, Point};
use crate::pcb::layer::{B_CU, F_CU, PcbLayerId};

pub(super) fn is_ground_like_net(net: &str) -> bool {
    let upper = net.to_ascii_uppercase();
    upper.contains("GND") || upper.contains("VSS") || upper == "0"
}

fn find_best_reference_layer(model: &BoardEmModel, signal: PcbLayerId) -> PcbLayerId {
    if let Some(ground) = model.polygons.iter().find(|poly| poly.layer != signal && is_ground_like_net(&poly.net_name)) {
        return ground.layer;
    }
    let signal_z = model.copper_layer_z_mid_mm(signal);
    let (mut best, mut nearest) = (if signal == B_CU { F_CU } else { B_CU }, f64::MAX);
    for layer in model.copper().filter(|layer| layer.layer != signal) {
        let distance = (layer.z_mid_mm() - signal_z).abs();
        if distance < nearest {
            (best, nearest) = (layer.layer, distance);
        }
    }
    best
}

fn distance(a: Point, b: Point) -> f64 {
    (b.0 - a.0).hypot(b.1 - a.1)
}

fn track_ports(model: &BoardEmModel) -> Option<Vec<PortConfig>> {
    let (mut best, mut best_score) = (None, -1.0);
    for segment in &model.segments {
        let length = distance(segment.start, segment.end);
        let score = if is_ground_like_net(&segment.net_name) { length * 0.2 } else { length };
        if score > best_score {
            (best, best_score) = (Some(segment), score);
        }
    }
    let best = best?;
    let (mut points, mut width, mut count) = (Vec::new(), best.width_mm, 1);
    for segment in model.segments.iter().filter(|segment| segment.layer == best.layer && (best.net_name.is_empty() || segment.net_name == best.net_name)) {
        points.extend([segment.start, segment.end]);
        width += segment.width_mm;
        count += 1;
    }
    width /= f64::from(count);
    let (mut a, mut b, mut farthest) = (best.start, best.end, -1.0);
    for (index, from) in points.iter().enumerate() {
        for to in &points[index + 1..] {
            let apart = distance(*from, *to);
            if apart > farthest {
                (a, b, farthest) = (*from, *to, apart);
            }
        }
    }
    if b.0 < a.0 - 1e-4 || ((b.0 - a.0).abs() <= 1e-4 && b.1 < a.1) {
        std::mem::swap(&mut a, &mut b);
    }
    let size = width.clamp(0.2, 3.5);
    let name = |number: i32| if best.net_name.is_empty() { format!("Port {number}") } else { format!("P{number} ({})", best.net_name) };
    let first = PortConfig {
        id: 1,
        name: name(1),
        port_type: PortType::Lumped,
        x_mm: a.0,
        y_mm: a.1,
        width_mm: size,
        length_mm: size.min((farthest * 0.1).max(0.25)),
        signal_layer: best.layer,
        reference_layer: find_best_reference_layer(model, best.layer),
        impedance_ohm: 50.0,
        active: true,
        net_name: best.net_name.clone(),
        source_uuid: best.uuid.clone(),
    };
    let second = (farthest > 0.3).then(|| PortConfig { id: 2, name: name(2), x_mm: b.0, y_mm: b.1, active: false, ..first.clone() });
    Some(std::iter::once(first).chain(second).collect())
}

fn pad_ports(model: &BoardEmModel) -> Vec<PortConfig> {
    let mut pads: Vec<&CopperPad> = model.pads.iter().filter(|pad| !is_ground_like_net(&pad.net_name)).collect();
    if pads.is_empty() {
        pads = model.pads.iter().collect();
    }
    let Some(pad) = pads.first() else {
        return Vec::new();
    };
    let name = |number: i32, pad: &CopperPad| format!("P{number} ({}:{})", pad.footprint_ref, pad.pad_number);
    let first = PortConfig {
        id: 1,
        name: name(1, pad),
        port_type: PortType::Lumped,
        x_mm: pad.pos.0,
        y_mm: pad.pos.1,
        width_mm: pad.size_mm.0.clamp(0.2, 3.0),
        length_mm: pad.size_mm.1.clamp(0.2, 3.0),
        signal_layer: pad.layer,
        reference_layer: find_best_reference_layer(model, pad.layer),
        impedance_ohm: 50.0,
        active: true,
        net_name: pad.net_name.clone(),
        source_uuid: pad.uuid.clone(),
    };
    let second = pads[1..].last().map(|pad| PortConfig {
        id: 2,
        name: name(2, pad),
        x_mm: pad.pos.0,
        y_mm: pad.pos.1,
        active: false,
        source_uuid: pad.uuid.clone(),
        ..first.clone()
    });
    std::iter::once(first).chain(second).collect()
}

pub(super) fn auto_detect_ports(model: &BoardEmModel) -> Vec<PortConfig> {
    track_ports(model).unwrap_or_else(|| pad_ports(model))
}
