// Port of KiCad 10.0.8 gerbview/dialogs/dialog_draw_layers_settings.cpp and GERBVIEW_FRAME::SetLayerDrawPrms
// (the menu item "Layers Display Parameters: Offset and Rotation" of gerbview/widgets/gerbview_layer_widget.cpp).

use kelvin_engine::gerber::IU_PER_MM;
use rune::{Cursor, El, Key, TextEdit, col, row, spacer, text, text_input};
use rune_kit::{RadioItem, glyphs};

use super::super::chrome::{face, icon_button};
use super::super::State;
use super::export::button;
use super::inspect::{GERB_SCALE, scale};
use crate::theme::{radius, space, text as ty};
use crate::shell::feedback::Kind;

const SCOPES: [&str; 3] = ["Active layer", "All layers", "All visible layers"];
const LABEL_W: f32 = 64.0;

pub struct DrawParams {
    offset_x: TextEdit,
    offset_y: TextEdit,
    rotation: TextEdit,
    scope: usize,
}

fn in_units(iu: i32, units: crate::shell::model::Units) -> String {
    kelvin_engine::properties::units::string_from_value(&GERB_SCALE, units.eda(), f64::from(iu), false, kelvin_engine::libeval::units::EdaDataType::Distance)
}

fn number(field: &TextEdit, name: &str) -> Result<f64, String> {
    let text = field.text.trim();
    if text.is_empty() {
        return Ok(0.0);
    }
    text.replace(',', ".").parse::<f64>().ok().filter(|value| value.is_finite()).ok_or_else(|| format!("{name} is not a number."))
}

impl DrawParams {
    pub fn set_for_scene(&mut self, x: &str, y: &str, rotation: &str) {
        self.offset_x = TextEdit::new(x);
        self.offset_y = TextEdit::new(y);
        self.rotation = TextEdit::new(rotation);
    }
}

impl super::Gerbview {
    pub(super) fn set_draw_params(&mut self, scope: usize, offset_mm: (f64, f64), rotation: f64) {
        let slots: Vec<(usize, usize)> = self.slots.iter().enumerate().filter_map(|(slot, file)| file.map(|f| (slot, f))).collect();
        for (slot, file) in slots {
            let chosen = match scope {
                0 => slot == self.active,
                1 => true,
                _ => self.files[file].visible,
            };
            if chosen {
                std::sync::Arc::make_mut(&mut self.files[file].image).set_draw_offset_and_rotation(offset_mm, rotation);
            }
        }
    }
}

impl State {
    pub fn open_draw_params(&mut self) {
        let units = self.doc.cursor.units;
        let g = &self.gerbview;
        let Some(file) = g.file_at(g.active) else { return };
        let image = &file.image;
        self.gerbview.draw_params = Some(DrawParams {
            offset_x: TextEdit::new(in_units(image.display_offset.x, units)),
            offset_y: TextEdit::new(in_units(image.display_offset.y, units)),
            rotation: TextEdit::new(crate::shell::model::field_angle(image.display_rotation)),
            scope: 0,
        });
    }

    pub(super) fn apply_draw_params(&mut self) {
        let Some(params) = self.gerbview.draw_params.as_ref() else { return };
        let values = number(&params.offset_x, "Offset X").and_then(|x| Ok((x, number(&params.offset_y, "Offset Y")?, number(&params.rotation, "Rotation")?)));
        let (x, y, rotation) = match values {
            Ok(values) => values,
            Err(message) => {
                self.say(Kind::Refusal { near: None }, "Layers Display Parameters", &message);
                return;
            }
        };
        let scope = params.scope;
        let to_mm = scale(self.doc.cursor.units).0 / IU_PER_MM;
        self.gerbview.set_draw_params(scope, (x * to_mm, y * to_mm), rotation);
        self.gerbview.draw_params = None;
        self.rebuild_gerbers();
    }
}

fn field(s: &State, key: &'static str, label: &'static str, unit: &'static str, pick: fn(&mut State) -> &mut TextEdit, edit: &TextEdit) -> El {
    let c = &s.theme.c;
    let input = text_input(edit, if unit == "°" { ty::FIGURE } else { ty::MONO })
        .color(c.ink)
        .key(key)
        .label(label)
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .caret(c.accent, c.accent_wash)
        .on_edit(move |s: &mut State| pick(s))
        .on_input_key(|s: &mut State, ev, _| match ev.key {
            Key::Enter => {
                s.apply_draw_params();
                true
            }
            _ => false,
        });
    row().h(28.0)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .child(text(label).font(ty::LABEL).color(c.ink_muted).w(LABEL_W))
        .child(row().grow(1.0).min_w(0.0).items_center().gap(crate::theme::step::S1)
            .px(8.0)
            .py(4.0)
            .radius(radius::KEYCAP)
            .fill(c.well)
            .border(0.5, c.edge)
            .child(input)
            .child(text(unit).font(ty::LABEL).color(c.ink_muted)))
}

fn scope_row(s: &State, index: usize, chosen: bool) -> El {
    let c = &s.theme.c;
    row().key(format!("gerber-draw-scope{index}"))
        .h(space::ROW_H)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .cursor(Cursor::Pointer)
        .hover(c.hover).press(c.pressed)
        .on_press(move |s: &mut State| {
            if let Some(params) = s.gerbview.draw_params.as_mut() {
                params.scope = index;
            }
        })
        .child(RadioItem::new(SCOPES[index], chosen).on_select(move |s: &mut State| {
            if let Some(params) = s.gerbview.draw_params.as_mut() {
                params.scope = index;
            }
        }).build(&s.theme.kit).key(format!("gerber-draw-scope{index}-box")))
}

pub fn panel(s: &State) -> Option<El> {
    let params = s.gerbview.draw_params.as_ref()?;
    let c = &s.theme.c;
    let (_, unit) = scale(s.doc.cursor.units);
    let name = s.gerbview.file_at(s.gerbview.active).map(|file| std::path::Path::new(&file.name).file_name().map_or_else(|| file.name.clone(), |n| n.to_string_lossy().into_owned())).unwrap_or_default();
    let close = icon_button(c, "gerber-draw-close".into(), &glyphs::CLOSE, space::ROW_H, false).help("Cancel").on_press(|s: &mut State| s.gerbview.draw_params = None);
    let title = row().h(space::CONTROL).pl(12.0).pr(4.0).items_center().child(text("Layers Display Parameters").font(ty::LABEL_STRONG).color(c.ink)).child(spacer()).child(close);
    let layer = row().px(12.0).pb(4.0).child(text(name.clone()).font(ty::LABEL).color(c.ink_muted).truncate().help_when_truncated(name).min_w(0.0).shrink());
    let footer = row().px(8.0).pt(4.0).pb(8.0).gap(8.0).items_center().child(spacer()).child(button(&s.theme.kit, "gerber-draw-apply", "Use these settings", true, |s: &mut State| s.apply_draw_params()));
    Some(
        crate::shell::chrome::panel(c).key("gerber-draw").w_full().child(
            face(col(), "gerber-draw-face")
                .gap(4.0)
                .child(title)
                .child(layer)
                .child(field(s, "gerber-draw-x", "Offset X", unit, |s| &mut s.gerbview.draw_params.as_mut().expect("the panel is open").offset_x, &params.offset_x))
                .child(field(s, "gerber-draw-y", "Offset Y", unit, |s| &mut s.gerbview.draw_params.as_mut().expect("the panel is open").offset_y, &params.offset_y))
                .child(field(s, "gerber-draw-rot", "Rotation", "°", |s| &mut s.gerbview.draw_params.as_mut().expect("the panel is open").rotation, &params.rotation))
                .child(col().children((0..SCOPES.len()).map(|index| scope_row(s, index, params.scope == index))))
                .child(footer),
        ),
    )
}
