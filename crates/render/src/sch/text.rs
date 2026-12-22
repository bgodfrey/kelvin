// Port of KiCad 10.0.8 eeschema/sch_painter.cpp: draw( SCH_TEXT ), draw( SCH_FIELD ), the label draws, strokeText and
// boxText, with the text geometry of eeschema/sch_text.cpp, eeschema/sch_label.cpp, eeschema/sch_sheet_pin.cpp and
// eeschema/sch_field.cpp (GetSchematicTextOffset, CreateGraphicShape, GetBoundingBox).

use kelvin_engine::font::{self, Angle, Font, Metrics, TextAttributes, TextItem};
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::geom::eda_angle::EdaAngle;
use kelvin_engine::geom::trigo::{get_rotated, rotate_point_around};
use kelvin_engine::geom::{V2, V2D};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::bounding_box::spin_rotate;
use kelvin_engine::sch::common::{EdaText, HAlign, VAlign};
use kelvin_engine::sch::field::{Field, FieldId};
use kelvin_engine::sch::format::mils_to_iu;
use kelvin_engine::sch::label::{spin_style, Label, LabelKind, LabelShape, SpinStyle};
use kelvin_engine::sch::sheet::{Sheet, SheetPin};
use kelvin_engine::sch::text::Text;
use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::settings::layer_ids::*;

use super::context::{LabelVars, Owner};
use super::dangling::transform_coordinate;
use super::gal::{Gal, Prim};
use super::inputs::ItemState;
use super::painter::{color4d, ColorKey, Painter};
use super::settings::DANGLING_SYMBOL_SIZE;

pub fn text_item(text: &EdaText, shown: String) -> TextItem {
    TextItem {
        shown_text: shown,
        draw_pos: text.pos,
        attributes: TextAttributes {
            font_name: text.font.clone(),
            halign: match text.h_align {
                HAlign::Left => font::HAlign::Left,
                HAlign::Center => font::HAlign::Center,
                HAlign::Right => font::HAlign::Right,
            },
            valign: match text.v_align {
                VAlign::Top => font::VAlign::Top,
                VAlign::Center => font::VAlign::Center,
                VAlign::Bottom => font::VAlign::Bottom,
            },
            angle: Angle::from_degrees(text.angle),
            line_spacing: text.line_spacing,
            stroke_width: text.thickness,
            italic: text.italic,
            bold: text.bold,
            underlined: false,
            mirrored: text.mirrored,
            multiline: text.multiline,
            size: text.size,
            keep_upright: false,
        },
    }
}

pub fn geom_box(b: font::Box2I) -> Box2I {
    Box2I::by_corners(b.pos, V2::new(b.right(), b.bottom()))
}

pub fn text_box(item: &TextItem) -> Box2I {
    geom_box(item.text_box(-1, &Metrics::DEFAULT))
}

pub fn stroke_text(gal: &mut Gal, face: &Font, text: &str, position: V2, attrs: &TextAttributes) {
    let glyphs = face.draw(text, position, V2::ZERO, attrs, &Metrics::DEFAULT);
    gal.line_width = f64::from(attrs.stroke_width);
    gal.draw_glyphs(&glyphs);
}

fn box_text(gal: &mut Gal, face: &Font, text: &str, position: V2, attrs: &TextAttributes) {
    let extents = face.string_boundary_limits(text, attrs.size, attrs.stroke_width, attrs.bold, attrs.italic, &Metrics::DEFAULT);
    let mut bbox = Box2I::from_size(position, V2::new(extents.x, attrs.size.y));
    match attrs.halign {
        font::HAlign::Left => {}
        font::HAlign::Center => bbox.set_x(bbox.x() - (bbox.width() / 2) as i32),
        font::HAlign::Right => bbox.set_x(bbox.x() - bbox.width() as i32),
    }
    match attrs.valign {
        font::VAlign::Top => {}
        font::VAlign::Center => bbox.set_y(bbox.y() - (bbox.height() / 2) as i32),
        font::VAlign::Bottom => bbox.set_y(bbox.y() - bbox.height() as i32),
    }
    bbox.normalize();
    let mut bbox = bbox.bounding_box_rotated(position, EdaAngle::degrees(attrs.angle.degrees));
    bbox.inflate(attrs.stroke_width / 2, attrs.stroke_width * 2);
    gal.is_fill = true;
    gal.is_stroke = false;
    gal.draw_rectangle(V2D::from(bbox.origin()), V2D::from(bbox.end()));
}

#[derive(Clone, Copy, PartialEq)]
pub enum TextKind {
    Text { symbol_child: bool, private: bool },
    Label(LabelKind),
    SheetPin,
}

pub struct TextDraw<'t> {
    pub kind: TextKind,
    pub text: &'t EdaText,
    pub shown: String,
    pub uuid: Kiid,
    pub dimmed: bool,
    pub offset: V2,
}

fn hier_template(shape: LabelShape, spin: SpinStyle) -> &'static [i32] {
    const IN: [&[i32]; 4] = [&[0, 0, -1, -1, -2, -1, -2, 1, -1, 1, 0, 0], &[0, 0, 1, -1, 1, -2, -1, -2, -1, -1, 0, 0], &[0, 0, 1, 1, 2, 1, 2, -1, 1, -1, 0, 0], &[0, 0, 1, 1, 1, 2, -1, 2, -1, 1, 0, 0]];
    const OUT: [&[i32]; 4] = [&[-2, 0, -1, 1, 0, 1, 0, -1, -1, -1, -2, 0], &[0, -2, 1, -1, 1, 0, -1, 0, -1, -1, 0, -2], &[2, 0, 1, -1, 0, -1, 0, 1, 1, 1, 2, 0], &[0, 2, 1, 1, 1, 0, -1, 0, -1, 1, 0, 2]];
    const BIDI: [&[i32]; 4] = [&[0, 0, -1, -1, -2, 0, -1, 1, 0, 0], &[0, 0, -1, -1, 0, -2, 1, -1, 0, 0], &[0, 0, 1, -1, 2, 0, 1, 1, 0, 0], &[0, 0, -1, 1, 0, 2, 1, 1, 0, 0]];
    const UNSPC: [&[i32]; 4] = [&[0, -1, -2, -1, -2, 1, 0, 1, 0, -1], &[1, 0, 1, -2, -1, -2, -1, 0, 1, 0], &[0, -1, 2, -1, 2, 1, 0, 1, 0, -1], &[1, 0, 1, 2, -1, 2, -1, 0, 1, 0]];
    let spin = match spin {
        SpinStyle::Left => 0,
        SpinStyle::Up => 1,
        SpinStyle::Right => 2,
        SpinStyle::Bottom => 3,
    };
    match shape {
        LabelShape::Input => IN[spin],
        LabelShape::Output => OUT[spin],
        LabelShape::Bidi | LabelShape::TriState => BIDI[spin],
        _ => UNSPC[spin],
    }
}

fn hier_shape(text: &EdaText, shape: LabelShape) -> Vec<V2> {
    let half = text.size.y / 2;
    hier_template(shape, spin_style(text)).chunks(2).map(|c| V2::new(half * c[0] + text.pos.x, half * c[1] + text.pos.y)).collect()
}

impl Painter<'_> {
    fn text_offset(&self, text: &EdaText) -> i32 {
        (self.settings.text_offset_ratio * f64::from(text.size.y)).round() as i32
    }

    fn label_box_expansion(&self, text: &EdaText) -> i32 {
        (self.settings.label_size_ratio * f64::from(text.size.y)).round() as i32
    }

    fn text_pen_width(text: &EdaText) -> i32 {
        text_item(text, String::new()).effective_pen_width(0)
    }

    fn schematic_text_offset(&self, kind: TextKind, text: &EdaText, shape: LabelShape) -> V2 {
        match kind {
            TextKind::Text { .. } => V2::new(0, -2500),
            TextKind::Label(LabelKind::Global) => {
                let mut horiz = self.label_box_expansion(text);
                let vert = (f64::from(text.size.y) * 0.0715) as i32;
                if matches!(shape, LabelShape::Input | LabelShape::Bidi | LabelShape::TriState) {
                    horiz += text.size.y * 3 / 4;
                }
                match spin_style(text) {
                    SpinStyle::Left => V2::new(-horiz, vert),
                    SpinStyle::Up => V2::new(vert, -horiz),
                    SpinStyle::Right => V2::new(horiz, vert),
                    SpinStyle::Bottom => V2::new(vert, horiz),
                }
            }
            TextKind::Label(LabelKind::Hierarchical) | TextKind::SheetPin => {
                let dist = self.text_offset(text) + text.size.x;
                match spin_style(text) {
                    SpinStyle::Left => V2::new(-dist, 0),
                    SpinStyle::Up => V2::new(0, -dist),
                    SpinStyle::Right => V2::new(dist, 0),
                    SpinStyle::Bottom => V2::new(0, dist),
                }
            }
            TextKind::Label(LabelKind::Local | LabelKind::Directive) => {
                let dist = self.text_offset(text) + Self::text_pen_width(text);
                match spin_style(text) {
                    SpinStyle::Up | SpinStyle::Bottom => V2::new(-dist, 0),
                    SpinStyle::Left | SpinStyle::Right => V2::new(0, -dist),
                }
            }
        }
    }

    pub fn draw_sch_text(&self, out: &mut Vec<Prim>, item: usize, view_layer: i32, t: &TextDraw) {
        if let TextKind::Text { private: true, .. } = t.kind {
            return;
        }
        let state = self.state(t.uuid);
        let shadows = view_layer == LAYER_SELECTION_SHADOWS;
        if (self.settings.is_printing && shadows) || (shadows && !(state.brightened || state.selected)) {
            return;
        }
        let (layer, key) = match t.kind {
            TextKind::Text { symbol_child, .. } => {
                (if symbol_child { LAYER_DEVICE } else { LAYER_NOTES }, ColorKey::Text { text: color4d(t.text.color), symbol_child })
            }
            TextKind::SheetPin => (LAYER_SHEETLABEL, self.label_key(t)),
            TextKind::Label(kind) => (
                match kind {
                    LabelKind::Hierarchical => LAYER_HIERLABEL,
                    LabelKind::Global => LAYER_GLOBLABEL,
                    LabelKind::Directive => LAYER_NETCLASS_REFS,
                    LabelKind::Local => LAYER_LOCLABEL,
                },
                self.label_key(t),
            ),
        };
        let mut color = self.render_color(&key, layer, state, shadows, t.dimmed, false);
        if self.conn.on_bus.contains(&t.uuid) {
            color = self.render_color(&key, LAYER_BUS, state, shadows, t.dimmed, false);
        }
        if !t.text.visible {
            return;
        }
        if !shadows && color.a <= 0.0 {
            return;
        }
        let face = self.font(t.text);
        let mut item_text = text_item(t.text, t.shown.clone());
        item_text.attributes.stroke_width = item_text.effective_pen_width(self.settings.default_pen_width);
        let mut attrs = item_text.attributes.clone();
        let mut gal = self.gal(out, view_layer, item);
        gal.stroke_color = color.clone();
        gal.fill_color = color;
        let symbol_child = matches!(t.kind, TextKind::Text { symbol_child: true, .. });
        if shadows && face.is_outline() {
            let mut bbox = self.text_bounding_box(&item_text);
            if let TextKind::Text { .. } = t.kind {
                bbox.offset(self.offset_to_match_field(&item_text, &face));
            }
            bbox.inflate(attrs.stroke_width / 2, attrs.stroke_width * 2);
            gal.is_fill = true;
            gal.is_stroke = false;
            gal.draw_rectangle(V2D::from(bbox.origin()), V2D::from(bbox.end()));
        } else if symbol_child {
            let bbox = self.text_bounding_box(&item_text);
            let mut pos = V2D::from(bbox.centre());
            let mut shadow_offset = 0.0;
            if shadows {
                let shadow_width = self.shadow_width(!state.selected);
                attrs.stroke_width += shadow_width as i32;
                shadow_offset = shadow_width / 2.0 * 1.2;
            }
            let (left, right, top, bottom) = (f64::from(bbox.left()), f64::from(bbox.right()), f64::from(bbox.top()), f64::from(bbox.bottom()));
            if attrs.angle.degrees == 90.0 {
                pos.y = match attrs.halign {
                    font::HAlign::Left => bottom + shadow_offset,
                    font::HAlign::Center => (top + bottom) / 2.0,
                    font::HAlign::Right => top - shadow_offset,
                };
            } else {
                pos.x = match attrs.halign {
                    font::HAlign::Left => left - shadow_offset,
                    font::HAlign::Center => (left + right) / 2.0,
                    font::HAlign::Right => right + shadow_offset,
                };
            }
            attrs.valign = font::VAlign::Center;
            if !shadows {
                self.halo_stroke(&mut gal, &face, &t.shown, pos.round(), &attrs);
            }
            stroke_text(&mut gal, &face, &t.shown, pos.round(), &attrs);
        } else {
            let mut offset = t.offset;
            if shadows {
                let shadow = self.shadow_width(!state.selected);
                attrs.stroke_width += shadow.round() as i32;
                attrs.underlined = false;
                let fudge = (shadow / 1.52).round() as i32;
                let angle = attrs.angle.degrees;
                match (attrs.halign, angle) {
                    (font::HAlign::Left, 0.0) => offset.x -= fudge,
                    (font::HAlign::Right, 90.0) => offset.y -= fudge,
                    (font::HAlign::Right, 0.0) => offset.x += fudge,
                    (font::HAlign::Left, 90.0) => offset.y += fudge,
                    _ => {}
                }
            } else if let TextKind::Text { .. } = t.kind {
                offset = offset + self.offset_to_match_field(&item_text, &face);
            }
            if !shadows && matches!(t.kind, TextKind::Text { .. }) {
                self.halo_stroke(&mut gal, &face, &t.shown, t.text.pos + offset, &attrs);
            }
            stroke_text(&mut gal, &face, &t.shown, t.text.pos + offset, &attrs);
        }
    }

    fn halo_stroke(&self, gal: &mut Gal, face: &Font, shown: &str, pos: V2, attrs: &TextAttributes) {
        if self.settings.is_printing {
            return;
        }
        let extra = (4.0 * self.settings.world_per_pixel.min(self.settings.halo_limit)).round() as i32;
        let extra = if extra > 0 { extra } else { (attrs.stroke_width / 2).max(1) };
        let keep = (gal.stroke_color.clone(), gal.fill_color.clone());
        gal.stroke_color = self.settings.background();
        gal.fill_color = gal.stroke_color.clone();
        gal.behind = true;
        let mut wide = attrs.clone();
        wide.stroke_width += extra;
        stroke_text(gal, face, shown, pos, &wide);
        gal.behind = false;
        gal.stroke_color = keep.0;
        gal.fill_color = keep.1;
    }

    pub fn label_vars(&self, label: &Label) -> LabelVars<'_> {
        LabelVars { net: self.conn.label_nets.get(&label.uuid), intersheet_refs: self.conn.intersheet_refs.get(&label.uuid).map(String::as_str) }
    }

    fn label_key(&self, t: &TextDraw) -> ColorKey {
        ColorKey::Label { text: color4d(t.text.color), net: self.conn.net(t.uuid).color.clone() }
    }

    pub fn text_bounding_box(&self, item: &TextItem) -> Box2I {
        let mut bbox = text_box(item);
        if item.attributes.angle.degrees != 0.0 {
            let angle = EdaAngle::degrees(item.attributes.angle.degrees);
            let (mut pos, mut end) = (bbox.origin(), bbox.end());
            rotate_point_around(&mut pos, item.draw_pos, angle);
            rotate_point_around(&mut end, item.draw_pos, angle);
            bbox = Box2I::by_corners(pos, end);
        }
        bbox.normalize();
        bbox
    }

    fn offset_to_match_field(&self, item: &TextItem, face: &Font) -> V2 {
        if !face.is_outline() {
            return V2::ZERO;
        }
        let first_line = geom_box(item.text_box(0, &Metrics::DEFAULT));
        let size_diff = first_line.height() as i32 - item.attributes.size.y;
        let adjust = (f64::from(size_diff) * 0.4).round() as i32;
        get_rotated(V2::new(0, -adjust), EdaAngle::degrees(item.attributes.angle.degrees))
    }

    pub fn draw_text(&self, out: &mut Vec<Prim>, item: usize, text: &Text, layer: i32) {
        let t = TextDraw {
            kind: TextKind::Text { symbol_child: false, private: text.private },
            text: &text.text,
            shown: self.sheet.text_shown(&text.text.text, Owner::Page),
            uuid: text.uuid,
            dimmed: false,
            offset: V2::new(0, -2500),
        };
        self.draw_sch_text(out, item, layer, &t);
    }

    pub fn label_field_layer(label: &Label, field: &Field) -> i32 {
        let netclass = matches!(field.canonical_name(kelvin_engine::sch::field::FieldParent::Label).as_str(), "Netclass" | "Component Class");
        if label.kind == LabelKind::Local && netclass {
            LAYER_NETCLASS_REFS
        } else {
            field_default_layer(field.id)
        }
    }

    pub fn draw_label(&self, out: &mut Vec<Prim>, item: usize, label: &Label, layer: i32) {
        if label.kind == LabelKind::Directive && !self.settings.show_directive_labels && !self.state(label.uuid).selected {
            return;
        }
        let shadows = layer == LAYER_SELECTION_SHADOWS;
        if self.settings.is_printing && shadows {
            return;
        }
        if !shadows || self.settings.draw_selected_children {
            for field in &label.fields {
                self.draw_field(out, item, field, FieldOwner::Label(label), layer, false);
            }
        }
        if is_fields_layer(layer) {
            return;
        }
        let state = self.state(label.uuid);
        if shadows && !(state.brightened || state.selected) {
            return;
        }
        let shape_layer = match label.kind {
            LabelKind::Global => LAYER_GLOBLABEL,
            LabelKind::Directive => LAYER_NETCLASS_REFS,
            LabelKind::Local | LabelKind::Hierarchical => LAYER_HIERLABEL,
        };
        let key = ColorKey::Label { text: color4d(label.text.color), net: self.conn.net(label.uuid).color.clone() };
        let color = self.render_color(&key, shape_layer, state, shadows, false, true);
        if layer == LAYER_DANGLING {
            if self.dangling.is_label_dangling(label.uuid) {
                let width = mils_to_iu(f64::from(DANGLING_SYMBOL_SIZE / 2));
                self.draw_dangling_indicator(out, item, layer, label.text.pos, &color, width, true, shadows, state.brightened);
            }
            return;
        }
        let transparent = !shadows && color.a <= 0.0;
        let line_width = self.line_width(self.effective_pen_width(self.label_pen_width(label), false), state, shadows);
        match label.kind {
            LabelKind::Global if !transparent => {
                let points: Vec<V2D> = self.global_label_shape(label).into_iter().map(V2D::from).collect();
                let mut gal = self.gal(out, layer, item);
                gal.is_stroke = true;
                gal.line_width = line_width;
                gal.stroke_color = color.clone();
                if shadows {
                    gal.is_fill = self.settings.selection_fill_shapes;
                    gal.fill_color = color;
                    gal.draw_polygon(&points);
                } else {
                    gal.is_fill = false;
                    gal.draw_polyline(&points);
                }
            }
            LabelKind::Hierarchical if !transparent => {
                let points: Vec<V2D> = hier_shape(&label.text, label.shape).into_iter().map(V2D::from).collect();
                let mut gal = self.gal(out, layer, item);
                gal.is_fill = true;
                gal.fill_color = self.settings.layer_color(LAYER_SCHEMATIC_BACKGROUND);
                gal.is_stroke = true;
                gal.line_width = line_width;
                gal.stroke_color = color;
                gal.draw_polyline(&points);
            }
            LabelKind::Directive => {
                if transparent {
                    return;
                }
                let points: Vec<V2D> = self.directive_shape(label).into_iter().map(V2D::from).collect();
                let mut gal = self.gal(out, layer, item);
                gal.is_fill = false;
                gal.fill_color = color.clone();
                gal.is_stroke = true;
                gal.line_width = line_width;
                gal.stroke_color = color;
                match label.shape {
                    LabelShape::Dot | LabelShape::Round => {
                        gal.draw_line(points[0], points[1]);
                        gal.is_fill = label.shape == LabelShape::Dot;
                        gal.draw_circle(points[2], (points[2] - points[1]).euclidean_norm());
                    }
                    _ => gal.draw_polyline(&points),
                }
                return;
            }
            _ => {}
        }
        let kind = TextKind::Label(label.kind);
        let t = TextDraw {
            kind,
            text: &label.text,
            shown: self.sheet.text_shown(&label.text.text, Owner::Label(label, self.label_vars(label))),
            uuid: label.uuid,
            dimmed: false,
            offset: self.schematic_text_offset(kind, &label.text, label.shape),
        };
        self.draw_sch_text(out, item, layer, &t);
    }

    fn label_pen_width(&self, label: &Label) -> i32 {
        if label.kind == LabelKind::Directive {
            text_item(&label.text, String::new()).effective_pen_width(self.schematic.default_line_width)
        } else {
            Self::text_pen_width(&label.text)
        }
    }

    fn global_label_shape(&self, label: &Label) -> Vec<V2> {
        let margin = self.label_box_expansion(&label.text);
        let half_size = label.text.size.y / 2 + margin;
        let line_width = Self::text_pen_width(&label.text);
        let shown = self.sheet.text_shown(&label.text.text, Owner::Label(label, self.label_vars(label)));
        let symb_len = text_box(&text_item(&label.text, shown)).width() as i32 + 2 * margin;
        let x = symb_len + line_width + 3;
        let y = half_size + line_width + 3;
        let mut points = vec![V2::new(0, 0), V2::new(0, -y), V2::new(-x, -y), V2::new(-x, 0), V2::new(-x, y), V2::new(0, y)];
        let mut x_offset = 0;
        match label.shape {
            LabelShape::Input => {
                x_offset = -half_size;
                points[0].x += half_size;
            }
            LabelShape::Output => points[3].x -= half_size,
            LabelShape::Bidi | LabelShape::TriState => {
                x_offset = -half_size;
                points[0].x += half_size;
                points[3].x -= half_size;
            }
            _ => {}
        }
        let spin = spin_style(&label.text);
        for point in &mut points {
            point.x += x_offset;
            *point = spin_rotate(*point, spin) + label.text.pos;
        }
        points.push(points[0]);
        points
    }

    fn directive_shape(&self, label: &Label) -> Vec<V2> {
        let symbol = mils_to_iu(20.0);
        let pin = label.pin_length;
        let points: Vec<V2> = match label.shape {
            LabelShape::Dot | LabelShape::Round => {
                let size = if label.shape == LabelShape::Dot { (f64::from(symbol) * 0.7).round() as i32 } else { symbol };
                vec![V2::new(0, 0), V2::new(0, pin - size), V2::new(0, pin), V2::new(-symbol, pin), V2::new(0, pin), V2::new(symbol, pin + size)]
            }
            LabelShape::Diamond => vec![
                V2::new(0, 0),
                V2::new(0, pin - symbol),
                V2::new(-2 * symbol, pin),
                V2::new(0, pin + symbol),
                V2::new(2 * symbol, pin),
                V2::new(0, pin - symbol),
                V2::new(0, 0),
            ],
            LabelShape::Rectangle => {
                let size = (f64::from(symbol) * 0.8).round() as i32;
                vec![
                    V2::new(0, 0),
                    V2::new(0, pin - size),
                    V2::new(-2 * size, pin - size),
                    V2::new(-2 * size, pin + size),
                    V2::new(2 * size, pin + size),
                    V2::new(2 * size, pin - size),
                    V2::new(0, pin - size),
                    V2::new(0, 0),
                ]
            }
            _ => Vec::new(),
        };
        let spin = spin_style(&label.text);
        points.into_iter().map(|p| spin_rotate(p, spin) + label.text.pos).collect()
    }

    pub fn draw_sheet_pin(&self, out: &mut Vec<Prim>, item: usize, pin: &SheetPin, layer: i32, dimmed: bool) {
        let shadows = layer == LAYER_SELECTION_SHADOWS;
        if self.settings.is_printing && shadows {
            return;
        }
        if is_fields_layer(layer) {
            return;
        }
        let state = self.state(pin.uuid);
        if shadows && !(state.brightened || state.selected) {
            return;
        }
        let key = ColorKey::Label { text: color4d(pin.text.color), net: self.conn.net(pin.uuid).color.clone() };
        let color = self.render_color(&key, LAYER_HIERLABEL, state, shadows, dimmed, true);
        if layer == LAYER_DANGLING {
            if self.dangling.is_label_dangling(pin.uuid) {
                let width = mils_to_iu(f64::from(DANGLING_SYMBOL_SIZE / 2));
                self.draw_dangling_indicator(out, item, layer, pin.text.pos, &color, width, true, shadows, state.brightened);
            }
            return;
        }
        if shadows || color.a > 0.0 {
            let shape = match pin.shape {
                LabelShape::Input => LabelShape::Output,
                LabelShape::Output => LabelShape::Input,
                other => other,
            };
            let points: Vec<V2D> = hier_shape(&pin.text, shape).into_iter().map(V2D::from).collect();
            let pen = self.effective_pen_width(Self::text_pen_width(&pin.text), false);
            let mut gal = self.gal(out, layer, item);
            gal.is_fill = true;
            gal.fill_color = self.settings.layer_color(LAYER_SCHEMATIC_BACKGROUND);
            gal.is_stroke = true;
            gal.line_width = self.line_width(pen, state, shadows);
            gal.stroke_color = color;
            gal.draw_polyline(&points);
        }
        let t = TextDraw {
            kind: TextKind::SheetPin,
            text: &pin.text,
            shown: self.sheet.text_shown(&pin.text.text, Owner::Page),
            uuid: pin.uuid,
            dimmed,
            offset: self.schematic_text_offset(TextKind::SheetPin, &pin.text, pin.shape),
        };
        self.draw_sch_text(out, item, layer, &t);
    }

    pub fn draw_field(&self, out: &mut Vec<Prim>, item: usize, field: &Field, owner: FieldOwner, layer: i32, dimmed: bool) {
        let shadows = layer == LAYER_SELECTION_SHADOWS;
        if self.settings.is_printing && shadows {
            return;
        }
        let mut state = owner.state(self);
        if let Some(own) = self.conn.field_states.get(&(owner.uuid(), field.id)) {
            state.selected |= own.selected;
            state.brightened |= own.brightened;
        }
        if shadows && !(state.brightened || state.selected) {
            return;
        }
        if field.private {
            return;
        }
        let field_layer = match owner {
            FieldOwner::Label(label) => Self::label_field_layer(label, field),
            _ => field_default_layer(field.id),
        };
        if layer != field_layer && layer != LAYER_SELECTION_SHADOWS {
            return;
        }
        let own = color4d(field.text.color);
        let key = match owner {
            FieldOwner::Label(label) if own == Color4d::UNSPECIFIED => ColorKey::Field(self.conn.net(label.uuid).color.clone()),
            _ => ColorKey::Field(own),
        };
        let mut color = self.render_color(&key, field_layer, state, shadows, dimmed, false);
        let visible = match owner {
            FieldOwner::Label(label) if label.kind == LabelKind::Global && field.id == FieldId::IntersheetRefs => self.schematic.intersheet_refs_show,
            _ => field.text.visible,
        };
        if !visible {
            if !self.settings.show_hidden_fields {
                return;
            }
            color = self.render_color(&key, LAYER_HIDDEN, state, shadows, dimmed, false);
        }
        let text_owner = owner.text_owner(self);
        let shown = if self.settings.tag_parts { self.sheet.library_field_text(field, text_owner, true, 0) } else { self.sheet.field_text(field, text_owner, true, 0) };
        if shown.is_empty() {
            return;
        }
        let symbol = match owner {
            FieldOwner::Symbol(symbol, _) => Some(symbol),
            _ => None,
        };
        let rotated_symbol = symbol.is_some_and(|s| s.transform.y1 != 0);
        let horizontal = field.text.angle == 0.0 || field.text.angle == 180.0;
        let orient = if rotated_symbol { if horizontal { 90.0 } else { 0.0 } } else { field.text.angle };
        let item_text = {
            let mut t = text_item(&field.text, shown.clone());
            t.attributes.stroke_width = t.effective_pen_width(self.settings.default_pen_width);
            if let Some(symbol) = symbol {
                t.draw_pos = field_text_pos(symbol, field.text.pos);
            }
            t
        };
        let mut bbox = self.field_bounding_box(field, &item_text, owner);        if let FieldOwner::Label(label) = owner {
            if label.kind == LabelKind::Global {
                bbox.offset(self.schematic_text_offset(TextKind::Label(LabelKind::Global), &label.text, label.shape));
            }
        }
        let mut attrs = item_text.attributes.clone();
        let face = self.font(&field.text);
        let mut gal = self.gal(out, layer, item);
        gal.stroke_color = color.clone();
        gal.fill_color = color.clone();
        let transparent = !shadows && color.a <= 0.0;
        attrs.halign = font::HAlign::Center;
        attrs.valign = font::VAlign::Center;
        attrs.angle = Angle::from_degrees(orient);
        if transparent {
        } else if shadows && face.is_outline() {
            box_text(&mut gal, &face, &shown, bbox.centre(), &attrs);
        } else {
            if shadows {
                attrs.stroke_width += self.shadow_width(!state.selected) as i32;
            } else {
                self.halo_stroke(&mut gal, &face, &shown, bbox.centre(), &attrs);
            }
            stroke_text(&mut gal, &face, &shown, bbox.centre(), &attrs);
        }
        if let (FieldOwner::Symbol(_, Some(lib)), FieldId::Value) = (owner, field.id) {
            if !transparent && lib.power == kelvin_engine::sch::lib_symbol::PowerKind::Local {
                let rotated = orient != 0.0 && orient != 180.0;
                let (pos, size) = if rotated {
                    (V2D::new(f64::from(bbox.right()) - bbox.width() as f64 / 6.0, f64::from(bbox.bottom()) + bbox.width() as f64 / 2.0), bbox.width() as f64 / 1.5)
                } else {
                    (V2D::new(f64::from(bbox.left()) - bbox.height() as f64 / 2.0, f64::from(bbox.bottom()) - bbox.height() as f64 / 6.0), bbox.height() as f64 / 1.5)
                };
                drop(gal);
                self.draw_local_power_icon(out, item, layer, pos, size, rotated, &color, shadows, state.brightened);
            }
        }
    }

    fn field_bounding_box(&self, field: &Field, item: &TextItem, owner: FieldOwner) -> Box2I {
        let bbox = text_box(item);
        let origin = owner.position();
        let pos = item.draw_pos - origin;
        let angle = EdaAngle::degrees(field.text.angle);
        let mut begin = bbox.origin() - origin;
        let mut end = bbox.end() - origin;
        rotate_point_around(&mut begin, pos, angle);
        rotate_point_around(&mut end, pos, angle);
        if let FieldOwner::Symbol(symbol, _) = owner {
            begin = transform_coordinate(&symbol.transform, begin);
            end = transform_coordinate(&symbol.transform, end);
        }
        let mut out = Box2I::by_corners(begin + origin, end + origin);
        out.normalize();
        out
    }
}

fn field_text_pos(symbol: &kelvin_engine::sch::symbol::Symbol, position: V2) -> V2 {
    let t = symbol.transform;
    let det = t.x1 * t.y2 - t.y1 * t.x2;
    let inverse = kelvin_engine::sch::symbol::Transform::new(t.y2 / det, -t.y1 / det, -t.x2 / det, t.x1 / det);
    transform_coordinate(&inverse, position - symbol.position) + symbol.position
}

#[derive(Clone, Copy)]
pub enum FieldOwner<'s> {
    Symbol(&'s kelvin_engine::sch::symbol::Symbol, Option<&'s kelvin_engine::sch::LibSymbol>),
    Sheet(&'s Sheet),
    Label(&'s Label),
}

impl<'s> FieldOwner<'s> {
    fn text_owner<'p>(self, painter: &'p Painter<'_>) -> Owner<'p>
    where
        's: 'p,
    {
        match self {
            FieldOwner::Symbol(symbol, lib) => Owner::Symbol(symbol, lib),
            FieldOwner::Sheet(sheet) => Owner::Sheet(sheet),
            FieldOwner::Label(label) => Owner::Label(label, painter.label_vars(label)),
        }
    }

    fn position(self) -> V2 {
        match self {
            FieldOwner::Symbol(symbol, _) => symbol.position,
            FieldOwner::Sheet(sheet) => sheet.position,
            FieldOwner::Label(label) => label.text.pos,
        }
    }

    fn uuid(self) -> Kiid {
        match self {
            FieldOwner::Symbol(symbol, _) => symbol.uuid,
            FieldOwner::Sheet(sheet) => sheet.uuid,
            FieldOwner::Label(label) => label.uuid,
        }
    }

    fn state(self, painter: &Painter) -> ItemState {
        painter.state(self.uuid())
    }
}

pub fn field_default_layer(id: FieldId) -> i32 {
    match id {
        FieldId::Reference => LAYER_REFERENCEPART,
        FieldId::Value => LAYER_VALUEPART,
        FieldId::SheetName => LAYER_SHEETNAME,
        FieldId::SheetFilename => LAYER_SHEETFILENAME,
        FieldId::SheetUser => LAYER_SHEETFIELDS,
        FieldId::IntersheetRefs => LAYER_INTERSHEET_REFS,
        _ => LAYER_FIELDS,
    }
}

pub fn is_fields_layer(layer: i32) -> bool {
    matches!(
        layer,
        LAYER_REFERENCEPART | LAYER_VALUEPART | LAYER_INTERSHEET_REFS | LAYER_NETCLASS_REFS | LAYER_FIELDS | LAYER_SHEETNAME | LAYER_SHEETFILENAME | LAYER_SHEETFIELDS
    )
}
