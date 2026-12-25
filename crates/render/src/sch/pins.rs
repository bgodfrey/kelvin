// Port of KiCad 10.0.8 eeschema/sch_painter.cpp (draw( SCH_PIN ), drawPinDanglingIndicator, triLine and the pin text
// lambdas), eeschema/pin_layout_cache.cpp and eeschema/sch_pin.cpp (FormatStackedPinForDisplay, GetPinRoot,
// PinDrawOrient, StackedTextSideFlipped, RotatePin, MirrorHorizontallyPin, MirrorVerticallyPin).

use kelvin_engine::font::{self, Angle, Font, Metrics, TextAttributes};
use kelvin_engine::font::text::pen_size_for_normal;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::geom::eda_angle::ANGLE_90;
use kelvin_engine::sch::symbol::Transform;
use kelvin_engine::geom::trigo::rotate_point_around;
use kelvin_engine::geom::{V2, V2D};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::erc::describe::pin_type_text;
use kelvin_engine::sch::format::{IU_PER_MM, mils_to_iu};
use kelvin_engine::sch::bounding_box::pin_draw_orient;
use kelvin_engine::sch::lib_symbol::{Pin, PinOrientation, PinShape, PinType};
use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::settings::layer_ids::*;

use super::dangling::transform_coordinate;
use super::gal::{Gal, Prim};
use super::painter::{ColorKey, Painter};
use super::text::stroke_text;

const PIN_TEXT_MARGIN_MILS: f64 = 4.0;

pub fn target_pin_radius() -> i32 {
    mils_to_iu(15.0)
}

pub struct PlacedPin {
    pub pin: Pin,
    pub uuid: Kiid,
    pub kind: PinType,
    pub shape: PinShape,
    pub dangling: bool,
    pub flip_stacked: bool,
}

pub struct PinParent {
    pub show_pin_names: bool,
    pub show_pin_numbers: bool,
    pub pin_name_offset: i32,
    pub local_power: bool,
    pub max_name_half_height: i32,
}

pub fn stacked_text_side_flipped(orientation: PinOrientation, transform: &Transform) -> bool {
    let rule_side = |o: PinOrientation| if matches!(o, PinOrientation::Up | PinOrientation::Down) { V2::new(-1, 0) } else { V2::new(0, -1) };
    let mapped = transform_coordinate(transform, rule_side(orientation));
    mapped == V2::ZERO - rule_side(pin_draw_orient(orientation, transform))
}

pub fn rotate_pin_ccw(pin: &mut Pin) {
    rotate_point_around(&mut pin.position, V2::ZERO, ANGLE_90);
    pin.orientation = match pin.orientation {
        PinOrientation::Right => PinOrientation::Up,
        PinOrientation::Up => PinOrientation::Left,
        PinOrientation::Left => PinOrientation::Down,
        PinOrientation::Down => PinOrientation::Right,
    };
}

pub fn mirror_pin(pin: &mut Pin, left_right: bool) {
    if left_right {
        pin.position.x = -pin.position.x;
        pin.orientation = match pin.orientation {
            PinOrientation::Right => PinOrientation::Left,
            PinOrientation::Left => PinOrientation::Right,
            other => other,
        };
    } else {
        pin.position.y = -pin.position.y;
        pin.orientation = match pin.orientation {
            PinOrientation::Up => PinOrientation::Down,
            PinOrientation::Down => PinOrientation::Up,
            other => other,
        };
    }
}

pub fn pin_root(pin: &Pin) -> V2 {
    let p = pin.position;
    match pin.orientation {
        PinOrientation::Right => V2::new(p.x + pin.length, p.y),
        PinOrientation::Left => V2::new(p.x - pin.length, p.y),
        PinOrientation::Up => V2::new(p.x, p.y - pin.length),
        PinOrientation::Down => V2::new(p.x, p.y + pin.length),
    }
}

pub fn is_pin_dangling(kind: PinType, dangling: bool) -> bool {
    !matches!(kind, PinType::Nc | PinType::Nic) && dangling
}

fn is_stacked_block(text: &str) -> bool {
    text.starts_with('[') && text.ends_with(']') && text.contains('\n')
}

fn stacked_lines(text: &str) -> Vec<&str> {
    text[1..text.len() - 1].split('\n').collect()
}

fn format_stacked_pin_for_display(number: &str, length: i32, size: i32, face: &Font) -> String {
    if !number.starts_with('[') || !number.ends_with(']') || number.len() < 2 {
        return number.to_owned();
    }
    let max_width = length.max(mils_to_iu(50.0));
    let extents = face.string_boundary_limits(number, V2::new(size, size), pen_size_for_normal(size), false, false, &Metrics::DEFAULT);
    if extents.x <= max_width {
        return number.to_owned();
    }
    let inner = &number[1..number.len() - 1];
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    format!("[{}]", parts.join("\n"))
}

fn text_extents(text: &str, size: i32, face: &Font) -> V2 {
    let pen = pen_size_for_normal(size);
    if is_stacked_block(text) {
        let lines = stacked_lines(text);
        if lines.len() > 1 {
            let spacing = (f64::from(size) * 1.3).round() as i32;
            let mut max_width = lines.iter().map(|l| face.string_boundary_limits(l.trim(), V2::new(size, size), pen, false, false, &Metrics::DEFAULT).x).max().unwrap_or(0);
            let mut height = size + (lines.len() as i32 - 1) * spacing;
            max_width += size / 3 * 4;
            height += size / 3;
            return V2::new(max_width, height);
        }
    }
    face.string_boundary_limits(text, V2::new(size, size), pen, false, false, &Metrics::DEFAULT)
}

fn flipped(align: font::HAlign) -> font::HAlign {
    match align {
        font::HAlign::Left => font::HAlign::Right,
        font::HAlign::Center => font::HAlign::Center,
        font::HAlign::Right => font::HAlign::Left,
    }
}

struct TextInfo {
    text: String,
    size: i32,
    thickness: i32,
    position: V2,
    halign: font::HAlign,
    angle_vertical: bool,
}

struct PinLayout<'p> {
    pin: &'p PlacedPin,
    parent: &'p PinParent,
    face: &'p Font,
    name_thickness: i32,
    number_thickness: i32,
    number_text: String,
    show_electrical_type: bool,
}

impl PinLayout<'_> {
    fn pin_text_offset() -> i32 {
        mils_to_iu((24.0 * 0.15_f64).round())
    }

    fn orient(&self) -> PinOrientation {
        self.pin.pin.orientation
    }

    fn transform_text(&self, info: &mut TextInfo) {
        let base = info.position;
        let rotated = match self.orient() {
            PinOrientation::Right => base,
            PinOrientation::Left => {
                info.halign = flipped(info.halign);
                V2::new(-base.x, -base.y)
            }
            PinOrientation::Up => {
                info.angle_vertical = true;
                V2::new(base.y, -base.x)
            }
            PinOrientation::Down => {
                info.angle_vertical = true;
                info.halign = flipped(info.halign);
                V2::new(-base.y, base.x)
            }
        };
        info.position = rotated + self.pin.pin.position;
    }

    fn transform_box(&self, b: Box2I) -> Box2I {
        let mut b = match self.orient() {
            PinOrientation::Up | PinOrientation::Down => {
                let mut c1 = V2::new(b.left(), b.top());
                let mut c2 = V2::new(b.right(), b.bottom());
                let angle = if self.orient() == PinOrientation::Up { ANGLE_90 } else { -ANGLE_90 };
                rotate_point_around(&mut c1, V2::ZERO, angle);
                rotate_point_around(&mut c2, V2::ZERO, angle);
                if self.orient() == PinOrientation::Down {
                    c1.x = -c1.x;
                    c2.x = -c2.x;
                }
                Box2I::by_corners(c1, c2)
            }
            PinOrientation::Left => b.with_offset(V2::new(-b.centre().x * 2, 0)),
            PinOrientation::Right => b,
        };
        b.offset(self.pin.pin.position);
        b
    }

    fn show_both_name_and_number(&self) -> bool {
        !self.pin.pin.name.is_empty() && self.parent.show_pin_names && self.parent.pin_name_offset == 0
    }

    fn number_info(&self) -> Option<TextInfo> {
        if self.pin.pin.number.is_empty() || !self.parent.show_pin_numbers {
            return None;
        }
        let size = self.pin.pin.number_text_size;
        let perp_height = if self.number_text.contains('\n') {
            self.number_text.split('\n').count() as i32 * (f64::from(size) * 1.3).round() as i32
        } else {
            size
        };
        let offset = perp_height / 2 + Self::pin_text_offset() + mils_to_iu(PIN_TEXT_MARGIN_MILS) + self.number_thickness;
        let flip_stacked = self.number_text.contains('\n') && self.pin.flip_stacked;
        let pos = self.pin.pin.position;
        let half = self.pin.pin.length / 2;
        let side = if self.show_both_name_and_number() || flip_stacked { offset } else { -offset };
        let (position, vertical) = match self.orient() {
            PinOrientation::Up => (V2::new(pos.x + side, pos.y - half), true),
            PinOrientation::Down => (V2::new(pos.x + side, pos.y + half), true),
            PinOrientation::Left => (V2::new(pos.x - half, pos.y + side), false),
            PinOrientation::Right => (V2::new(pos.x + half, pos.y + side), false),
        };
        Some(TextInfo { text: self.number_text.clone(), size, thickness: self.number_thickness, position, halign: font::HAlign::Center, angle_vertical: vertical })
    }

    fn name_info(&self, shadow_width: f64) -> Option<TextInfo> {
        let name = &self.pin.pin.name;
        if name.is_empty() || !self.parent.show_pin_names {
            return None;
        }
        let size = self.pin.pin.name_text_size;
        let thickness = self.name_thickness;
        let mut info = TextInfo { text: name.clone(), size, thickness, position: V2::ZERO, halign: font::HAlign::Center, angle_vertical: false };
        if self.parent.pin_name_offset > 0 {
            let adjust = if self.face.is_outline() { 1.0 } else { 1.2 };
            let shadow_offset = (shadow_width * adjust).round() as i32 / 2;
            info.position = V2::new(self.pin.pin.length + self.parent.pin_name_offset - shadow_offset, 0);
            info.halign = font::HAlign::Left;
            self.transform_text(&mut info);
        } else {
            let clearance = Self::pin_text_offset() + mils_to_iu(PIN_TEXT_MARGIN_MILS);
            let pos = self.pin.pin.position;
            let half = self.pin.pin.length / 2;
            match self.orient() {
                PinOrientation::Up | PinOrientation::Down => {
                    let x = pos.x - (clearance + size / 2 + thickness);
                    let y = if self.orient() == PinOrientation::Down { pos.y + half } else { pos.y - half };
                    info.position = V2::new(x, y);
                    info.angle_vertical = true;
                }
                PinOrientation::Left | PinOrientation::Right => {
                    let y = pos.y - (self.parent.max_name_half_height + clearance + thickness);
                    let x = if self.orient() == PinOrientation::Left { pos.x - half } else { pos.x + half };
                    info.position = V2::new(x, y);
                }
            }
        }
        Some(info)
    }

    fn electrical_type_info(&self, shadow_width: f64) -> Option<TextInfo> {
        if !self.show_electrical_type {
            return None;
        }
        let size = (self.pin.pin.name_text_size * 3 / 4).max((0.7 * IU_PER_MM).round() as i32);
        let thickness = size / 8;
        let adjust = if self.face.is_outline() { 1.0 } else { 1.2 };
        let shadow_offset = (shadow_width * adjust).round() as i32 / 2;
        let mut x = -Self::pin_text_offset() - thickness / 2 + shadow_offset - target_pin_radius();
        if is_pin_dangling(self.pin.kind, self.pin.dangling) {
            x -= target_pin_radius() / 2;
        }
        let mut info = TextInfo { text: pin_type_text(self.pin.kind).to_owned(), size, thickness, position: V2::new(x, 0), halign: font::HAlign::Right, angle_vertical: false };
        self.transform_text(&mut info);
        Some(info)
    }

    fn untransformed_name_box(&self) -> Box2I {
        let offset = if self.parent.show_pin_names { self.parent.pin_name_offset } else { 0 };
        let extents = text_extents(&self.pin.pin.name, self.pin.pin.name_text_size, self.face);
        let length = self.pin.pin.length;
        if offset > 0 {
            Box2I::by_center(V2::new(length, 0), extents.to_v2l()).with_offset(V2::new(extents.x / 2 + offset, 0))
        } else {
            Box2I::by_center(V2::new(length / 2, 0), extents.to_v2l()).with_offset(V2::new(0, -extents.y / 2 - Self::pin_text_offset()))
        }
    }

    fn alt_icon_box(&self, show_alt_icons: bool) -> Option<Box2I> {
        if self.pin.pin.alternates.is_empty() || !show_alt_icons {
            return None;
        }
        let name_box = self.untransformed_name_box();
        let icon = self.pin.pin.name_text_size.min(15_000);
        let y = (name_box.top() + name_box.bottom()) / 2;
        let x = if self.parent.pin_name_offset > 0 {
            (f64::from(name_box.right()) + f64::from(icon) * 0.75) as i32
        } else {
            (f64::from(name_box.left()) - f64::from(icon) * 0.75) as i32
        };
        Some(self.transform_box(Box2I::by_center(V2::new(x, y), V2::new(icon, icon).to_v2l())))
    }
}

impl Painter<'_> {
    fn external_pin_deco_size(&self, pin: &Pin) -> i32 {
        if self.settings.pin_symbol_size > 0 { self.settings.pin_symbol_size } else { pin.number_text_size / 2 }
    }

    fn internal_pin_deco_size(&self, pin: &Pin) -> i32 {
        if self.settings.pin_symbol_size > 0 {
            self.settings.pin_symbol_size
        } else if pin.name_text_size != 0 {
            pin.name_text_size / 2
        } else {
            pin.number_text_size / 2
        }
    }

    pub fn draw_pin(&self, out: &mut Vec<Prim>, item: usize, placed: &PlacedPin, parent: &PinParent, layer: i32, dimmed: bool) {
        let shadows = layer == LAYER_SELECTION_SHADOWS;
        let drawing_dangling = layer == LAYER_DANGLING;
        if self.settings.is_printing && (shadows || drawing_dangling) {
            return;
        }
        let pin = &placed.pin;
        let state = self.state(placed.uuid);
        let is_dangling = is_pin_dangling(placed.kind, placed.dangling);
        if shadows && !(state.brightened || state.selected) {
            return;
        }
        let mut color = self.render_color(&ColorKey::Plain, LAYER_PIN, state, shadows, dimmed, false);
        if !pin.visible {
            if self.settings.is_printing {
                return;
            }
            if self.settings.show_hidden_pins {
                color = self.render_color(&ColorKey::Plain, LAYER_HIDDEN, state, shadows, dimmed, false);
            } else {
                let global_power = placed.kind == PinType::PowerIn && !parent.local_power;
                if drawing_dangling && is_dangling && global_power {
                    self.draw_pin_dangling_indicator(out, item, layer, pin, &color, shadows, state.brightened);
                }
                return;
            }
        }
        if drawing_dangling {
            if is_dangling {
                self.draw_pin_dangling_indicator(out, item, layer, pin, &color, shadows, state.brightened);
            }
            return;
        }
        if layer == LAYER_OP_CURRENTS {
            self.draw_pin_operating_point(out, item, pin, placed.uuid);
            return;
        }
        let pos = V2D::from(pin.position);
        let p0 = V2D::from(pin_root(pin));
        let dir = V2D::new(sign(pos.x - p0.x), sign(pos.y - p0.y));
        let pen = self.effective_pen_width(0, true);
        let radius = f64::from(self.external_pin_deco_size(pin));
        let diam = radius * 2.0;
        let clock = f64::from(self.internal_pin_deco_size(pin));
        {
            let mut gal = self.gal(out, layer, item);
            gal.is_stroke = true;
            gal.is_fill = false;
            gal.line_width = self.line_width(pen, state, shadows);
            gal.stroke_color = color;
            let tri = |gal: &mut Gal, a: V2D, b: V2D, c: V2D| {
                gal.draw_line(a, b);
                gal.draw_line(b, c);
            };
            if placed.kind == PinType::Nc {
                let r = f64::from(target_pin_radius());
                gal.draw_line(p0, pos);
                gal.draw_line(pos + V2D::new(-1.0, -1.0) * r, pos + V2D::new(1.0, 1.0) * r);
                gal.draw_line(pos + V2D::new(1.0, -1.0) * r, pos + V2D::new(-1.0, 1.0) * r);
            } else {
                match placed.shape {
                    PinShape::Line => gal.draw_line(p0, pos),
                    PinShape::Inverted => {
                        gal.draw_circle(p0 + dir * radius, radius);
                        gal.draw_line(p0 + dir * diam, pos);
                    }
                    PinShape::InvertedClock => {
                        let pc = p0 - dir * clock;
                        tri(&mut gal, p0 + V2D::new(dir.y, -dir.x) * clock, pc, p0 + V2D::new(-dir.y, dir.x) * clock);
                        gal.draw_circle(p0 + dir * radius, radius);
                        gal.draw_line(p0 + dir * diam, pos);
                    }
                    PinShape::ClockLow | PinShape::FallingEdgeClock => {
                        let pc = p0 - dir * clock;
                        tri(&mut gal, p0 + V2D::new(dir.y, -dir.x) * clock, pc, p0 + V2D::new(-dir.y, dir.x) * clock);
                        if dir.y == 0.0 {
                            tri(&mut gal, p0 + V2D::new(dir.x, 0.0) * diam, p0 + V2D::new(dir.x, -1.0) * diam, p0);
                        } else {
                            tri(&mut gal, p0 + V2D::new(0.0, dir.y) * diam, p0 + V2D::new(-1.0, dir.y) * diam, p0);
                        }
                        gal.draw_line(p0, pos);
                    }
                    PinShape::Clock => {
                        gal.draw_line(p0, pos);
                        if dir.y == 0.0 {
                            tri(&mut gal, p0 + V2D::new(0.0, clock), p0 + V2D::new(-dir.x * clock, 0.0), p0 + V2D::new(0.0, -clock));
                        } else {
                            tri(&mut gal, p0 + V2D::new(clock, 0.0), p0 + V2D::new(0.0, -dir.y * clock), p0 + V2D::new(-clock, 0.0));
                        }
                    }
                    PinShape::InputLow => {
                        gal.draw_line(p0, pos);
                        if dir.y == 0.0 {
                            tri(&mut gal, p0 + V2D::new(dir.x, 0.0) * diam, p0 + V2D::new(dir.x, -1.0) * diam, p0);
                        } else {
                            tri(&mut gal, p0 + V2D::new(0.0, dir.y) * diam, p0 + V2D::new(-1.0, dir.y) * diam, p0);
                        }
                    }
                    PinShape::OutputLow => {
                        gal.draw_line(p0, pos);
                        if dir.y == 0.0 {
                            gal.draw_line(p0 - V2D::new(0.0, diam), p0 + V2D::new(dir.x, 0.0) * diam);
                        } else {
                            gal.draw_line(p0 - V2D::new(diam, 0.0), p0 + V2D::new(0.0, dir.y) * diam);
                        }
                    }
                    PinShape::NonLogic => {
                        gal.draw_line(p0, pos);
                        let a = V2D::new(dir.x + dir.y, dir.y - dir.x) * radius;
                        let b = V2D::new(dir.x - dir.y, dir.x + dir.y) * radius;
                        gal.draw_line(p0 - a, p0 + a);
                        gal.draw_line(p0 - b, p0 + b);
                    }
                }
            }
        }
        if shadows && !self.settings.draw_selected_children {
            return;
        }
        let name_stroke = (pen as f32).min((f64::from(pin.name_text_size) * 0.18) as f32) as i32;
        let number_stroke = (pen as f32).min((f64::from(pin.number_text_size) * 0.18) as f32) as i32;
        let shadow_width = if shadows { self.shadow_width(state.brightened) } else { 0.0 };
        let face = self.default_font();
        let layout = PinLayout {
            pin: placed,
            parent,
            face: &face,
            name_thickness: name_stroke,
            number_thickness: number_stroke,
            number_text: format_stacked_pin_for_display(&pin.number, pin.length, pin.number_text_size, &face),
            show_electrical_type: self.settings.show_pins_electrical_type,
        };
        let text_color = |drawn: i32| {
            let layer = if pin.visible { drawn } else { LAYER_HIDDEN };
            self.render_color(&ColorKey::Plain, layer, state, shadows, dimmed, false)
        };
        if let Some(info) = layout.number_info() {
            self.draw_pin_text(out, item, layer, &face, &info, &text_color(LAYER_PINNUM), shadow_width);
        }
        if let Some(info) = layout.name_info(shadow_width) {
            let color = text_color(LAYER_PINNAM);
            self.draw_pin_text(out, item, layer, &face, &info, &color, shadow_width);
            if let Some(icon) = layout.alt_icon_box(self.settings.show_pin_alt_icons) {
                let center = V2D::from(icon.centre());
                self.draw_alt_pin_modes_icon(out, item, layer, center, icon.width() as f64, true, info.angle_vertical, shadow_width as i32, &color);
            }
        }
        if let Some(info) = layout.electrical_type_info(shadow_width) {
            self.draw_pin_text(out, item, layer, &face, &info, &text_color(LAYER_PRIVATE_NOTES), shadow_width);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_pin_dangling_indicator(&self, out: &mut Vec<Prim>, item: usize, layer: i32, pin: &Pin, color: &Color4d, shadows: bool, brightened: bool) {
        let mut gal = self.gal(out, layer, item);
        gal.stroke_color = color.brightened(0.3);
        gal.is_fill = false;
        gal.is_stroke = true;
        gal.line_width = if shadows { self.shadow_width(brightened) } else { self.settings.dangling_indicator_thickness() };
        gal.draw_circle(V2D::from(pin.position), f64::from(target_pin_radius()));
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_pin_text(&self, out: &mut Vec<Prim>, item: usize, layer: i32, face: &Font, info: &TextInfo, color: &Color4d, shadow_width: f64) {
        let mut gal = self.gal(out, layer, item);
        gal.stroke_color = color.clone();
        gal.fill_color = color.clone();
        let mut attrs = TextAttributes {
            font_name: self.settings.default_font.clone(),
            halign: info.halign,
            valign: font::VAlign::Center,
            angle: Angle::from_degrees(if info.angle_vertical { 90.0 } else { 0.0 }),
            stroke_width: info.thickness,
            size: V2::new(info.size, info.size),
            ..TextAttributes::default()
        };
        if layer == LAYER_SELECTION_SHADOWS {
            attrs.stroke_width += shadow_width.round() as i32;
        }
        if !is_stacked_block(&info.text) || stacked_lines(&info.text).len() < 2 {
            stroke_text(&mut gal, face, &info.text, info.position, &attrs);
            return;
        }
        let lines: Vec<&str> = stacked_lines(&info.text);
        let spacing = (f64::from(attrs.size.y) * 1.3).round() as i32;
        let total = f64::from((lines.len() as i32 - 1) * spacing);
        let mut start = V2D::from(info.position);
        if info.angle_vertical {
            match attrs.halign {
                font::HAlign::Right => start.x -= total,
                font::HAlign::Center => start.x -= total / 2.0,
                font::HAlign::Left => {}
            }
        } else {
            start.y -= total / 2.0;
        }
        for (k, line) in lines.iter().enumerate() {
            let step = f64::from(k as i32 * spacing);
            let at = if info.angle_vertical { V2D::new(start.x + step, start.y) } else { V2D::new(start.x, start.y + step) };
            stroke_text(&mut gal, face, line.trim(), at.round(), &attrs);
        }
        let brace_width = attrs.size.x / 3;
        let max_line_width = lines.iter().map(|l| face.string_boundary_limits(l.trim(), attrs.size, attrs.stroke_width, false, false, &Metrics::DEFAULT).x).max().unwrap_or(0);
        let extra = attrs.size.y / 3;
        let spacing_perp = f64::from(max_line_width / 2 + brace_width);
        let mut brace_start = start;
        let mut brace_end = start;
        gal.line_width = f64::from(attrs.stroke_width);
        gal.is_fill = false;
        gal.is_stroke = true;
        let brace = |gal: &mut Gal, top: V2D, bottom: V2D, left: bool| {
            let mid = (top + bottom) / 2.0;
            let offset = f64::from(if left { -brace_width } else { brace_width });
            let (mut p2, mut p3, mut p4) = (top, mid, bottom);
            if info.angle_vertical {
                p2.y += offset / 2.0;
                p3.y += offset;
                p4.y += offset / 2.0;
            } else {
                p2.x += offset / 2.0;
                p3.x += offset;
                p4.x += offset / 2.0;
            }
            gal.draw_line(top, p2);
            gal.draw_line(p2, p3);
            gal.draw_line(p3, p4);
            gal.draw_line(p4, bottom);
        };
        if info.angle_vertical {
            brace_end.x += total;
            brace_start.x -= f64::from(2 * extra);
            let shift = V2D::new(0.0, spacing_perp);
            brace(&mut gal, brace_start - shift, brace_end - shift, true);
            brace(&mut gal, brace_start + shift, brace_end + shift, false);
        } else {
            brace_end.y += total;
            brace_start.y -= f64::from(2 * extra);
            let shift = V2D::new(spacing_perp, 0.0);
            brace(&mut gal, brace_start - shift, brace_end - shift, true);
            brace(&mut gal, brace_start + shift, brace_end + shift, false);
        }
    }
}

fn sign(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        0.0
    }
}
