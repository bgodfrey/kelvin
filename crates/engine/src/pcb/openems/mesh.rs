// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/openems/openems_board_extractor.cpp (BuildGradedMesh,
// BuildAxisLines, FillGradedInterval).

use super::BoardEmModel;
use super::settings::{BoundaryType, GlobalSettings, MeshDensity};

const SPEED_OF_LIGHT_MM_GHZ: f64 = 299.792458;

#[derive(Clone, Copy)]
struct Steps {
    max: f64,
    ratio: f64,
}

fn fill_graded_interval(lines: &mut Vec<f64>, (start, end): (f64, f64), (start_step, end_step): (f64, f64), steps: Steps) {
    if end - start <= 1e-6 {
        return;
    }
    let (mut left, mut right) = (vec![start], vec![end]);
    let (mut left_at, mut right_at) = (start, end);
    let (mut left_step, mut right_step) = (start_step.min(steps.max), end_step.min(steps.max));
    while right_at - left_at > left_step + right_step {
        if left_step <= right_step {
            left_at += left_step;
            left.push(left_at);
            left_step = (left_step * steps.ratio).min(steps.max);
        } else {
            right_at -= right_step;
            right.push(right_at);
            right_step = (right_step * steps.ratio).min(steps.max);
        }
    }
    let gap = right_at - left_at;
    let allowed = left_step.max(right_step).max(1e-4);
    let between = ((gap / allowed.min(steps.max)).ceil() as i32).max(1);
    left.extend((1..between).map(|index| left_at + gap * (f64::from(index) / f64::from(between))));
    left.extend(right.iter().rev());
    for line in left {
        if lines.last().is_none_or(|last| line > last + 1e-5) {
            lines.push(line);
        }
    }
}

struct Axis {
    fine: f64,
    coarse: f64,
    pad: f64,
    pml_cells: i32,
    ratio: f64,
    max_lines: i32,
}

fn build_axis_lines(mut anchors: Vec<f64>, axis: &Axis) -> Vec<f64> {
    anchors.sort_by(f64::total_cmp);
    let min_gap = (axis.fine * 0.35).max(0.04);
    let mut merged: Vec<f64> = Vec::new();
    for anchor in anchors {
        if merged.last().is_none_or(|last| anchor - last >= min_gap) {
            merged.push(anchor);
        }
    }
    if let [only] = merged[..] {
        merged = vec![only - 2.0, only + 2.0];
    }
    let (first, last) = (merged[0], merged[merged.len() - 1]);
    let (min, max) = (first - axis.pad, last + axis.pad);
    let span = max - min;
    let coarse = axis.coarse.max(span / f64::from(axis.max_lines - 2 * axis.pml_cells).max(24.0));
    let fine = coarse.min(axis.fine.max(span / f64::from(axis.max_lines).max(36.0)));
    let steps = Steps { max: coarse, ratio: axis.ratio };
    let mut lines: Vec<f64> = (1..=axis.pml_cells).rev().map(|cell| min - f64::from(cell) * coarse).collect();
    fill_graded_interval(&mut lines, (min, first), (coarse, fine), steps);
    for pair in merged.windows(2) {
        fill_graded_interval(&mut lines, (pair[0], pair[1]), (fine, fine), steps);
    }
    fill_graded_interval(&mut lines, (last, max), (fine, coarse), steps);
    lines.extend((1..=axis.pml_cells).map(|cell| max + f64::from(cell) * coarse));
    lines
}

fn build_z_lines(model: &BoardEmModel, coarse_step: f64, pad: f64, pml_cells: i32, ratio: f64) -> Vec<f64> {
    let pad = pad.max((model.z_max_mm * 2.0).max(2.0));
    let coarse = coarse_step.clamp(0.25, 1.5);
    let sub_step = (model.z_max_mm / 5.0).clamp(0.12, 0.45);
    let steps = Steps { max: coarse, ratio };
    let mut lines: Vec<f64> = (1..=pml_cells).rev().map(|cell| -pad - f64::from(cell) * coarse).collect();
    fill_graded_interval(&mut lines, (-pad, model.z_min_mm), (coarse, sub_step), steps);
    let mut planes = vec![model.z_min_mm];
    let middles: Vec<f64> = model.copper().map(|layer| layer.z_mid_mm()).collect();
    for z in middles.into_iter().chain([model.z_max_mm]) {
        if z > planes[planes.len() - 1] + 0.05 {
            planes.push(z);
        }
    }
    for pair in planes.windows(2) {
        let parts = (((pair[1] - pair[0]) / sub_step).ceil() as i32).clamp(4, 12);
        lines.extend((1..=parts).map(|part| pair[0] + (pair[1] - pair[0]) * (f64::from(part) / f64::from(parts))));
    }
    let top = planes[planes.len() - 1];
    fill_graded_interval(&mut lines, (top, top + pad), (sub_step, coarse), steps);
    lines.extend((1..=pml_cells).map(|cell| top + pad + f64::from(cell) * coarse));
    lines
}

pub(super) fn build_graded_mesh(model: &mut BoardEmModel, solver: &GlobalSettings) {
    let max_epsilon = model.dielectrics().map(|layer| layer.epsilon_r).fold(1.0, f64::max);
    let min_wavelength = SPEED_OF_LIGHT_MM_GHZ / (solver.f_stop_ghz.max(0.5) * max_epsilon.sqrt());
    let density = solver.mesh_density();
    let coarse = match density {
        MeshDensity::Coarse => min_wavelength / 12.0,
        MeshDensity::Medium => min_wavelength / 20.0,
        MeshDensity::Fine => min_wavelength / 30.0,
        MeshDensity::Custom => solver.custom_cell_mm,
    }
    .clamp(0.15, 2.5);
    let widths = model.segments.iter().map(|segment| segment.width_mm).chain(model.ports.iter().map(|port| port.width_mm));
    let min_width = widths.fold(1.5, f64::min);
    let axis = Axis {
        fine: (coarse * 0.5).min(min_width / 3.0).clamp(0.12, coarse),
        coarse,
        pad: solver.airbox_padding_mm.clamp(0.5, 25.0),
        pml_cells: if solver.boundary() == BoundaryType::Pml8 { 8 } else { 2 },
        ratio: solver.graded_mesh_ratio.clamp(1.1, 2.0),
        max_lines: match density {
            MeshDensity::Fine => 140,
            MeshDensity::Coarse => 72,
            _ => 108,
        },
    };
    let (mut x, mut y) = (vec![model.min_mm.0, model.max_mm.0], vec![model.min_mm.1, model.max_mm.1]);
    for port in &model.ports {
        x.extend([port.x_mm - port.width_mm * 0.5, port.x_mm + port.width_mm * 0.5]);
        y.extend([port.y_mm - port.length_mm * 0.5, port.y_mm + port.length_mm * 0.5]);
    }
    for segment in model.segments.iter().take(16) {
        let half = segment.width_mm * 0.5;
        x.extend([segment.start.0.min(segment.end.0) - half, segment.start.0.max(segment.end.0) + half]);
        y.extend([segment.start.1.min(segment.end.1) - half, segment.start.1.max(segment.end.1) + half]);
    }
    model.mesh.x_lines_mm = build_axis_lines(x, &axis);
    model.mesh.y_lines_mm = build_axis_lines(y, &axis);
    model.mesh.z_lines_mm = build_z_lines(model, coarse, axis.pad, axis.pml_cells, axis.ratio);
}
