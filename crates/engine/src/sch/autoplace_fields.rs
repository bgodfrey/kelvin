// Port of KiCad 10.0.8 eeschema/autoplace_fields.cpp, with SCH_FIELD::IsHorizJustifyFlipped and GetDrawRotation of
// eeschema/sch_field.cpp.

use crate::geom::box2::Box2I;
use crate::geom::{V2, V2L};

use super::bounding_box::{DrawingSettings, field_bbox, field_text_pos, pin_draw_orient, symbol_body_bbox, symbol_pin_bbox};
use super::common::{HAlign, VAlign};
use super::field::Field;
use super::format::mils_to_iu;
use super::lib_symbol::{LibItem, LibSymbol, Pin, PinOrientation};
use super::symbol::{SYM_MIRROR_X, SYM_ORIENT_0, SYM_ORIENT_90, SYM_ORIENT_180, SYM_ORIENT_270, Symbol};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoplaceAlgo {
    Auto,
    Manual,
}

#[derive(Debug, Clone)]
pub struct ScreenItemBox {
    pub bbox: Box2I,
    pub collision_box: Box2I,
    pub line: Option<(V2, V2)>,
    pub field_boxes: Vec<Box2I>,
}

#[derive(Debug, Clone, Copy)]
struct Collider {
    bbox: Box2I,
    line: Option<(V2, V2)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Collision {
    None,
    Objects,
    HWires,
}

#[derive(Debug, Clone, Copy)]
struct SideAndPins {
    side: V2,
    pins: u32,
}

const SIDE_TOP: V2 = V2::new(0, -1);
const SIDE_BOTTOM: V2 = V2::new(0, 1);
const SIDE_LEFT: V2 = V2::new(-1, 0);
const SIDE_RIGHT: V2 = V2::new(1, 0);

fn round_n(value: i32, n: i32, round_up: bool) -> i32 {
    if value % n != 0 { n * (value / n + i32::from(round_up)) } else { value }
}

fn wire_v_spacing() -> i32 {
    mils_to_iu(100.0)
}

fn h_padding() -> i32 {
    mils_to_iu(25.0)
}

fn v_padding() -> i32 {
    mils_to_iu(15.0)
}

#[derive(Clone, Copy, Debug)]
pub struct AutoplaceOptions {
    pub allow_rejustify: bool,
    pub align_to_grid: bool,
}

impl Default for AutoplaceOptions {
    fn default() -> AutoplaceOptions {
        AutoplaceOptions { allow_rejustify: true, align_to_grid: true }
    }
}

struct Autoplacer<'a> {
    lib: Option<&'a LibSymbol>,
    shown: &'a dyn Fn(&Field) -> String,
    settings: &'a DrawingSettings,
    pins: Vec<&'a Pin>,
    fields: Vec<usize>,
    colliders: Vec<Collider>,
    drawable_area: Box2I,
    symbol_bbox: Box2I,
    fbox_size: V2,
    field_angle: f64,
    is_power_symbol: bool,
    options: AutoplaceOptions,
}

impl Autoplacer<'_> {
    fn field_box(&self, symbol: &Symbol, field: &Field, angle: f64) -> Box2I {
        let mut field = field.clone();
        field.text.angle = angle;
        field_bbox(&field, &(self.shown)(&field), field_text_pos(symbol, field.text.pos), symbol.position, &symbol.transform)
    }

    fn compute_fbox_size(&self, symbol: &Symbol, dynamic: bool) -> V2 {
        let mut max_field_width = 0;
        let mut total_height = 0;
        for &index in &self.fields {
            let field = &symbol.fields[index];
            if !field.text.visible || !field.can_autoplace {
                continue;
            }
            let bbox = self.field_box(symbol, field, self.field_angle);
            max_field_width = max_field_width.max(bbox.width() as i32);
            if !dynamic {
                total_height += wire_v_spacing();
            } else if self.options.align_to_grid {
                total_height += round_n(bbox.height() as i32, mils_to_iu(50.0), true);
            } else {
                total_height += bbox.height() as i32 + mils_to_iu(15.0);
            }
        }
        V2::new(max_field_width, total_height)
    }

    fn pin_side(&self, symbol: &Symbol, pin: &Pin) -> V2 {
        match pin_draw_orient(pin.orientation, &symbol.transform) {
            PinOrientation::Right => SIDE_LEFT,
            PinOrientation::Left => SIDE_RIGHT,
            PinOrientation::Up => SIDE_BOTTOM,
            PinOrientation::Down => SIDE_TOP,
        }
    }

    fn pins_on_side(&self, symbol: &Symbol, side: V2) -> u32 {
        self.pins.iter().filter(|pin| (pin.visible || self.is_power_symbol) && self.pin_side(symbol, pin) == side).count() as u32
    }

    fn preferred_sides(&self, symbol: &Symbol) -> Vec<SideAndPins> {
        let mut sides: Vec<SideAndPins> = [SIDE_RIGHT, SIDE_TOP, SIDE_LEFT, SIDE_BOTTOM]
            .into_iter()
            .map(|side| SideAndPins { side, pins: self.pins_on_side(symbol, side) })
            .collect();
        let orient = symbol.transform.orientation();
        let orient_angle = orient & 0xff;
        let h_mirrored = orient & SYM_MIRROR_X != 0 && (orient_angle == SYM_ORIENT_0 || orient_angle == SYM_ORIENT_180);
        let w = self.symbol_bbox.width() as f64;
        let h = self.symbol_bbox.height() as f64;
        if self.is_power_symbol {
            match orient_angle {
                SYM_ORIENT_0 => {
                    sides.swap(0, 1);
                    sides.swap(1, 3);
                }
                SYM_ORIENT_90 => {
                    sides.swap(0, 2);
                    sides.swap(1, 2);
                }
                SYM_ORIENT_180 => sides.swap(0, 3),
                SYM_ORIENT_270 => sides.swap(1, 2),
                _ => {}
            }
        } else {
            if h_mirrored {
                sides.swap(0, 2);
            }
            if w / h > 3.0 {
                sides.swap(0, 1);
                sides.swap(1, 3);
            }
        }
        sides
    }

    fn possible_collisions(&mut self, symbol: &Symbol, screen: &[ScreenItemBox]) {
        let symbol_box = symbol_body_bbox(symbol, self.lib, true, self.settings.max_error);
        for side in self.preferred_sides(symbol) {
            let mut bbox = Box2I::new(self.field_box_placement(symbol, side), V2L::new(i64::from(self.fbox_size.x), i64::from(self.fbox_size.y)));
            bbox.merge(&symbol_box);
            for item in screen.iter().filter(|item| item.bbox.intersects(&bbox)) {
                self.colliders.extend(item.field_boxes.iter().map(|&field_box| Collider { bbox: field_box, line: None }));
                self.colliders.push(Collider { bbox: item.collision_box, line: item.line });
            }
        }
    }

    fn filter_collisions(&self, rect: &Box2I) -> Vec<Collider> {
        self.colliders.iter().filter(|collider| collider.bbox.intersects(rect)).copied().collect()
    }

    fn colliding_sides(&self, symbol: &Symbol) -> Vec<(V2, Collision)> {
        let check_drawable_area = self.drawable_area.width() > 0 && self.drawable_area.height() > 0;
        let mut colliding = Vec::new();
        for side in [SIDE_RIGHT, SIDE_TOP, SIDE_LEFT, SIDE_BOTTOM] {
            let side_and_pins = SideAndPins { side, pins: self.pins_on_side(symbol, side) };
            let bbox = Box2I::new(self.field_box_placement(symbol, side_and_pins), V2L::new(i64::from(self.fbox_size.x), i64::from(self.fbox_size.y)));
            let mut collision = Collision::None;
            if check_drawable_area && !self.drawable_area.contains_box(&bbox) {
                collision = Collision::Objects;
            }
            for collider in self.filter_collisions(&bbox) {
                collision = match collider.line {
                    Some((start, end)) if side.x == 0 && start.y == end.y && collision != Collision::Objects => Collision::HWires,
                    _ => Collision::Objects,
                };
            }
            if collision != Collision::None {
                colliding.push((side, collision));
            }
        }
        colliding
    }

    fn choose_side_filtered(sides: &mut Vec<SideAndPins>, colliding: &[(V2, Collision)], kind: Collision, last: SideAndPins) -> SideAndPins {
        let mut selection = last;
        sides.retain(|candidate| {
            let collide = colliding.iter().any(|&(side, collision)| side == candidate.side && collision == kind);
            if collide && candidate.pins <= selection.pins {
                selection = *candidate;
            }
            !collide
        });
        selection
    }

    fn choose_side_for_fields(&self, symbol: &Symbol, avoid_collisions: bool) -> SideAndPins {
        let mut sides = self.preferred_sides(symbol);
        sides.reverse();
        let mut side = SideAndPins { side: V2::new(1, 0), pins: u32::MAX };
        if avoid_collisions {
            let colliding = self.colliding_sides(symbol);
            side = Self::choose_side_filtered(&mut sides, &colliding, Collision::Objects, side);
            side = Self::choose_side_filtered(&mut sides, &colliding, Collision::HWires, side);
        }
        if let Some(free) = sides.iter().rev().find(|each| each.pins == 0) {
            return *free;
        }
        for each in &sides {
            if each.pins <= side.pins {
                side = *each;
            }
        }
        side
    }

    fn is_h_justify_flipped(&self, symbol: &Symbol, field: &Field) -> bool {
        let render_center = self.field_box(symbol, field, field.text.angle).centre();
        let pos = field.text.pos;
        let vertical = (field.text.angle == 90.0) != (symbol.transform.y1 != 0);
        match field.text.h_align {
            HAlign::Left => {
                if vertical {
                    render_center.y > pos.y
                } else {
                    render_center.x < pos.x
                }
            }
            HAlign::Right => {
                if vertical {
                    render_center.y < pos.y
                } else {
                    render_center.x > pos.x
                }
            }
            HAlign::Center => false,
        }
    }

    fn justify_field(&self, symbol: &Symbol, field: &mut Field, side: V2) {
        field.text.h_align = HAlign::from_value((-side.x).signum());
        if self.is_h_justify_flipped(symbol, field) {
            field.text.h_align = field.text.h_align.flipped();
        }
        field.text.v_align = VAlign::Center;
    }

    fn field_box_placement(&self, symbol: &Symbol, side_and_pins: SideAndPins) -> V2 {
        let mut center = self.symbol_bbox.centre();
        let mut offs_x = (self.symbol_bbox.width() as i32 + self.fbox_size.x) / 2;
        let mut offs_y = (self.symbol_bbox.height() as i32 + self.fbox_size.y) / 2;
        if side_and_pins.side.x != 0 {
            offs_x += h_padding();
        } else if side_and_pins.side.y != 0 {
            offs_y += v_padding();
        }
        center.x += side_and_pins.side.x * offs_x;
        center.y += side_and_pins.side.y * offs_y;
        let mut x = center.x - self.fbox_size.x / 2;
        let mut y = center.y - self.fbox_size.y / 2;
        if side_and_pins.pins > 0 {
            let mut pins_box = Box2I::default();
            if let Some(lib) = self.lib {
                for pin in self.pins.iter().filter(|pin| (pin.visible || self.is_power_symbol) && self.pin_side(symbol, pin) == side_and_pins.side) {
                    pins_box.merge(&symbol_pin_bbox(symbol, lib, pin));
                }
            }
            let side = side_and_pins.side;
            if side == SIDE_TOP || side == SIDE_BOTTOM {
                x = pins_box.right() + h_padding() * 2;
            } else if side == SIDE_RIGHT || side == SIDE_LEFT {
                y = pins_box.top() - (self.fbox_size.y + v_padding() * 2);
            }
        }
        V2::new(x, y)
    }

    fn fit_fields_between_wires(&mut self, symbol: &Symbol, bbox: &mut Box2I, side: V2) -> bool {
        if side != SIDE_TOP && side != SIDE_BOTTOM {
            return false;
        }
        let colliders = self.filter_collisions(bbox);
        if colliders.is_empty() {
            return false;
        }
        let mut offset = 0;
        for collider in colliders {
            let Some((start, end)) = collider.line else { return false };
            if start.y != end.y {
                return false;
            }
            let this_offset = 3 * wire_v_spacing() / 2 - start.y % wire_v_spacing();
            if offset == 0 {
                offset = this_offset;
            } else if offset != this_offset {
                return false;
            }
        }
        self.fbox_size = self.compute_fbox_size(symbol, false);
        let mut pos = bbox.position();
        pos.y = round_n(pos.y, wire_v_spacing(), side == SIDE_BOTTOM);
        bbox.set_origin(pos);
        true
    }

    fn field_h_placement(&self, symbol: &Symbol, field: &Field, field_box: &Box2I) -> i32 {
        let mut hjust = field.text.h_align as i32;
        if self.is_h_justify_flipped(symbol, field) {
            hjust = -hjust;
        }
        match hjust {
            -1 => field_box.left(),
            1 => field_box.right(),
            _ => field_box.centre().x,
        }
    }

    fn field_v_placement(&self, symbol: &Symbol, field: &Field, accumulated: &mut i32, dynamic: bool) -> i32 {
        let (field_height, padding) = if !dynamic {
            (wire_v_spacing() / 2, wire_v_spacing() / 2)
        } else if self.options.align_to_grid {
            let height = self.field_box(symbol, field, field.text.angle).height() as i32;
            (height, round_n(height, mils_to_iu(50.0), true) - height)
        } else {
            (self.field_box(symbol, field, field.text.angle).height() as i32, mils_to_iu(15.0))
        };
        let placement = *accumulated + padding / 2 + field_height / 2;
        *accumulated += padding + field_height;
        placement
    }

    fn do_autoplace(&mut self, symbol: &mut Symbol, algo: AutoplaceAlgo) {
        let side_and_pins = self.choose_side_for_fields(symbol, algo == AutoplaceAlgo::Manual);
        let field_side = side_and_pins.side;
        let mut field_box = Box2I::new(self.field_box_placement(symbol, side_and_pins), V2L::new(i64::from(self.fbox_size.x), i64::from(self.fbox_size.y)));
        let force_wire_spacing = algo == AutoplaceAlgo::Manual && self.fit_fields_between_wires(symbol, &mut field_box, field_side);
        let mut last_y = field_box.top();
        for index in self.fields.clone() {
            if !symbol.fields[index].text.visible || !symbol.fields[index].can_autoplace {
                continue;
            }
            let mut field = symbol.fields[index].clone();
            field.text.angle = self.field_angle;
            if self.options.allow_rejustify {
                if side_and_pins.pins > 0 {
                    let side = if field_side == SIDE_TOP || field_side == SIDE_BOTTOM { SIDE_RIGHT } else { SIDE_TOP };
                    self.justify_field(symbol, &mut field, side);
                } else {
                    self.justify_field(symbol, &mut field, field_side);
                }
            }
            let mut pos = V2::new(self.field_h_placement(symbol, &field, &field_box), self.field_v_placement(symbol, &field, &mut last_y, !force_wire_spacing));
            if self.options.align_to_grid {
                if field_side.x != 0 {
                    pos.x = round_n(pos.x, mils_to_iu(50.0), field_side.x >= 0);
                }
                if field_side.y != 0 {
                    pos.y = round_n(pos.y, mils_to_iu(50.0), field_side.y >= 0);
                }
            }
            field.text.pos = pos;
            symbol.fields[index] = field;
        }
    }
}

fn unit_pins(lib: Option<&LibSymbol>, unit: i32) -> Vec<&Pin> {
    let Some(lib) = lib else { return Vec::new() };
    lib.items
        .iter()
        .filter_map(|item| match item {
            LibItem::Pin(pin) if unit == 0 || pin.unit == 0 || pin.unit == unit => Some(pin),
            _ => None,
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub fn autoplace_fields(
    symbol: &mut Symbol,
    lib: Option<&LibSymbol>,
    unit: i32,
    is_power_symbol: bool,
    algo: AutoplaceAlgo,
    shown: &dyn Fn(&Field) -> String,
    screen: &[ScreenItemBox],
    drawable_area: Box2I,
    settings: &DrawingSettings,
    options: AutoplaceOptions,
) {
    let mut fields: Vec<usize> = (0..symbol.fields.len()).filter(|&index| symbol.fields[index].text.visible && !symbol.fields[index].text.text.is_empty()).collect();
    crate::sch::std_sort::sort_by(&mut fields, |&a, &b| symbol.fields[a].ordinal() < symbol.fields[b].ordinal());
    let mut placer = Autoplacer {
        lib,
        shown,
        settings,
        pins: unit_pins(lib, unit),
        fields,
        colliders: Vec::new(),
        drawable_area,
        symbol_bbox: symbol_body_bbox(symbol, lib, false, settings.max_error),
        fbox_size: V2::ZERO,
        field_angle: if symbol.transform.y1 != 0 { 90.0 } else { 0.0 },
        is_power_symbol,
        options,
    };
    placer.fbox_size = placer.compute_fbox_size(symbol, true);
    placer.possible_collisions(symbol, screen);
    placer.do_autoplace(symbol, algo);
    symbol.fields_autoplaced = true;
}
