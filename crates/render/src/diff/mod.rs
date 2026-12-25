mod board;
mod marks;
mod page;
mod sheet;
mod strip;
mod strip_board;
mod strip_sheet;
use std::collections::HashMap;

use kelvin_engine::geom::V2;
use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::vcs::diff::{Category, Diff, Motion, Status};

use crate::pcb::kelvin::{oklch, porcelain_ground};
use crate::scene::{Handle, LayerId, LayerStyle, Rgb, Scene, Shape};

pub use board::board_overlay;
pub use sheet::{sheet_overlay, SheetSide};
pub use strip::StripOptions;
pub use strip_board::{board_strip, bring_forward, buried_layers, inputs, view_options, BoardViews};
pub use strip_sheet::{schematic_strip, sheet_views, SheetView};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DiffColors {
    pub added: Rgb,
    pub removed: Rgb,
    pub moved: Rgb,
    pub changed: Rgb,
    pub ground: Rgb,
    pub ink: Rgb,
}

impl DiffColors {
    pub fn porcelain() -> DiffColors {
        DiffColors {
            added: shade(0.58, 0.15, 150.0),
            removed: shade(0.57, 0.2, 25.0),
            moved: shade(0.68, 0.15, 70.0),
            changed: shade(0.55, 0.16, 265.0),
            ground: rgb(&porcelain_ground()),
            ink: shade(0.26, 0.008, 85.0),
        }
    }

    pub fn cold() -> DiffColors {
        DiffColors {
            added: shade(0.78, 0.17, 150.0),
            removed: shade(0.68, 0.2, 22.0),
            moved: shade(0.82, 0.15, 75.0),
            changed: shade(0.75, 0.13, 250.0),
            ground: rgb(&crate::pcb::kelvin::ground()),
            ink: shade(0.95, 0.006, 258.0),
        }
    }

    pub fn of(&self, status: Status) -> Rgb {
        match status {
            Status::Added => self.added,
            Status::Removed => self.removed,
            Status::Moved => self.moved,
            Status::Changed => self.changed,
        }
    }
}

fn rgb(color: &Color4d) -> Rgb {
    [color.r as f32, color.g as f32, color.b as f32]
}

pub(crate) fn shade(l: f64, c: f64, h: f64) -> Rgb {
    rgb(&oklch(l, c, h))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Role {
    Fill,
    Old,
    Solid,
    Hole,
    OldInk,
    Ink,
}

const ROLES: [Role; 6] = [Role::Fill, Role::Old, Role::Solid, Role::Hole, Role::OldInk, Role::Ink];
const PAINT_ORDER: [Status; 4] = [Status::Removed, Status::Changed, Status::Moved, Status::Added];

fn opacity(role: Role, status: Status) -> f32 {
    match (role, status) {
        (Role::Fill, Status::Added | Status::Removed) => 0.34,
        (Role::Fill, _) => 0.2,
        (Role::Old, Status::Removed) => 0.6,
        (Role::Old, _) => 0.3,
        (Role::OldInk, Status::Removed) => 0.75,
        (Role::OldInk, _) => 0.4,
        (Role::Solid, _) => 0.94,
        (Role::Hole | Role::Ink, _) => 1.0,
    }
}

#[derive(Clone, Debug)]
pub struct Marker {
    pub entry: usize,
    pub status: Status,
    pub category: Category,
    pub lo: V2,
    pub hi: V2,
    pub motions: Vec<Motion>,
}

pub struct Overlay {
    layers: HashMap<(Role, Status), LayerId>,
    marks: HashMap<Status, LayerId>,
    focus: LayerId,
    colors: DiffColors,
    markers: Vec<Marker>,
    decorations: Vec<Handle>,
    flipped: bool,
}

impl Overlay {
    pub(crate) fn new(scene: &mut Scene, colors: DiffColors, flipped: bool) -> Overlay {
        let mut layers = HashMap::new();
        for role in ROLES {
            for status in PAINT_ORDER {
                let color = if role == Role::Hole { colors.ground } else { colors.of(status) };
                layers.insert((role, status), scene.add_layer(LayerStyle { color, opacity: opacity(role, status), visible: true }));
            }
        }
        let marks = PAINT_ORDER.iter().map(|&status| (status, scene.add_layer(LayerStyle { color: colors.of(status), opacity: 1.0, visible: true }))).collect();
        let focus = scene.add_layer(LayerStyle { color: colors.ink, opacity: 0.9, visible: true });
        Overlay { layers, marks, focus, colors, markers: Vec::new(), decorations: Vec::new(), flipped }
    }

    pub(crate) fn put(&self, scene: &mut Scene, role: Role, status: Status, shape: &Shape) {
        scene.insert(self.layers[&(role, status)], shape);
    }

    pub(crate) fn mark(&mut self, diff: &Diff, sheet: Option<usize>) {
        self.markers = diff
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| sheet.is_none_or(|sheet| entry.sheet == sheet))
            .filter_map(|(at, entry)| {
                let area = entry.area?;
                let motions = entry.changes.iter().filter_map(|&change| diff.changes[change].motion).collect();
                let (mut lo, mut hi) = (V2::new(area.left(), area.top()), V2::new(area.right(), area.bottom()));
                if self.flipped {
                    (lo.x, hi.x) = (-hi.x, -lo.x);
                }
                Some(Marker { entry: at, status: entry.status, category: entry.category, lo, hi, motions })
            })
            .collect();
    }

    pub fn markers(&self) -> &[Marker] {
        &self.markers
    }

    pub fn colors(&self) -> &DiffColors {
        &self.colors
    }

    pub fn decorate(&mut self, scene: &mut Scene, pixels_per_unit: f64, focus: Option<usize>) {
        for handle in self.decorations.drain(..) {
            scene.remove(handle);
        }
        let unit = 1.0 / pixels_per_unit.max(f64::MIN_POSITIVE);
        for marker in &self.markers {
            let layer = self.marks[&marker.status];
            for shape in marks::shapes(marker, unit, self.flipped) {
                self.decorations.push(scene.insert(layer, &shape));
            }
        }
        if let Some(marker) = focus.and_then(|entry| self.markers.iter().find(|marker| marker.entry == entry)) {
            for shape in marks::focus(marker, unit) {
                self.decorations.push(scene.insert(self.focus, &shape));
            }
        }
    }
}

fn luminance([r, g, b]: Rgb) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub(crate) fn ghost(scene: &mut Scene) {
    let ground = scene.background;
    for index in 0..scene.layer_count() {
        if scene.layers[index].backdrop {
            continue;
        }
        let layer = LayerId::at(index);
        let mut style = scene.layer_style(layer);
        style.color = crate::scene::dim([luminance(style.color); 3], ground, false);
        scene.set_layer_style(layer, style);
        scene.set_layer_palette(layer, Vec::new());
    }
}
