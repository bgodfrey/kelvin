// Port of KiCad 10.0.8 eeschema/dialogs/panel_bom_presets.cpp.

use crate::shell::chrome::Cut;
use kelvin_engine::settings::bom_settings::{BomFmtPreset, BomPreset};
use kelvin_engine::settings::params::ParamValue;
use rune::{Color, El, col, row, text};
use rune_kit::{IconButton, IconButtonVariant, Kit};
use serde_json::{Value, json};

use super::{Body, body_mut};
use crate::shell::{State, icons};
use crate::theme::{Colors, radius, space, text as ty};

const LIST_W: f32 = 320.0;

#[derive(Clone, Copy, PartialEq)]
enum Which {
    Presets,
    Formats,
}

struct List {
    presets: Vec<Value>,
    selected: Option<usize>,
}

impl List {
    fn load(value: &Value) -> List {
        let presets: Vec<Value> = value.as_array().cloned().unwrap_or_default();
        let selected = (!presets.is_empty()).then_some(0);
        List { presets, selected }
    }

    fn delete(&mut self) {
        if let Some(i) = self.selected.filter(|&i| i < self.presets.len()) {
            self.presets.remove(i);
            self.selected = if self.presets.is_empty() { None } else { Some(i.min(self.presets.len() - 1)) };
        }
    }
}

pub struct Draft {
    presets: List,
    formats: List,
}

fn draft(s: &mut State) -> &mut Draft {
    match body_mut(s) {
        Body::BomPresets(d) => d,
        _ => unreachable!("the current page is BOM Presets"),
    }
}

impl Draft {
    fn list(&mut self, which: Which) -> &mut List {
        match which {
            Which::Presets => &mut self.presets,
            Which::Formats => &mut self.formats,
        }
    }

    pub fn load(value: &Value) -> Draft {
        Draft { presets: List::load(&value["bom_presets"]), formats: List::load(&value["bom_fmt_presets"]) }
    }

    pub fn args(&self) -> Value {
        json!({ "bom_presets": self.presets.presets, "bom_fmt_presets": self.formats.presets })
    }

    pub fn import(&mut self, value: &Value, presets: bool, formats: bool) {
        let other = Draft::load(value);
        if presets {
            self.presets = other.presets;
        }
        if formats {
            self.formats = other.formats;
        }
    }

    pub fn view(&self, s: &State, k: &Kit) -> El {
        let c = &s.theme.c;
        if self.presets.presets.is_empty() && self.formats.presets.is_empty() {
            return super::empty_page(s, "The project has no BOM presets or formatting presets.", "setup-import-bom", "Import presets…", |s, _| {
                super::import::open_presets(s);
            });
        }
        col()
            .gap(24.0)
            .child(list_view(c, k, "Bill of Materials Presets", &self.presets, Which::Presets))
            .child(list_view(c, k, "Bill of Materials Formatting Presets", &self.formats, Which::Formats))
    }
}

fn list_view(c: &Colors, k: &Kit, title: &'static str, list: &List, which: Which) -> El {
    let rows = list.presets.iter().enumerate().map(|(i, preset)| {
        let selected = list.selected == Some(i);
        row()
            .key(format!("bom-{}-{i}", which as u8))
            .w(LIST_W)
            .h(space::ROW_H)
            .px(space::ROW_PAD)
            .items_center()
            .radius(radius::ROW)
            .fill(if selected { c.active } else { Color::TRANSPARENT })
            .hover(c.hover).press(c.pressed)
            .role("option")
            .on_press(move |s: &mut State| draft(s).list(which).selected = Some(i))
            .child(Cut::Middle.text(preset["name"].as_str().unwrap_or_default()).font(ty::LABEL).color(c.ink).max_lines(1))
    });
    let delete = IconButton::new(&icons::REMOVE)
        .variant(IconButtonVariant::Ghost)
        .label("Delete preset")
        .disabled(list.selected.is_none())
        .on_press(move |s: &mut State| draft(s).list(which).delete())
        .build(k);
    col()
        .gap(6.0)
        .child(text(title).font(ty::LABEL_STRONG).color(c.ink))
        .children((!list.presets.is_empty()).then(|| row().px(space::ROW_PAD).child(text("Name").font(ty::MICRO).color(c.ink_muted))))
        .children(rows)
        .children(list.presets.is_empty().then(|| text("The project has none.").font(ty::BODY).color(c.ink_muted)))
        .children((!list.presets.is_empty()).then(|| row().pt(4.0).child(delete)))
}

pub(super) fn scene(s: &mut State) {
    let named = |mut preset: Value, name: &str| {
        preset["name"] = json!(name);
        preset
    };
    let d = draft(s);
    d.presets = List::load(&json!([named(BomPreset::grouped_by_value().to_json(), "Assembly"), named(BomPreset::attributes().to_json(), "Purchasing")]));
    d.presets.selected = Some(1);
    d.formats = List::load(&json!([named(BomFmtPreset::csv().to_json(), "Supplier CSV")]));
}
