// Port of KiCad 10.0.8 pcbnew/pcb_painter.cpp (PCB_PAINTER::draw( PCB_GROUP ) on LAYER_ANCHOR): the frame around a group that is selected on its own or entered, with the tab that carries its name.

use std::collections::HashSet;

use kelvin_engine::font::strings::printable_char_count;
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::group::Group;
use kelvin_engine::settings::layer_ids::LAYER_ANCHOR;
use rune::{El, LineCap, Shape, canvas, text};

use super::super::groups::Groups;
use super::super::{State, View};
use super::{board, per_point, screen};
use crate::theme::text as ty;

const NAME_POINT_SIZE: i32 = 12;
const MILS_TO_NM: i32 = 25_400;
const FRAME_WIDTH: f32 = 2.0;
const CHARACTER_WIDTH: f32 = 6.0;

fn framed(s: &State, groups: &[&Group], tree: &Groups, entered: Option<Kiid>) -> Vec<Kiid> {
    groups
        .iter()
        .map(|group| group.uuid)
        .filter(|id| {
            let alone = s.selected.contains(id) && !tree.parent(*id).is_some_and(|parent| s.selected.contains(&parent));
            alone || entered == Some(*id)
        })
        .collect()
}

pub fn overlay(s: &State) -> Vec<El> {
    let Some(host) = board::host(s).filter(|_| matches!(s.ui.view, View::Board | View::Footprint)) else { return Vec::new() };
    let Some(color) = s.element_color(LAYER_ANCHOR) else { return Vec::new() };
    let board = host.board;
    let entered = s.entered_group();
    let groups: Vec<&Group> = board.groups.iter().chain(board.footprints.iter().flat_map(|footprint| footprint.groups.iter())).filter(|group| s.selected.contains(&group.uuid) || entered == Some(group.uuid)).collect();
    if groups.is_empty() {
        return Vec::new();
    }
    let tree = Groups::of_board(board);
    let scene = &s.canvases[host.canvas].scene;
    let per_pixel = per_point(s);
    let scaled = ((per_pixel * f64::from(NAME_POINT_SIZE)).round() as i32).abs();
    let text_size = (scaled + NAME_POINT_SIZE * MILS_TO_NM * 2) / 3;
    let mut shape = Shape::new();
    let mut labels = Vec::new();
    for id in framed(s, &groups, &tree, entered) {
        let Some((lo, hi)) = host.pcb.bounds(scene, &HashSet::from([id])) else { continue };
        let corner = |p: V2| screen(s, p);
        let rectangle = [lo, V2::new(hi.x, lo.y), hi, V2::new(lo.x, hi.y)].map(corner);
        shape = shape.stroke_with(rectangle.to_vec(), true, FRAME_WIDTH, LineCap::Butt, color);
        if entered == Some(id) { continue }
        let Some(group) = groups.iter().find(|group| group.uuid == id).filter(|group| !group.name.is_empty()) else { continue };
        let width = i64::from(hi.x) - i64::from(lo.x);
        if i64::from(printable_char_count(&group.name)) * i64::from(text_size) >= width {
            continue;
        }
        let top = V2::new(lo.x, lo.y - 2 * text_size);
        let tab = [lo, top, V2::new(hi.x, top.y), V2::new(hi.x, lo.y)].map(corner);
        shape = shape.stroke_with(tab.to_vec(), false, FRAME_WIDTH, LineCap::Butt, color);
        let [middle_x, middle_y] = corner(V2::new(((i64::from(lo.x) + i64::from(hi.x)) / 2) as i32, lo.y - text_size / 2));
        let half = CHARACTER_WIDTH * printable_char_count(&group.name) as f32 / 2.0;
        labels.push((&group.name, [middle_x - half, middle_y - 12.0]));
    }
    if labels.is_empty() && shape.is_empty() {
        return Vec::new();
    }
    let mut out = vec![canvas(shape).key("group-frames").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))];
    for (k, (name, at)) in labels.into_iter().enumerate() {
        out.push(text(name).key(format!("group-name{k}")).font(ty::MICRO).color(color).pin(Some(at[0]), Some(at[1]), None, None));
    }
    out
}
