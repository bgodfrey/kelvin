// Port of KiCad 10.0.8 pcbnew/dialogs/panel_setup_layers.cpp.

use rune::{El, TextEdit, col, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, Kit, Select};
use serde_json::{Value, json};

use super::fields::input;
use super::{Body, Fault, body_mut, dialog};
use crate::shell::State;
use crate::theme::text as ty;

const COPPER_TYPES: [(&str, &str); 4] = [("signal", "signal"), ("power", "power plane"), ("mixed", "mixed"), ("jumper", "jumper")];
const USER_TYPES: [(&str, &str); 3] = [("auxiliary", "Auxiliary"), ("front", "Off-board, front"), ("back", "Off-board, back")];
const NAME_W: f32 = 200.0;
const CHECK_W: f32 = 28.0;
const USER_LAYERS: usize = 45;

fn description(id: &str) -> &'static str {
    match id {
        "F.CrtYd" | "B.CrtYd" => "Off-board, testing",
        "F.Fab" | "B.Fab" => "Off-board, manufacturing",
        "Edge.Cuts" => "Board contour",
        "Margin" => "Board contour setback",
        "Eco1.User" | "Eco2.User" | "Cmts.User" | "Dwgs.User" => "Auxiliary",
        _ => "On-board, non-copper",
    }
}

pub struct Layer {
    id: String,
    name: TextEdit,
    ty: Option<String>,
    enabled: bool,
    mandatory: bool,
}

pub struct Draft {
    pub layers: Vec<Layer>,
}

fn draft(s: &mut State) -> &mut Draft {
    match body_mut(s) {
        Body::Layers(d) => d,
        _ => unreachable!("the current page is Board Editor Layers"),
    }
}

fn types(layer: &Layer) -> &'static [(&'static str, &'static str)] {
    if layer.id.ends_with(".Cu") {
        &COPPER_TYPES
    } else if layer.id.starts_with("User.") {
        &USER_TYPES
    } else {
        &[]
    }
}

impl Draft {
    pub(super) fn labels(&self) -> Vec<&str> {
        let mut labels = vec!["Layer name", "Layer type", "Add user defined layer"];
        for layer in &self.layers {
            labels.extend([layer.id.as_str(), layer.name.text.as_str(), description(&layer.id)]);
        }
        labels
    }

    pub fn load(value: &Value) -> Draft {
        let layers = value["layers"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|l| Layer {
                id: l["id"].as_str().unwrap_or_default().to_owned(),
                name: TextEdit::new(l["name"].as_str().unwrap_or_default()),
                ty: l["type"].as_str().map(str::to_owned),
                enabled: l["enabled"].as_bool().unwrap_or(false),
                mandatory: l["mandatory"].as_bool().unwrap_or(false),
            })
            .collect();
        Draft { layers }
    }

    pub fn set_enabled(&mut self, id: &str, on: bool) {
        if let Some(layer) = self.layers.iter_mut().find(|layer| layer.id == id) {
            layer.enabled = on;
        }
    }

    pub fn args(&self) -> Value {
        let layers: Vec<Value> = self
            .layers
            .iter()
            .map(|l| json!({ "id": l.id, "name": l.name.text, "type": l.ty, "enabled": l.enabled }))
            .collect();
        json!({ "layers": layers })
    }

    pub fn view(&self, s: &State, k: &Kit, fault: Option<&Fault>, layer: &mut Vec<El>) -> El {
        let c = &s.theme.c;
        let menu = s.setup.as_ref().and_then(|d| d.menu.clone());
        let rows = self.layers.iter().enumerate().map(|(i, l)| {
            let check = Checkbox::new(l.enabled || l.mandatory)
                .label(format!("Enable {}", l.id))
                .hide_label()
                .disabled(l.mandatory)
                .on_toggle(move |s: &mut State| {
                    let layer = &mut draft(s).layers[i];
                    layer.enabled = !layer.enabled;
                })
                .build(k);
            let key = format!("layers.{}.name", l.id);
            let invalid = fault.is_some_and(|f| f.field == key);
            let name = input(k, &l.name, key, invalid, NAME_W, move |s: &mut State| &mut draft(s).layers[i].name);
            let options = types(l);
            let kind: El = if options.is_empty() {
                text(description(&l.id)).font(ty::LABEL).color(c.ink_muted)
            } else {
                let labels: Vec<&str> = options.iter().map(|(_, label)| *label).collect();
                let current = options.iter().find(|(shown, _)| Some(*shown) == l.ty.as_deref()).map(|(_, label)| *label);
                let menu_key = format!("layer-type-{}", l.id);
                let open = menu.as_deref() == Some(menu_key.as_str());
                let toggle_key = menu_key.clone();
                Select::new(menu_key, &labels)
                    .width(180.0)
                    .current(current)
                    .label("Layer type")
                    .open(open)
                    .on_toggle(move |s: &mut State| {
                        let d = dialog(s);
                        d.menu = if d.menu.as_deref() == Some(toggle_key.as_str()) { None } else { Some(toggle_key.clone()) };
                    })
                    .on_close(|s: &mut State| dialog(s).menu = None)
                    .on_choose(move |s: &mut State, choice, _| {
                        dialog(s).menu = None;
                        let layer = &mut draft(s).layers[i];
                        layer.ty = types(layer).iter().find(|(_, label)| *label == choice).map(|(shown, _)| (*shown).to_owned());
                    })
                    .build(k, layer)
            };
            row().gap(8.0).items_center().child(row().w(CHECK_W).child(check)).child(name).child(kind)
        });
        let rows = rows;
        let full = self.layers.iter().filter(|l| l.id.starts_with("User.")).count() >= USER_LAYERS;
        col()
            .gap(8.0)
            .child(
                row().child(
                    Button::new("Add User Defined Layer…")
                        .variant(ButtonVariant::Ghost)
                        .disabled(full)
                        .on_press(|s: &mut State| add_user_layer(draft(s)))
                        .build(k),
                ),
            )
            .children(rows)
    }
}

fn add_user_layer(d: &mut Draft) {
    let Some(number) = (1..=USER_LAYERS).find(|n| !d.layers.iter().any(|l| l.id == format!("User.{n}"))) else { return };
    let id = format!("User.{number}");
    d.layers.push(Layer { name: TextEdit::new(&id), id, ty: Some("auxiliary".into()), enabled: true, mandatory: false });
}
