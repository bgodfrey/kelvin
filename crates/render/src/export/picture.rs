use std::sync::Arc;

use kelvin_engine::pcb::export::Reporter;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::layer::{B_SILKS, F_SILKS};
use kelvin_engine::pcb::model3d::viewer::board_adapter::RANGE_SCALE_3D;

use crate::model3d::camera::{ProjectionType, TrackBall, View3dType};
use crate::model3d::glm;
use crate::model3d::pbr::scene::model_arrays;
use crate::model3d::pbr::{instances, place_key, Backdrop, Instances, ModelArrays, Preset, StudioHeadless, StudioScene, View};
use crate::model3d::{create_scene, synth};

use super::{board3d, model_cache, sanitize, ExportError, Input};

const MARGIN: f32 = 0.03;
const HEIGHT_PASSES: usize = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Composition {
    #[default]
    Product,
    Hero,
    Rim,
    Diagonal,
    Macro,
    Editorial,
}

struct Subject {
    index: usize,
    top: [f32; 3],
    half: [f32; 2],
    height: f32,
    angle: Option<f32>,
    connector: bool,
    score: f32,
}

fn obstruction(parts: &[Subject], origin: [f32; 3], angle: f32, elevation: f32, field: Option<[f32; 2]>) -> f32 {
    let (s, c) = angle.to_radians().sin_cos();
    let (rise, run) = elevation.to_radians().sin_cos();
    let mut loss = 0.0;
    for part in parts {
        let [x, y, z] = glm::sub(part.top, origin);
        if z <= 0.0 { continue; }
        let [w, h] = part.half;
        let across = c * x - s * y;
        let along = s * x + c * y;
        let rx = c.abs() * w + s.abs() * h;
        let ry = s.abs() * w + c.abs() * h;
        if along >= ry { continue; }
        let left = across - rx;
        let right = across + rx;
        let top = (along + ry) * rise + z * run;
        let bottom = (along - ry) * rise + (z - part.height) * run;
        if left < 0.0 && right > 0.0 && bottom < 0.0 && top > 0.0 {
            loss += 1.0;
        }
        if let Some([fw, fh]) = field {
            let width = (right.min(fw) - left.max(-fw)).max(0.0);
            let height = (top.min(fh) - bottom.max(-fh)).max(0.0);
            let area = width * height / (4.0 * fw * fh);
            loss += (area - 0.06).max(0.0) * 9.0 + area * if part.connector { 8.0 } else { 0.5 };
        }
    }
    loss
}

impl Composition {
    pub const DEFAULT_FILL: u8 = 78;

    pub fn for_preset(preset: Preset) -> Self {
        match preset {
            Preset::Auto | Preset::Stone | Preset::BlackGlass | Preset::Sun | Preset::Colour | Preset::Porcelain => Self::Product,
            Preset::DarkLab => Self::Rim,
            Preset::WarmDesk => Self::Macro,
            Preset::Diagonal => Self::Diagonal,
        }
    }

    pub fn close(self) -> bool {
        matches!(self, Self::Hero | Self::Macro | Self::Diagonal)
    }

    pub fn compose(self, camera: &mut TrackBall, studio: &StudioScene, placed: &Instances, fill: u8, reference: Option<&str>) -> Result<(), String> {
        let [width, height] = camera.window_size.map(|v| v.max(1) as f32);
        let [x, y] = studio.extent;
        let short = x.min(y).max(studio.units_per_mm);
        let mut area = [0.0; 2];
        let auto_hero = self == Self::Hero && reference.is_none();
        let mut leads = [0; 2];
        for draw in &placed.draws {
            let mesh = &studio.meshes[draw.mesh];
            let size = glm::sub(mesh.bbox_max, mesh.bbox_min);
            if size[0] <= 0.0 || size[1] <= 0.0 { continue; }
            for id in draw.instances.clone() {
                let inst = &placed.data[id as usize];
                let fp = &studio.design.footprints[inst.params[2] as usize];
                if auto_hero && inst.params[1] > 0.0 {
                    let count = studio.hero_pins(inst.params[2] as usize);
                    let side = usize::from(fp.is_flipped());
                    leads[side] = leads[side].max(count);
                }
                for (u, v) in [(0, 1), (1, 2), (2, 0)] {
                    let projection = inst.world[u][0] * inst.world[v][1] - inst.world[u][1] * inst.world[v][0];
                    area[usize::from(fp.is_flipped())] += size[u] * size[v] * projection.abs() * inst.params[1];
                }
            }
        }
        let selected = if let Some(name) = reference {
            let mut matching = placed.data.iter().map(|inst| inst.params[2] as usize)
                .filter(|&i| studio.design.footprints[i].reference().eq_ignore_ascii_case(name));
            let index = matching.next().ok_or_else(|| format!("No visible 3D model for {name}"))?;
            if matching.any(|i| i != index) { return Err(format!("Multiple footprints named {name}")); }
            Some(index)
        } else { None };
        if auto_hero && leads == [0, 0] {
            return Self::Product.compose(camera, studio, placed, fill, None);
        }
        let preferred_side = if leads[0] == leads[1] { area[1] > area[0] } else { leads[1] > leads[0] };
        let bottom = selected.map_or(preferred_side, |i| studio.design.footprints[i].is_flipped());
        let sign = if bottom { -1.0 } else { 1.0 };
        let surface = studio.surface_z[usize::from(bottom)] * sign;
        let tall = if bottom { -placed.bounds_min[2] } else { placed.bounds_max[2] } - surface;
        let aspect = width / height;
        let crosswise = (x < y) == (aspect >= 1.0);
        let quarter = if crosswise { 90.0 } else { 0.0 };
        let mut centre = std::array::from_fn::<_, 3, _>(|i| (studio.bounds_min[i] + studio.bounds_max[i]) * 0.5);
        centre[0] *= sign;
        centre[2] *= sign;
        let mut subject = centre;
        let mut parts = Vec::new();
        let mut candidates = Vec::new();
        let mut density = [[0.0_f32; 13]; 13];
        let span = x.max(y).max(short);
        let mut ports = 0.0;
        let axis = usize::from(!crosswise);
        for draw in &placed.draws {
            let mesh = &studio.meshes[draw.mesh];
            if mesh.bbox_min[0] > mesh.bbox_max[0] {
                continue;
            }
            for inst in &placed.data[draw.instances.start as usize..draw.instances.end as usize] {
                let mut low = [f32::INFINITY; 3];
                let mut high = [f32::NEG_INFINITY; 3];
                for point in corners(mesh.bbox_min, mesh.bbox_max) {
                    let mut p = glm::mul_vec4(&inst.world, point);
                    p[0] *= sign;
                    p[2] *= sign;
                    for i in 0..3 {
                        low[i] = low[i].min(p[i]);
                        high[i] = high[i].max(p[i]);
                    }
                }
                let rise = (high[2] - surface).max(0.0);
                let area = (high[0] - low[0]) * (high[1] - low[1]);
                let score = rise * area.sqrt();
                let fp = &studio.design.footprints[inst.params[2] as usize];
                if fp.is_flipped() != bottom { continue; }
                if fp.reference().starts_with('J') {
                    ports += score * ((low[axis] + high[axis]) * 0.5 - centre[axis]);
                }
                if rise > 0.0 && area > 0.0 {
                    let top = [(low[0] + high[0]) * 0.5, (low[1] + high[1]) * 0.5, high[2]];
                    let [u, v] = [0, 1].map(|i| (6.0 + 12.0 * (top[i] - centre[i]) / span).round().clamp(0.0, 12.0) as usize);
                    density[v][u] += 1.0;
                    let angle = ((fp.reference().starts_with('U') || fp.reference().starts_with("IC")) && mesh.parts.iter().any(|part| part.material.metallic < 0.5))
                        .then(|| inst.world[0][1].atan2(sign * inst.world[0][0]).to_degrees());
                    let half = [0, 1].map(|i| (high[i] - low[i]) * 0.5);
                    let connector = fp.reference().starts_with('J') || fp.models.iter().any(|m| m.filename.contains("Connector_"));
                    parts.push(Subject { index: inst.params[2] as usize, top, half, height: high[2] - low[2], angle, connector, score: 0.0 });
                    candidates.push((u, v, area.sqrt().min(short * 0.15)));
                }
            }
        }
        for (part, (u, v, size)) in parts.iter_mut().zip(candidates) {
            let mut neighbours = 0.0;
            for j in v.saturating_sub(2)..=(v + 2).min(12) {
                for i in u.saturating_sub(2)..=(u + 2).min(12) {
                    neighbours += density[j][i] / (1 + i.abs_diff(u).pow(2) + j.abs_diff(v).pow(2)) as f32;
                }
            }
            let footprint = part.half[0].hypot(part.half[1]) / short;
            let priority = if part.angle.is_some() { 3.5 / (1.0 + (footprint / 0.25).powi(4)) } else if part.connector { 0.34 } else { 1.0 };
            let fp = &studio.design.footprints[part.index];
            let centrality = 1.0 / (1.0 + 75.0 * ((part.top[0] - centre[0]).hypot(part.top[1] - centre[1]) / span).powi(4));
            let pins = (fp.pads.len() as f32).ln_1p();
            let marked = part.angle.is_some() && !fp.value().trim().is_empty();
            let package = (part.half[0] * part.half[1]).sqrt().min(0.32 * short);
            part.score = if auto_hero {
                let leads = studio.hero_pins(part.index);
                if leads == 0 { continue; }
                leads as f32 * (1.0 + 0.12 * neighbours.ln_1p())
            } else if matches!(self, Self::Hero | Self::Product) {
                package * (1.0 + pins) * centrality * (1.0 + neighbours.ln_1p() * 0.15)
                    * if marked { 3.0 } else if part.connector { 0.18 } else { 1.0 }
            } else { neighbours * size.sqrt() * priority };
        }
        parts.sort_by(|a, b| b.score.total_cmp(&a.score));
        if let Some(index) = selected && !parts.iter().any(|p| p.index == index) {
            return Err(format!("No visible surface for {}", studio.design.footprints[index].reference()));
        }
        let narrow = ((span / short - 1.25) * 0.55).clamp(0.0, 1.0);
        let elevation = if placed.data.is_empty() { 55.0 } else { 33.0 + (tall / short * 36.0).min(12.0) + 5.0 * narrow };
        let diagonal = if aspect >= 1.0 { (1.0 / (aspect * elevation.to_radians().sin())).atan() } else { (aspect * elevation.to_radians().sin()).atan() };
        let azimuth = 23.0 + narrow * (diagonal.to_degrees() - 23.0);
        let mut text_points = Vec::new();
        let silk = if bottom { B_SILKS } else { F_SILKS };
        let mut labels = Vec::new();
        let reading: f64 = studio.design.drawings.iter().filter_map(|drawing| {
            let Drawing::Text(text) = drawing else { return None };
            (text.layer == silk && !text.base.text.trim().is_empty()).then(|| {
                let unit = studio.units_per_mm * 1e-6;
                text_points.push([sign * text.base.pos.x as f32 * unit, -text.base.pos.y as f32 * unit, surface]);
                let weight = (f64::from(text.base.size.y) * 1e-6).powi(2) * text.base.text.len() as f64;
                let angle = text.base.angle.as_radians() * f64::from(sign);
                labels.push((angle as f32, weight as f32));
                weight * (angle + f64::from(quarter).to_radians()).cos()
            })
        }).sum();
        let reverse = if reading.abs() > 1.5 { reading < 0.0 } else { ports > 0.0 };
        let front = if reverse { quarter + 180.0 } else { quarter };
        let elevation = match self {
            Self::Macro => 39.0,
            Self::Diagonal => 49.0,
            Self::Rim => (elevation - 8.0).max(25.0),
            Self::Hero => 46.0,
            Self::Editorial => 90.0,
            Self::Product => elevation + 4.0,
        };
        let tilt = elevation - 90.0;
        let mut turn = front;
        let mut field = if self == Self::Macro { (short * 0.62).min(22.0 * studio.units_per_mm) } else { (short * 0.85).min(33.0 * studio.units_per_mm) };
        field = field.max(4.0 * studio.units_per_mm) * f32::from(Self::DEFAULT_FILL) / f32::from(fill);
        let mut best = f32::NEG_INFINITY;
        let focal_length = match self {
            Self::Macro => 115.0,
            Self::Diagonal => 135.0,
            Self::Rim => 94.0,
            _ => 125.0,
        };
        let tangent = 18.0 / (focal_length * aspect.max(1.0));
        let mut chosen = field;
        let sparse = area[usize::from(bottom)] < 0.06 * x * y && parts.len() >= 4;
        let close = self.close() || (sparse && self == Self::Rim);
        if sparse && !self.close() { field = (short * 0.35).min(28.0 * studio.units_per_mm) * f32::from(Self::DEFAULT_FILL) / f32::from(fill); }
        let upright = |turn: f32| {
            let mut total = 0.0;
            let mut score = 0.0;
            for &(angle, weight) in &labels {
                total += weight;
                score += weight * (turn.to_radians() + angle).cos();
            }
            score / total.max(1.0)
        };
        if close {
            let offset: f32 = match self { Self::Macro => 34.0, Self::Hero => -35.0, _ => -41.0 };
            for part in parts.iter().filter(|p| (!auto_hero || p.score > 0.0) && selected.is_none_or(|i| i == p.index)).take(12) {
                let size = 2.0 * part.half[0].hypot(part.half[1]);
                let height = if self == Self::Hero {
                    (size * 3.02 / aspect).max(5.0 * studio.units_per_mm) * f32::from(Self::DEFAULT_FILL) / f32::from(fill)
                } else { field.max(size * 1.17 / aspect.min(1.0)).min(field * 1.6) };
                let crop = [height * aspect * 0.5, height * 0.5];
                let distance = height / (2.0 * tangent);
                for delta in [offset, -offset, 180.0 + offset, 180.0 - offset, 18.0, -18.0, 162.0, 198.0] {
                    if self == Self::Hero && delta.abs() > 45.0_f32 { continue; }
                    let angle = part.angle.map_or(front, |a| -a) + delta;
                    let loss = obstruction(&parts, part.top, angle, elevation, Some(crop));
                    let (s, c) = angle.to_radians().sin_cos();
                    let (rise, run) = elevation.to_radians().sin_cos();
                    let mut margin = [f32::INFINITY; 4];
                    for a in [-crop[0], crop[0]] {
                        for b in [-crop[1], crop[1]] {
                            let h = part.top[2] - surface;
                            let scale = (distance * rise + h) / (distance * rise - run * b);
                            let along = (scale * b + h * run) / rise;
                            let a = a * scale;
                            let dx = part.top[0] - centre[0] + c * a + s * along;
                            let dy = part.top[1] - centre[1] - s * a + c * along;
                            for (edge, gap) in margin.iter_mut().zip([x * 0.5 - dx, x * 0.5 + dx, y * 0.5 - dy, y * 0.5 + dy]) {
                                *edge = edge.min(gap);
                            }
                        }
                    }
                    let sliver = margin.iter().any(|gap| gap.abs() < height * 0.05);
                    let cuts = margin.iter().filter(|gap| **gap < 0.0).count();
                    if self != Self::Hero && (cuts > 2 || sliver) { continue; }
                    let penalty = if cuts > 2 || sliver { 1.2 } else { 0.0 };
                    let diagonal = if self == Self::Hero && delta.abs() > 25.0 { 1.35 } else { 1.0 };
                    let score = diagonal * part.score * (1.0 + 0.16 * upright(angle)) / (1.0 + loss * 3.6 + penalty + if delta > 90.0 { 0.65 } else { 0.0 });
                    if score > best {
                        (turn, subject, best, chosen) = (angle, part.top, score, height);
                    }
                }
            }
        } else if self != Self::Editorial {
            let offset = azimuth + 43.0 * (1.0 - narrow);
            let prominence = |part: &Subject| part.half[0].hypot(part.half[1]) * part.height;
            let ports = parts.iter().filter(|p| p.connector && p.height < short * 0.30);
            let total = ports.clone().map(prominence).sum::<f32>().max(1e-6);
            for delta in [offset, -offset, 180.0 + offset, 180.0 - offset, 18.0, -18.0, 162.0, 198.0] {
                let angle = front + delta;
                let mut loss = -12.0 * upright(angle) + if delta > 90.0 { 0.85 } else { 0.0 };
                let (s, c) = angle.to_radians().sin_cos();
                for port in ports.clone() {
                    let [x, y, _] = glm::sub(port.top, centre);
                    loss += (s * x + c * y) / span * prominence(port) / total * 16.0 * (1.0 - narrow);
                }
                if let Some(hero) = parts.first() {
                    loss += 4.0 * obstruction(&parts, hero.top, angle, elevation, Some([span * 0.38, short * 0.32]));
                }
                for part in parts.iter().take(40) {
                    let weight = if part.angle.is_some() { 3.0 } else { 0.25 };
                    loss += weight * obstruction(&parts, part.top, angle, elevation, None).min(1.0);
                }
                for &pos in text_points.iter().take(48) {
                    loss += 0.28 * obstruction(&parts, pos, angle, elevation, None).min(1.0);
                }
                if -loss > best { (turn, best) = (angle, -loss); }
            }
        }
        camera.set_projection(if self == Self::Editorial { ProjectionType::Ortho } else { ProjectionType::Perspective });
        camera.perspective_angle = 2.0 * tangent.atan().to_degrees();
        camera.max_zoom = camera.max_zoom.max(2.0 / tangent);
        camera.set_t0_and_t1_current_t();
        camera.rotate_aux_t0 = [0.0; 3];
        camera.view_command_t1(if bottom { View3dType::Bottom } else { View3dType::Top });
        camera.rotate_x_t1(tilt.to_radians());
        camera.rotate_z_t1((turn * sign).to_radians());
        subject[0] *= sign;
        subject[2] *= sign;
        camera.interpolate(1.0);
        let fraction = f32::from(fill) * 0.01;
        if self == Self::Editorial {
            let extent = glm::sub(placed.bounds_max, placed.bounds_min);
            let (w, h) = if crosswise { (extent[1], extent[0]) } else { (extent[0], extent[1]) };
            let pivot = glm::scale(glm::add(placed.bounds_min, placed.bounds_max), 0.5);
            camera.set_look_at_pos_t1(pivot);
            camera.interpolate(1.0);
            camera.zoom(-camera.camera_pos_init[2] * (2.0 * fraction) * camera.frustum.tang / (w / aspect).max(h));
        } else {
            camera.set_look_at_pos_t1(subject);
            camera.interpolate(1.0);
            if close && best.is_finite() {
                let depth = chosen / (2.0 * tangent);
                camera.set_look_at_pos_t1(subject);
                camera.camera_pos_t1 = if self == Self::Hero {
                    let (s, c) = turn.to_radians().sin_cos();
                    let side = (c * (subject[0] * sign - centre[0]) - s * (subject[1] - centre[1])).signum();
                    [0.06 * chosen * aspect * side, -0.035 * chosen, -depth]
                } else { [0.0, 0.0, -depth] };
                camera.zoom_t1 = depth / -camera.camera_pos_init[2];
                camera.interpolate(1.0);
            } else {
                let points = drawn_points(studio, placed);
                let skip = if studio.board.is_empty() { 0 } else { 8 };
                let board = studio.board.iter().map(|v| [v.position[0], v.position[1], v.position[2], 1.0]);
                fit(camera, board.chain(points.into_iter().skip(skip)), [fraction; 2]);
                camera.pan([0.0, -camera.camera_pos[2] * tangent * 0.024, 0.0]);
            }
        }
        camera.set_t0_and_t1_current_t();
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub width: u32,
    pub height: Option<u32>,
    pub tilt_degrees: f32,
    pub turn_degrees: f32,
    pub bottom: bool,
}

impl Default for Shot {
    fn default() -> Shot {
        Shot { width: 1200, height: Some(800), tilt_degrees: -42.0, turn_degrees: -24.0, bottom: false }
    }
}

pub fn studio_picture(input: &Input, shot: Shot, reporter: &mut Reporter) -> Result<((u32, u32), Vec<u8>), ExportError> {
    render(input, shot, None, reporter).map(|(size, pixels, _)| (size, pixels))
}

#[derive(Clone, Copy)]
pub struct Photo<'a> {
    pub reference: Option<&'a str>,
    pub composition: Option<Composition>,
    pub preset: Preset,
    pub samples: u32,
    pub dress_parts: bool,
    pub effects: crate::model3d::pbr::Effects,
    pub fill: u8,
}

pub fn studio_photo(input: &Input, shot: Shot, photo: Photo<'_>, reporter: &mut Reporter) -> Result<((u32, u32), Vec<u8>, bool), ExportError> {
    render(input, shot, Some(photo), reporter)
}

fn render(input: &Input, shot: Shot, photo: Option<Photo<'_>>, reporter: &mut Reporter) -> Result<((u32, u32), Vec<u8>, bool), ExportError> {
    super::refuse_unread(input)?;
    let mut adapter = board3d::viewer_adapter(&sanitize::without_placeholder_drills(input.board), input.project, false, reporter)?;
    let mut cache = model_cache(input);
    if photo.is_none() && let Ok((display, _)) = synth::with_stand_ins(&adapter.board, &mut cache) {
        adapter.board = Arc::new(display);
    }
    let mut camera = TrackBall::new(2.0 * RANGE_SCALE_3D);
    let flat = photo.is_some_and(|p| p.composition.is_none()) && shot.tilt_degrees == 0.0 && shot.turn_degrees == 0.0;
    camera.set_projection(if flat { ProjectionType::Ortho } else { ProjectionType::Perspective });
    camera.set_cur_window_size([shot.width as i32, shot.height.unwrap_or(shot.width) as i32]);
    let mut scene = create_scene::reload(&adapter, &mut camera);
    scene.models = create_scene::load_3d_models(&adapter, &mut cache);
    camera.view_command_t1(if shot.bottom { View3dType::Bottom } else { View3dType::Top });
    camera.rotate_x_t1(shot.tilt_degrees.to_radians());
    camera.rotate_z_t1(shot.turn_degrees.to_radians());
    camera.interpolate(1.0);
    camera.set_t0_and_t1_current_t();
    let studio = StudioScene::new(&adapter, &scene, None);
    let placed = instances(&adapter, &studio, &[]);
    let points = drawn_points(&studio, &placed);
    if let Some(Photo { composition: Some(composition), fill, reference, .. }) = photo {
        composition.compose(&mut camera, &studio, &placed, fill, reference).map_err(ExportError::Board)?;
    } else if !flat || shot.height.is_none() {
        frame(&mut camera, &points, MARGIN);
    }
    if shot.height.is_none() && photo.is_none_or(|p| p.composition.is_none()) {
        for _ in 0..HEIGHT_PASSES {
            camera.set_cur_window_size([shot.width as i32, followed_height(&camera, &points) as i32]);
            frame(&mut camera, &points, MARGIN);
        }
    }
    let size = (shot.width, camera.window_size[1] as u32);
    camera.parameters_changed();
    let (vertices, indices) = model_arrays(&scene);
    let mut headless = StudioHeadless::new(&studio, ModelArrays { vertices: &vertices, indices: &indices }, size);
    let view = View { camera: &camera, effects: Default::default(), preset: Preset::default(), key: place_key(&adapter, &studio, &[]), backdrop: Backdrop::Studio, selection: [0.0; 3] };
    if let Some(photo) = photo {
        let view = View { effects: photo.effects, preset: photo.preset, ..view };
        let arrays = ModelArrays { vertices: &vertices, indices: &indices };
        let mut rig = headless.photographer(&studio, arrays, &placed, view.key.layers, photo.dress_parts).map_err(ExportError::Board)?;
        let rgba = rig.picture(&view, photo.composition, photo.samples, |_| true).expect("uninterrupted exposure");
        return Ok((size, rgba, camera.view_matrix[2][2] < 0.0));
    }
    headless.draw(&studio, &view, &|| placed.clone());
    Ok((size, headless.rgba(), shot.bottom))
}

fn corners(low: [f32; 3], high: [f32; 3]) -> impl Iterator<Item = [f32; 4]> {
    (0..8).map(move |i| [if i & 1 == 0 { low[0] } else { high[0] }, if i & 2 == 0 { low[1] } else { high[1] }, if i & 4 == 0 { low[2] } else { high[2] }, 1.0])
}

pub(super) fn drawn_points(studio: &StudioScene, placed: &Instances) -> Vec<[f32; 4]> {
    let mut points: Vec<[f32; 4]> = corners(studio.bounds_min, studio.bounds_max).collect();
    for draw in &placed.draws {
        let mesh = &studio.meshes[draw.mesh];
        if mesh.bbox_min[0] > mesh.bbox_max[0] {
            continue;
        }
        for instance in &placed.data[draw.instances.start as usize..draw.instances.end as usize] {
            points.extend(corners(mesh.bbox_min, mesh.bbox_max).map(|corner| glm::mul_vec4(&instance.world, corner)));
        }
    }
    points
}

fn followed_height(camera: &TrackBall, points: &[[f32; 4]]) -> u32 {
    let projection = glm::mul(&camera.projection_matrix, &camera.view_matrix);
    let (mut low, mut high) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
    for &point in points {
        let clip = glm::mul_vec4(&projection, point);
        for axis in 0..2 {
            low[axis] = low[axis].min(clip[axis] / clip[3]);
            high[axis] = high[axis].max(clip[axis] / clip[3]);
        }
    }
    let [width, height] = camera.window_size.map(|v| v as f32);
    let aspect = (high[1] - low[1]) * height / ((high[0] - low[0]) * width);
    let across = width * (1.0 - 2.0 * MARGIN);
    let followed = if aspect >= 1.0 { across * aspect + 2.0 * MARGIN * width } else { width * aspect / (1.0 - 2.0 * MARGIN + 2.0 * MARGIN * aspect) };
    (followed.round() as u32).clamp(camera.window_size[0] as u32 / 5, camera.window_size[0] as u32 * 4)
}

pub(super) fn frame(camera: &mut TrackBall, points: &[[f32; 4]], margin: f32) {
    let [width, height] = camera.window_size.map(|v| v as f32);
    let margin = margin * width.min(height);
    fit(camera, points.iter().copied(), [1.0 - 2.0 * margin / width, 1.0 - 2.0 * margin / height]);
}

fn fit(camera: &mut TrackBall, points: impl Iterator<Item = [f32; 4]>, fill: [f32; 2]) {
    let slopes = [camera.frustum.tang * camera.frustum.ratio * fill[0], camera.frustum.tang * fill[1]];
    let mut reach = [[f32::NEG_INFINITY; 2]; 2];
    for point in points {
        let seen = glm::mul_vec4(&camera.view_matrix, point);
        let turned: [f32; 3] = std::array::from_fn(|i| seen[i] - camera.camera_pos[i]);
        for axis in 0..2 {
            reach[axis][0] = reach[axis][0].max(turned[axis] + slopes[axis] * turned[2]);
            reach[axis][1] = reach[axis][1].max(-turned[axis] + slopes[axis] * turned[2]);
        }
    }
    let distance = ((reach[0][0] + reach[0][1]) / (2.0 * slopes[0])).max((reach[1][0] + reach[1][1]) / (2.0 * slopes[1]));
    let wanted = [(reach[0][1] - reach[0][0]) / 2.0, (reach[1][1] - reach[1][0]) / 2.0, -distance];
    camera.pan(std::array::from_fn(|i| wanted[i] - camera.camera_pos[i]));
    camera.zoom = distance / -camera.camera_pos_init[2];
}
