// Port of KiCad 10.0.8 eeschema/sch_painter.cpp (draw( SCH_SYMBOL ), draw( LIB_SYMBOL )), eeschema/symb_transforms_utils.cpp
// (OrientAndMirrorSymbolItems), eeschema/sch_text.cpp and eeschema/sch_textbox.cpp (Rotate, MirrorHorizontally,
// MirrorVertically, NormalizeJustification), eeschema/lib_symbol.cpp (GetDummy, GetBodyBoundingBox) and
// eeschema/sch_symbol.cpp (doGetBoundingBox).

use std::collections::HashMap;

use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::geom::eda_angle::ANGLE_90;
use kelvin_engine::geom::trigo::rotate_point_around;
use kelvin_engine::geom::{V2, V2D};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::bounding_box::text_item;
use kelvin_engine::sch::common::{EdaText, HAlign, VAlign};
use kelvin_engine::sch::format::mils_to_iu;
use kelvin_engine::sch::lib_symbol::{LibItem, LibSymbol, Pin, PowerKind};
use kelvin_engine::sch::shape::{Shape, ShapeKind};
use kelvin_engine::sch::symbol::Symbol;
use kelvin_engine::sch::text::{Text, TextBox};
use kelvin_engine::settings::layer_ids::*;

use super::context::Owner;
use super::dangling::transform_coordinate;
use super::gal::{FIELD_PART_BASE, Prim, tag_part};
use super::painter::Painter;
use super::settings::{DEFAULT_LINE_WIDTH_MILS, EXCLUDE_FROM_SIMULATION_LINE_WIDTH_MILS};
use super::pins::{mirror_pin, pin_root, rotate_pin_ccw, stacked_text_side_flipped, target_pin_radius, PinParent, PlacedPin};
use super::shapes::{mirror_shape, move_shape, rotate_shape_ccw, shape_bounding_box, shape_view_layers};
use super::text::{is_fields_layer, text_box, FieldOwner, TextDraw, TextKind};
use super::textboxes::text_box_view_layers;

pub const SYMBOL_LAYERS: [i32; 10] = [
    LAYER_DANGLING,
    LAYER_OP_CURRENTS,
    LAYER_DEVICE,
    LAYER_REFERENCEPART,
    LAYER_VALUEPART,
    LAYER_FIELDS,
    LAYER_DEVICE_BACKGROUND,
    LAYER_SHAPES_BACKGROUND,
    LAYER_NOTES_BACKGROUND,
    LAYER_SELECTION_SHADOWS,
];

fn orient_mirror(orientation: i32) -> (u32, bool, bool) {
    use kelvin_engine::sch::symbol::{SYM_MIRROR_X as MX, SYM_MIRROR_Y as MY, SYM_ORIENT_0 as O0, SYM_ORIENT_180 as O180, SYM_ORIENT_270 as O270, SYM_ORIENT_90 as O90};
    const LIST: [(i32, u32, bool, bool); 12] = [
        (O0, 0, false, false),
        (O90, 1, false, false),
        (O180, 2, false, false),
        (O270, 3, false, false),
        (MX + O0, 0, true, false),
        (MX + O90, 1, true, false),
        (MY, 0, false, true),
        (MX + O270, 3, true, false),
        (MY + O0, 0, false, true),
        (MY + O90, 1, false, true),
        (MY + O180, 2, false, true),
        (MY + O270, 3, false, true),
    ];
    LIST.iter().find(|e| e.0 == orientation).map_or((0, false, false), |e| (e.1, e.2, e.3))
}

enum Placed {
    Shape(Shape),
    Text(Text),
    TextBox(TextBox),
    Pin(PlacedPin),
}

impl Placed {
    fn unit_and_body_style(&self) -> (i32, i32) {
        match self {
            Placed::Shape(s) => (s.unit, s.body_style),
            Placed::Text(t) => (t.unit, t.body_style),
            Placed::TextBox(t) => (t.unit, t.body_style),
            Placed::Pin(p) => (p.pin.unit, p.pin.body_style),
        }
    }

    fn view_layers(&self) -> Vec<i32> {
        match self {
            Placed::Shape(s) => shape_view_layers(s, LAYER_DEVICE),
            Placed::Text(t) => vec![if t.private { LAYER_PRIVATE_NOTES } else { LAYER_DEVICE }, LAYER_SELECTION_SHADOWS],
            Placed::TextBox(t) => text_box_view_layers(t, LAYER_DEVICE),
            Placed::Pin(_) => vec![LAYER_DANGLING, LAYER_DEVICE, LAYER_SELECTION_SHADOWS, LAYER_OP_CURRENTS, LAYER_PINNAM, LAYER_PINNUM],
        }
    }
}

fn normalize_justification(text: &mut EdaText, inverse: bool) {
    if text.h_align == HAlign::Center && text.v_align == VAlign::Center {
        return;
    }
    let bbox = text_box(&text_item(text, &text.text));
    let (w, h) = ((bbox.width() / 2) as i32, (bbox.height() / 2) as i32);
    let mut delta = V2::ZERO;
    let horizontal = text.angle == 0.0 || text.angle == 180.0;
    let along = match text.h_align {
        HAlign::Left => w,
        HAlign::Right => -w,
        HAlign::Center => 0,
    };
    let across = match text.v_align {
        VAlign::Top => -h,
        VAlign::Bottom => h,
        VAlign::Center => 0,
    };
    if horizontal {
        delta.x = along;
        delta.y = across;
    } else {
        delta.y = along;
        delta.x = -across;
    }
    text.pos = if inverse { text.pos - delta } else { text.pos + delta };
}

fn rotate_text_ccw(text: &mut EdaText) {
    let mut pt = text.pos;
    rotate_point_around(&mut pt, V2::ZERO, ANGLE_90);
    if text.angle == 90.0 {
        text.h_align = text.h_align.flipped();
    }
    text.angle = if text.angle == 90.0 { 0.0 } else { 90.0 };
    text.pos = pt;
}

fn mirror_text(text: &mut EdaText, left_right: bool) {
    normalize_justification(text, false);
    let horizontal = text.angle == 0.0 || text.angle == 180.0;
    if left_right {
        text.pos.x = -text.pos.x;
        if horizontal {
            text.h_align = text.h_align.flipped();
        } else {
            text.v_align = text.v_align.flipped();
        }
    } else {
        text.pos.y = -text.pos.y;
        if horizontal {
            text.v_align = text.v_align.flipped();
        } else {
            text.h_align = text.h_align.flipped();
        }
    }
    normalize_justification(text, true);
}

fn rotate_text_box_ccw(text_box: &mut TextBox) {
    rotate_point_around(&mut text_box.start, V2::ZERO, ANGLE_90);
    rotate_point_around(&mut text_box.end, V2::ZERO, ANGLE_90);
    text_box.text.angle = if text_box.text.angle == 90.0 { 0.0 } else { 90.0 };
}

fn mirror_text_box(text_box: &mut TextBox, left_right: bool) {
    let horizontal = text_box.text.angle == 0.0;
    if left_right {
        text_box.start.x = -text_box.start.x;
        text_box.end.x = -text_box.end.x;
    } else {
        text_box.start.y = -text_box.start.y;
        text_box.end.y = -text_box.end.y;
    }
    if horizontal == left_right {
        text_box.text.h_align = text_box.text.h_align.flipped();
    }
}

fn dummy_symbol() -> LibSymbol {
    let mut symbol = LibSymbol::new("");
    let mut square = Shape::new(ShapeKind::Rectangle, Kiid::default());
    square.start = V2::new(mils_to_iu(-200.0), mils_to_iu(200.0));
    square.end = V2::new(mils_to_iu(200.0), mils_to_iu(-200.0));
    symbol.items.push(LibItem::Shape(square));
    let mut text = Text::new(Kiid::default());
    text.text = EdaText::new("??");
    text.text.size = V2::new(mils_to_iu(150.0), mils_to_iu(150.0));
    symbol.items.push(LibItem::Text(text));
    symbol
}

fn symbol_pin_links(symbol: &Symbol, lib: &LibSymbol) -> HashMap<usize, usize> {
    let mut links = HashMap::new();
    let mut taken = vec![false; symbol.pins.len()];
    let mut unassigned = Vec::new();
    for (k, item) in lib.items.iter().enumerate() {
        let LibItem::Pin(pin) = item else { continue };
        if pin.body_style != 0 && symbol.body_style != 0 && symbol.body_style != pin.body_style {
            continue;
        }
        match (0..symbol.pins.len()).find(|&i| !taken[i] && symbol.pins[i].number == pin.number) {
            Some(i) => {
                taken[i] = true;
                links.insert(k, i);
            }
            None => unassigned.push(k),
        }
    }
    let mut reuse = (0..symbol.pins.len()).filter(|&i| !taken[i]).collect::<Vec<_>>().into_iter();
    for k in unassigned {
        if let Some(i) = reuse.next() {
            links.insert(k, i);
        }
    }
    links
}

fn lib_pin_bounding_box(painter: &Painter, pin: &Pin) -> Box2I {
    let deco = if painter.settings.pin_symbol_size > 0 { painter.settings.pin_symbol_size } else { pin.number_text_size / 2 };
    let int_deco = if painter.settings.pin_symbol_size > 0 {
        painter.settings.pin_symbol_size
    } else if pin.name_text_size != 0 {
        pin.name_text_size / 2
    } else {
        pin.number_text_size / 2
    };
    use kelvin_engine::sch::lib_symbol::{PinOrientation, PinShape, PinType};
    let mut bbox = Box2I::by_corners(V2::ZERO, V2::new(pin.length, 0));
    let invert = || Box2I::by_center(V2::new(-deco, 0), V2::new(deco * 2, deco * 2).to_v2l());
    let low = || Box2I::by_corners(V2::new(-deco * 2, -deco * 2), V2::ZERO);
    let clock = || Box2I::by_corners(V2::new(0, -int_deco), V2::new(int_deco, int_deco));
    let deco_box = match pin.shape {
        PinShape::Inverted => Some(invert()),
        PinShape::Clock => Some(clock()),
        PinShape::InvertedClock => Some(*invert().merge(&clock())),
        PinShape::InputLow => Some(low()),
        PinShape::FallingEdgeClock | PinShape::ClockLow => Some(*low().merge(&clock())),
        PinShape::NonLogic => Some(Box2I::by_center(V2::ZERO, V2::new(deco * 2, deco * 2).to_v2l())),
        PinShape::Line | PinShape::OutputLow => None,
    };
    if let Some(deco_box) = deco_box {
        bbox.merge(&deco_box.with_offset(V2::new(pin.length, 0)));
    }
    let mut bbox = match pin.orientation {
        PinOrientation::Up | PinOrientation::Down => {
            let up = pin.orientation == PinOrientation::Up;
            let mut c1 = V2::new(bbox.left(), bbox.top());
            let mut c2 = V2::new(bbox.right(), bbox.bottom());
            let angle = if up { ANGLE_90 } else { -ANGLE_90 };
            rotate_point_around(&mut c1, V2::ZERO, angle);
            rotate_point_around(&mut c2, V2::ZERO, angle);
            if !up {
                c1.x = -c1.x;
                c2.x = -c2.x;
            }
            Box2I::by_corners(c1, c2)
        }
        PinOrientation::Left => bbox.with_offset(V2::new(-bbox.centre().x * 2, 0)),
        PinOrientation::Right => bbox,
    };
    bbox.offset(pin.position);
    if !matches!(pin.kind, PinType::Nc | PinType::Nic) {
        let r = target_pin_radius();
        bbox.merge(&Box2I::by_center(pin.position, V2::new(r * 2, r * 2).to_v2l()));
    }
    bbox.normalize();
    bbox.inflate_by(1);
    bbox
}

impl Painter<'_> {
    fn lib_text_bounding_box(&self, text: &EdaText) -> Box2I {
        self.text_bounding_box(&text_item(text, &text.text))
    }

    fn symbol_body_box(&self, symbol: &Symbol, lib: &LibSymbol, include_pins: bool) -> Box2I {
        let unit = self.sheet.unit_selection(symbol);
        let mut bbox = Box2I::default();
        for item in &lib.items {
            let (item_unit, body) = (item.unit(), item.body_style());
            if item_unit > 0 && unit > 0 && unit != item_unit {
                continue;
            }
            if body > 0 && symbol.body_style > 0 && symbol.body_style != body {
                continue;
            }
            match item {
                LibItem::Pin(pin) => {
                    if pin.visible {
                        if include_pins {
                            bbox.merge(&lib_pin_bounding_box(self, pin));
                        } else {
                            bbox.merge_point(pin_root(pin));
                        }
                    }
                }
                LibItem::Shape(shape) if !shape.private => {
                    bbox.merge(&shape_bounding_box(shape));
                }
                LibItem::Text(text) if !text.private => {
                    bbox.merge(&self.lib_text_bounding_box(&text.text));
                }
                LibItem::TextBox(text_box) if !text_box.private => {
                    let shape = Shape { start: text_box.start, end: text_box.end, stroke: text_box.stroke, ..Shape::new(ShapeKind::Rectangle, text_box.uuid) };
                    bbox.merge(&shape_bounding_box(&shape));
                }
                _ => {}
            }
        }
        let origin = transform_coordinate(&symbol.transform, bbox.origin());
        let end = transform_coordinate(&symbol.transform, bbox.end());
        let mut out = Box2I::default();
        out.set_origin(origin);
        out.set_end(end);
        out.normalize();
        out.offset(symbol.position);
        out
    }

    fn place_symbol_items(&self, symbol: &Symbol, lib: &LibSymbol, unit: i32) -> (Vec<Placed>, PinParent) {
        let (rotations, mirror_x, mirror_y) = orient_mirror(symbol.transform.orientation());
        let links = symbol_pin_links(symbol, lib);
        let owner = Owner::Symbol(symbol, Some(lib));
        let mut placed = Vec::with_capacity(lib.items.len());
        let mut max_name_half_height = 0;
        for (k, item) in lib.items.iter().enumerate() {
            let mut entry = match item {
                LibItem::Shape(shape) => Placed::Shape(shape.clone()),
                LibItem::Text(text) => Placed::Text(text.clone()),
                LibItem::TextBox(text_box) => Placed::TextBox(text_box.clone()),
                LibItem::Pin(pin) => {
                    let in_unit = !(unit != 0 && pin.unit != 0 && pin.unit != unit)
                        && !(symbol.body_style != 0 && pin.body_style != 0 && pin.body_style != symbol.body_style);
                    let mut placed_pin = PlacedPin {
                        pin: pin.clone(),
                        uuid: symbol.uuid,
                        kind: pin.kind,
                        shape: pin.shape,
                        dangling: true,
                        flip_stacked: false,
                    };
                    if in_unit {
                        placed_pin.flip_stacked = stacked_text_side_flipped(pin.orientation, &symbol.transform);
                        if let Some(&i) = links.get(&k) {
                            let symbol_pin = &symbol.pins[i];
                            placed_pin.uuid = symbol_pin.uuid;
                            let alt = (!symbol_pin.alt.is_empty()).then(|| pin.alternates.get(&symbol_pin.alt)).flatten();
                            let shown_name = if symbol_pin.alt.is_empty() { pin.name.clone() } else { symbol_pin.alt.clone() };
                            placed_pin.pin.name = self.sheet.expand(&shown_name, owner, 0);
                            if let Some(alt) = alt {
                                placed_pin.kind = alt.kind;
                                placed_pin.shape = alt.shape;
                            }
                        }
                        placed_pin.dangling = self.dangling.is_pin_dangling(symbol.uuid, k);
                    }
                    Placed::Pin(placed_pin)
                }
            };
            for _ in 0..rotations {
                match &mut entry {
                    Placed::Shape(s) => rotate_shape_ccw(s, V2::ZERO),
                    Placed::Text(t) => rotate_text_ccw(&mut t.text),
                    Placed::TextBox(t) => rotate_text_box_ccw(t),
                    Placed::Pin(p) => rotate_pin_ccw(&mut p.pin),
                }
            }
            for (enabled, left_right) in [(mirror_x, false), (mirror_y, true)] {
                if !enabled {
                    continue;
                }
                match &mut entry {
                    Placed::Shape(s) => mirror_shape(s, left_right),
                    Placed::Text(t) => mirror_text(&mut t.text, left_right),
                    Placed::TextBox(t) => mirror_text_box(t, left_right),
                    Placed::Pin(p) => mirror_pin(&mut p.pin, left_right),
                }
            }
            let offset = symbol.position;
            match &mut entry {
                Placed::Shape(s) => move_shape(s, offset),
                Placed::Text(t) => {
                    t.text.pos = t.text.pos + offset;
                    if t.text.text.contains("${") {
                        t.text.text = self.sheet.expand(&t.text.text, owner, 0);
                    }
                }
                Placed::TextBox(t) => {
                    t.start = t.start + offset;
                    t.end = t.end + offset;
                    t.text.pos = t.text.pos + offset;
                    if t.text.text.contains("${") {
                        t.text.text = self.sheet.expand(&t.text.text, owner, 0);
                    }
                }
                Placed::Pin(p) => {
                    p.pin.position = p.pin.position + offset;
                    if !p.pin.name.is_empty() {
                        max_name_half_height = max_name_half_height.max(p.pin.name_text_size / 2);
                    }
                }
            }
            placed.push(entry);
        }
        let parent = PinParent {
            show_pin_names: lib.show_pin_names,
            show_pin_numbers: lib.show_pin_numbers,
            pin_name_offset: lib.pin_name_offset,
            local_power: lib.power == PowerKind::Local,
            max_name_half_height,
        };
        (placed, parent)
    }

    pub fn draw_symbol(&self, out: &mut Vec<Prim>, item: usize, symbol: &Symbol, layers: &[i32]) {
        let cached = self.sheet.screen.lib_symbols.get(&symbol.sch_symbol_library_name());
        let dummy;
        let lib = match cached {
            Some(lib) => lib,
            None => {
                dummy = dummy_symbol();
                &dummy
            }
        };
        let dnp = symbol.dnp;
        let mark_exclusion = self.settings.mark_sim_exclusions && symbol.excluded_from_sim;
        let unit = self.sheet.unit_selection(symbol);
        let mut placed: Option<(Vec<Placed>, PinParent)> = None;
        for &layer in layers {
            let shadows = layer == LAYER_SELECTION_SHADOWS;
            if self.settings.is_printing && shadows {
                continue;
            }
            if !shadows || self.settings.draw_selected_children {
                for (k, field) in symbol.fields.iter().enumerate() {
                    let start = out.len();
                    self.draw_field(out, item, field, FieldOwner::Symbol(symbol, cached), layer, dnp);
                    if self.settings.tag_parts {
                        tag_part(out, start, lib.items.len() + k);
                    } else if self.settings.tag_pins {
                        tag_part(out, start, FIELD_PART_BASE as usize + k);
                    }
                }
            }
            if is_fields_layer(layer) {
                continue;
            }
            let (items, parent) = placed.get_or_insert_with(|| self.place_symbol_items(symbol, lib, unit));
            for kind in 0..4 {
                for (k, entry) in items.iter().enumerate() {
                    let rank = match entry {
                        Placed::Shape(_) => 0,
                        Placed::Text(_) => 1,
                        Placed::TextBox(_) => 2,
                        Placed::Pin(_) => 3,
                    };
                    if rank != kind || !entry.view_layers().contains(&layer) {
                        continue;
                    }
                    let (item_unit, body) = entry.unit_and_body_style();
                    if unit != 0 && item_unit != 0 && unit != item_unit {
                        continue;
                    }
                    if symbol.body_style != 0 && body != 0 && symbol.body_style != body {
                        continue;
                    }
                    let start = out.len();
                    match entry {
                        Placed::Shape(shape) => self.draw_shape(out, item, shape, symbol.uuid, LAYER_DEVICE, layer, dnp),
                        Placed::Text(text) => {
                            let t = TextDraw {
                                kind: TextKind::Text { symbol_child: true, private: text.private },
                                text: &text.text,
                                shown: self.sheet.text_shown(&text.text.text, Owner::Symbol(symbol, cached)),
                                uuid: symbol.uuid,
                                dimmed: dnp,
                                offset: V2::ZERO,
                            };
                            self.draw_sch_text(out, item, layer, &t);
                        }
                        Placed::TextBox(text_box) => self.draw_text_box(out, item, text_box, Owner::Symbol(symbol, cached), LAYER_DEVICE, layer, dnp, false),
                        Placed::Pin(pin) => self.draw_pin(out, item, pin, parent, layer, dnp),
                    }
                    if self.settings.tag_parts {
                        tag_part(out, start, k);
                    } else if self.settings.tag_pins
                        && let Placed::Pin(pin) = entry
                        && let Some(index) = symbol.pins.iter().position(|instance| instance.uuid == pin.uuid)
                    {
                        tag_part(out, start, index);
                    }
                }
            }
            if layer == LAYER_DEVICE && (dnp || mark_exclusion) {
                self.draw_symbol_marks(out, item, symbol, lib, dnp, mark_exclusion);
            }
        }
    }

    fn draw_symbol_marks(&self, out: &mut Vec<Prim>, item: usize, symbol: &Symbol, lib: &LibSymbol, dnp: bool, mark_exclusion: bool) {
        if dnp {
            let color = self.settings.layer_color(LAYER_DNP_MARKER);
            let mut bbox = self.symbol_body_box(symbol, lib, false);
            let pins = self.symbol_body_box(symbol, lib, true);
            let mut margins = V2D::new(
                f64::from((bbox.x() - pins.x()).max(pins.end().x - bbox.end().x)),
                f64::from((bbox.y() - pins.y()).max(pins.end().y - bbox.end().y)),
            );
            let stroke_width = f64::from(3 * mils_to_iu(DEFAULT_LINE_WIDTH_MILS));
            margins.x = (margins.x * 0.6).max(margins.y * 0.3);
            margins.y = (margins.y * 0.6).max(margins.x * 0.3);
            bbox.inflate(margins.x.round() as i32, margins.y.round() as i32);
            let mut pt1 = V2D::from(bbox.origin());
            let mut pt2 = V2D::from(bbox.end());
            let mut gal = self.gal(out, LAYER_DEVICE, item);
            gal.is_stroke = true;
            gal.is_fill = true;
            gal.stroke_color = color.clone();
            gal.fill_color = color;
            gal.draw_segment(pt1, pt2, stroke_width);
            std::mem::swap(&mut pt1.x, &mut pt2.x);
            gal.draw_segment(pt1, pt2, stroke_width);
        }
        if mark_exclusion {
            let color = self.settings.layer_color(LAYER_EXCLUDED_FROM_SIM);
            let mut bbox = self.symbol_body_box(symbol, lib, false);
            let stroke_width = f64::from(mils_to_iu(EXCLUDE_FROM_SIMULATION_LINE_WIDTH_MILS));
            bbox.inflate_by((stroke_width * 0.5).round() as i32);
            let mut gal = self.gal(out, LAYER_DEVICE, item);
            gal.is_stroke = true;
            gal.is_fill = true;
            gal.stroke_color = color.clone();
            gal.fill_color = color.clone();
            let (x0, y0) = (f64::from(bbox.x()), f64::from(bbox.y()));
            let (x1, y1) = (f64::from(bbox.end().x), f64::from(bbox.end().y));
            gal.draw_segment(V2D::new(x0, y0), V2D::new(x1, y0), stroke_width);
            gal.draw_segment(V2D::new(x1, y0), V2D::new(x1, y1), stroke_width);
            gal.draw_segment(V2D::new(x1, y1), V2D::new(x0, y1), stroke_width);
            gal.draw_segment(V2D::new(x0, y1), V2D::new(x0, y0), stroke_width);
            let offset = 2.0 * stroke_width;
            let center = V2D::new(x1, y1) + V2D::new(offset + stroke_width, -offset);
            let left = center + V2D::new(-offset, 0.0);
            let right = center + V2D::new(offset, 0.0);
            let top = center + V2D::new(0.0, offset);
            let bottom = center + V2D::new(0.0, -offset);
            gal.fill_color = color.with_alpha(0.1);
            gal.draw_circle(center, offset);
            gal.fill_color = color;
            gal.draw_curve(left, top, bottom, right, 1.0);
        }
    }
}
