// Port of KiCad 10.0.8 pcbnew/board_stackup_manager/panel_board_stackup.cpp, with the lists of
// pcbnew/board_stackup_manager/dielectric_material.cpp and pcbnew/board_stackup_manager/stackup_predefined_prms.cpp.

use crate::shell::chrome::Cut;
use kelvin_engine::libeval::units::{EdaDataType, EdaUnits, PCB_IU_SCALE, ui_double_2_str};
use kelvin_engine::pcb::export::step::colors::color_from_stackup;
use kelvin_engine::pcb::setup::StackupItemType;
use kelvin_engine::properties::units::string_from_value;
use kelvin_engine::settings::color4d::Color4d;

use crate::shell::inspector::color::{self, Host, Picker};
use rune::{Color, El, TextEdit, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, Kit, Select, SelectAppearance, glyphs};
use serde_json::{Value, json};

use super::fields::{Length, input, unit_input, units_label};
use super::{Body, Fault, body_mut, dialog, toggle_menu};
use crate::shell::State;
use crate::theme::{radius, space, srgb, step, text as ty};

const COPPER_COUNTS: [&str; 16] = ["2", "4", "6", "8", "10", "12", "14", "16", "18", "20", "22", "24", "26", "28", "30", "32"];
const CORE_PREPREG: [&str; 2] = ["Core", "PrePreg"];
const NOT_SPECIFIED: &str = "Not specified";
const SUBSTRATES: [(&str, f64, f64); 10] = [
    (NOT_SPECIFIED, 0.0, 0.0),
    ("FR4", 4.5, 0.02),
    ("FR408-HR", 3.69, 0.0091),
    ("Polyimide", 3.2, 0.004),
    ("Kapton", 3.2, 0.004),
    ("Polyolefin", 1.0, 0.0),
    ("Al", 8.7, 0.001),
    ("PTFE", 2.1, 0.0002),
    ("Teflon", 2.1, 0.0002),
    ("Ceramic", 1.0, 0.0),
];
const SOLDER_MASKS: [(&str, f64, f64); 4] = [(NOT_SPECIFIED, 3.3, 0.0), ("Epoxy", 3.3, 0.0), ("Liquid Ink", 3.3, 0.0), ("Dry Film", 3.3, 0.0)];
const SILKSCREENS: [(&str, f64, f64); 3] = [(NOT_SPECIFIED, 1.0, 0.0), ("Liquid Photo", 1.0, 0.0), ("Direct Printing", 1.0, 0.0)];
const FAB_COLORS: [&str; 9] = [NOT_SPECIFIED, "Green", "Red", "Blue", "Purple", "Black", "White", "Yellow", "User defined"];
const DIELECTRIC_COLORS: [&str; 7] = [NOT_SPECIFIED, "FR4 natural", "PTFE natural", "Polyimide", "Phenolic natural", "Aluminum", "User defined"];
const PREPREG_DEFAULT: i64 = 100_000;

const GAP: f32 = step::S1H;
const ICON_W: f32 = step::S3;
const LAYER_W: f32 = 108.0;
const TYPE_W: f32 = 100.0;
const MATERIAL_W: f32 = 108.0;
const PICK_W: f32 = space::PRIMARY_H;
const MATERIAL_CELL: f32 = MATERIAL_W + 2.0 + PICK_W;
const THICKNESS_W: f32 = 64.0;
const LOCK_W: f32 = 20.0;
const COLOR_W: f32 = 148.0;
const COLOR_CELL: f32 = ICON_W + GAP + COLOR_W;
const NUMBER_W: f32 = 68.0;

struct Sub {
    material: TextEdit,
    thickness: Length,
    locked: bool,
    color: String,
    epsilon: TextEdit,
    loss: TextEdit,
}

struct Item {
    kind: String,
    layer: Option<String>,
    name: String,
    copper_index: Option<i64>,
    dielectric_id: i64,
    type_name: String,
    enabled: bool,
    subs: Vec<Sub>,
}

impl Item {
    fn dielectric(&self) -> bool {
        self.kind == "dielectric"
    }

    fn material_editable(&self) -> bool {
        matches!(self.kind.as_str(), "dielectric" | "soldermask" | "silkscreen")
    }

    fn thickness_editable(&self) -> bool {
        matches!(self.kind.as_str(), "copper" | "dielectric" | "soldermask")
    }

    fn has_epsilon(&self) -> bool {
        matches!(self.kind.as_str(), "dielectric" | "soldermask")
    }

    fn standard_materials(&self) -> &'static [(&'static str, f64, f64)] {
        match self.kind.as_str() {
            "dielectric" => &SUBSTRATES,
            "soldermask" => &SOLDER_MASKS,
            _ => &SILKSCREENS,
        }
    }

    fn colors(&self) -> &'static [&'static str] {
        if self.dielectric() { &DIELECTRIC_COLORS } else { &FAB_COLORS }
    }

    fn default_user_color(&self) -> &'static str {
        match self.kind.as_str() {
            "dielectric" => "#808080D4",
            "soldermask" => "#808080D4",
            _ => "#808080FF",
        }
    }
}

impl State {
    pub fn press_stackup_user_color(&mut self, item: usize, sub: usize, current: &str, default: &str) {
        let picker = Picker::new(Color4d::from_string(current), Color4d::from_string(default), Host::Stackup(item, sub));
        self.ui.layer_picker = Some(Box::new(picker));
    }

    pub fn stackup_report(&mut self) -> Option<String> {
        let units = dialog(self).units;
        let mut args = match draft(self).args(units) {
            Ok(args) => args,
            Err((_, message)) => {
                draft(self).notice = Some(message);
                return None;
            }
        };
        args["units"] = json!(match units {
            EdaUnits::Mils => "mils",
            EdaUnits::Inch => "in",
            _ => "mm",
        });
        match self.engine.as_ref()?.query("board_stackup.report", &args) {
            Ok(result) => result["report"].as_str().map(str::to_owned),
            Err(error) => {
                draft(self).notice = Some(error.to_string());
                None
            }
        }
    }

    pub fn apply_stackup_color(&mut self) {
        let Some(picker) = self.ui.layer_picker.take() else { return };
        let Host::Stackup(item, sub) = picker.host else { return };
        draft(self).items[item].subs[sub].color = picker.color().to_hex_string();
    }
}

pub struct Draft {
    copper: i64,
    impedance: bool,
    items: Vec<Item>,
    adjust: Option<TextEdit>,
    notice: Option<String>,
}

fn draft(s: &mut State) -> &mut Draft {
    match body_mut(s) {
        Body::Stackup(d) => d,
        _ => unreachable!("the current page is Physical Stackup"),
    }
}

fn number_text(value: &Value) -> TextEdit {
    TextEdit::new(&ui_double_2_str(value.as_f64().unwrap_or(0.0)))
}

impl Draft {
    pub fn load(value: &Value, units: EdaUnits) -> Draft {
        let items = value["items"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|item| Item {
                kind: item["type"].as_str().unwrap_or_default().to_owned(),
                layer: item["layer"].as_str().map(str::to_owned),
                name: item["name"].as_str().unwrap_or_default().to_owned(),
                copper_index: item["copper_index"].as_i64(),
                dielectric_id: item["dielectric_id"].as_i64().unwrap_or(0),
                type_name: item["type_name"].as_str().unwrap_or_default().to_owned(),
                enabled: item["enabled"].as_bool().unwrap_or(false),
                subs: item["sublayers"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|sub| {
                        let material = sub["material"].as_str().unwrap_or_default();
                        Sub {
                            material: TextEdit::new(if material.is_empty() || material.eq_ignore_ascii_case(NOT_SPECIFIED) { NOT_SPECIFIED } else { material }),
                            thickness: Length::new(sub["thickness"].as_i64(), units),
                            locked: sub["locked"].as_bool().unwrap_or(false),
                            color: sub["color"].as_str().unwrap_or_default().to_owned(),
                            epsilon: number_text(&sub["epsilon_r"]),
                            loss: number_text(&sub["loss_tangent"]),
                        }
                    })
                    .collect(),
            })
            .collect();
        Draft {
            copper: value["copper_layers"].as_i64().unwrap_or(2),
            impedance: value["impedance_controlled"].as_bool().unwrap_or(false),
            items,
            adjust: None,
            notice: None,
        }
    }

    fn materials(&self, kind: &str) -> Vec<(String, String, f64, f64)> {
        let Some(first) = self.items.iter().find(|item| item.kind == kind) else { return Vec::new() };
        let mut list: Vec<(String, String, f64, f64)> =
            first.standard_materials().iter().map(|(name, eps, loss)| ((*name).to_owned(), (*name).to_owned(), *eps, *loss)).collect();
        for item in self.items.iter().filter(|item| item.kind == kind && item.subs.first().is_some_and(|sub| !sub.material.text.is_empty())) {
            for sub in &item.subs {
                let name = sub.material.text.trim().to_owned();
                let eps = sub.epsilon.text.trim().parse::<f64>().unwrap_or(0.0);
                let loss = sub.loss.text.trim().parse::<f64>().unwrap_or(0.0);
                if list.iter().any(|(_, n, e, l)| n.eq_ignore_ascii_case(&name) && *e == eps && *l == loss) {
                    continue;
                }
                let label = if list.iter().any(|(_, n, ..)| n.eq_ignore_ascii_case(&name)) { format!("{name} ({}, {})", ui_double_2_str(eps), ui_double_2_str(loss)) } else { name.clone() };
                list.push((label, name, eps, loss));
            }
        }
        list
    }

    fn shown(&self, item: &Item) -> bool {
        if item.dielectric() {
            item.dielectric_id < self.copper
        } else if let Some(index) = item.copper_index {
            index == 0 || index == 31 || index <= self.copper - 2
        } else {
            item.enabled
        }
    }

    fn thickness(&self, units: EdaUnits) -> i64 {
        self.items.iter().filter(|item| self.shown(item) && item.thickness_editable()).flat_map(|item| &item.subs).map(|sub| sub.thickness.get(units).ok().flatten().unwrap_or(0)).sum()
    }

    pub fn args(&self, units: EdaUnits) -> Result<Value, (String, String)> {
        let mut error_msg = String::new();
        let mut first = None;
        let mut items = Vec::new();
        for (i, item) in self.items.iter().enumerate() {
            let mut subs = Vec::new();
            for (j, sub) in item.subs.iter().enumerate() {
                let checked = self.shown(item);
                let epsilon = sub.epsilon.text.trim().parse::<f64>().ok().filter(|v| *v >= 0.0);
                let loss = sub.loss.text.trim().parse::<f64>().ok().filter(|v| *v >= 0.0);
                let (thickness, thickness_error) = match sub.thickness.get(units) {
                    Ok(Some(value)) => (value, None),
                    Ok(None) if checked && item.thickness_editable() && sub.thickness.changed() => (0, Some("Enter a length.".to_owned())),
                    Ok(None) => (0, None),
                    Err(message) => (0, Some(message)),
                };
                if checked && item.thickness_editable() {
                    if let Some(message) = thickness_error {
                        if !error_msg.is_empty() {
                            error_msg.push('\n');
                        }
                        error_msg.push_str(&message);
                        first.get_or_insert(format!("stackup-thickness-{i}-{j}"));
                    }
                }
                if checked && item.has_epsilon() && epsilon.is_none() {
                    error_msg.push_str("Incorrect value for Epsilon R (Epsilon R must be positive or null if not used)");
                    first.get_or_insert(format!("stackup-epsilon-{i}-{j}"));
                }
                if checked && item.has_epsilon() && loss.is_none() {
                    if !error_msg.is_empty() {
                        error_msg.push('\n');
                    }
                    error_msg.push_str("Incorrect value for Loss tg (Loss tg must be positive or null if not used)");
                    first.get_or_insert(format!("stackup-loss-{i}-{j}"));
                }
                if checked && item.thickness_editable() && thickness < 0 {
                    if !error_msg.is_empty() {
                        error_msg.push('\n');
                    }
                    error_msg.push_str("A layer thickness is < 0. Fix it");
                    first.get_or_insert(format!("stackup-thickness-{i}-{j}"));
                }
                let mut entry = json!({ "thickness": thickness, "locked": sub.locked, "color": sub.color });
                if item.material_editable() {
                    entry["material"] = json!(sub.material.text);
                }
                if item.has_epsilon() {
                    entry["epsilon_r"] = json!(epsilon.unwrap_or(0.0));
                    entry["loss_tangent"] = json!(loss.unwrap_or(0.0));
                }
                subs.push(entry);
            }
            let mut entry = match &item.layer {
                Some(layer) => json!({ "layer": layer }),
                None => json!({ "dielectric_id": item.dielectric_id, "type_name": item.type_name }),
            };
            entry["sublayers"] = Value::Array(subs);
            items.push(entry);
        }
        if let Some(field) = first {
            return Err((field, error_msg));
        }
        Ok(json!({ "copper_layers": self.copper, "impedance_controlled": self.impedance, "items": items }))
    }

    fn set_default_layer_widths(&mut self, target: i64, units: EdaUnits) {
        let copper = self.copper;
        let dielectric_count = copper - 1;
        let mut core_count = copper / 2 - 1;
        let mut is_core = false;
        if copper == 2 {
            core_count = 1;
            is_core = true;
        }
        let prepreg_count = dielectric_count - core_count;
        let fixed: i64 = self
            .items
            .iter()
            .filter(|item| self.shown(item) && item.thickness_editable())
            .flat_map(|item| item.subs.iter().enumerate().map(move |(j, sub)| (item, j, sub)))
            .filter(|(item, j, sub)| (item.dielectric() && *j > 0) || !item.dielectric() || sub.locked)
            .map(|(_, _, sub)| sub.thickness.get(units).ok().flatten().unwrap_or(0))
            .sum();
        let mut remaining = target - fixed - PREPREG_DEFAULT * prepreg_count;
        let mut prepreg = PREPREG_DEFAULT;
        let mut core = remaining / core_count;
        if core < prepreg {
            remaining = target - fixed;
            prepreg = (remaining / dielectric_count).max(0);
            core = prepreg;
        }
        let shown: Vec<bool> = self.items.iter().map(|item| self.shown(item)).collect();
        for (item, shown) in self.items.iter_mut().zip(shown) {
            if !item.dielectric() || !shown {
                continue;
            }
            let Some(sub) = item.subs.first_mut() else { continue };
            if sub.locked {
                is_core = !is_core;
                continue;
            }
            item.type_name = if is_core { "core" } else { "prepreg" }.to_owned();
            sub.thickness = Length::new(Some(if is_core { core } else { prepreg }), units);
            is_core = !is_core;
        }
    }

    pub fn view(&self, s: &State, k: &Kit, fault: Option<&Fault>, units: EdaUnits, layer: &mut Vec<El>) -> El {
        let c = &s.theme.c;
        if let Some(picker) = s.ui.layer_picker.as_ref().filter(|picker| matches!(picker.host, Host::Stackup(..))) {
            layer.push(row().key("stackup-picker-scrim").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).items_center().justify_center().modal(true, |s: &mut State| s.ui.layer_picker = None).child(color::view(picker, &s.theme)));
        }
        let menu = s.setup.as_ref().and_then(|d| d.menu.clone());
        let is_open = |key: &str| menu.as_deref() == Some(key);
        let copper = Select::new("stackup-copper", &COPPER_COUNTS)
            .appearance(SelectAppearance::Field)
            .width(72.0)
            .current(COPPER_COUNTS.iter().find(|n| **n == self.copper.to_string()).copied())
            .label("Copper layers")
            .open(is_open("stackup-copper"))
            .on_toggle(|s: &mut State| toggle_menu(s, "stackup-copper"))
            .on_close(|s: &mut State| dialog(s).menu = None)
            .on_choose(|s: &mut State, picked, _| {
                dialog(s).menu = None;
                let units = dialog(s).units;
                let d = draft(s);
                let old = d.thickness(units);
                d.copper = picked.parse().unwrap_or(d.copper);
                d.set_default_layer_widths(old, units);
            })
            .build(k, layer)
            .help("Select the number of copper layers in the stackup");
        let impedance = Checkbox::new(self.impedance)
            .label("Impedance controlled")
            .on_toggle(|s: &mut State| {
                let d = draft(s);
                d.impedance = !d.impedance;
            })
            .build(k)
            .help("If Impedance Controlled option is set,\nLoss tangent and EpsilonR will be added to constraints.");
        let addable: Vec<(usize, usize, String)> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| self.shown(item) && item.dielectric())
            .flat_map(|(i, item)| {
                let count = item.subs.len();
                let name = format!("Dielectric {}", item.dielectric_id);
                (0..count).map(move |j| (i, j, if count > 1 { format!("Layer '{name}' (sublayer {}/{count})", j + 1) } else { name.clone() }))
            })
            .collect();
        let removable: Vec<(usize, usize, String)> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| self.shown(item) && item.dielectric() && item.subs.len() > 1)
            .flat_map(|(i, item)| {
                let count = item.subs.len();
                let name = format!("Dielectric {}", item.dielectric_id);
                (0..count).map(move |j| (i, j, format!("Layer '{name}' sublayer {}/{count}", j + 1)))
            })
            .collect();
        let add_labels: Vec<String> = addable.iter().map(|(.., label)| label.clone()).collect();
        let remove_labels: Vec<String> = removable.iter().map(|(.., label)| label.clone()).collect();
        let add = Select::new("stackup-add", &add_labels)
            .width(200.0)
            .current(None)
            .placeholder("Add Dielectric Layer…")
            .label("Add Dielectric Layer")
            .open(is_open("stackup-add"))
            .on_toggle(|s: &mut State| toggle_menu(s, "stackup-add"))
            .on_close(|s: &mut State| dialog(s).menu = None)
            .on_choose(move |s: &mut State, picked, _| {
                dialog(s).menu = None;
                if let Some((i, j, _)) = addable.iter().find(|(.., label)| label == picked) {
                    let units = dialog(s).units;
                    draft(s).items[*i].subs.insert(j + 1, empty_sub(units));
                }
            })
            .build(k, layer);
        let remove = Select::new("stackup-remove", &remove_labels)
            .width(200.0)
            .current(None)
            .placeholder("Remove Dielectric Layer…")
            .label("Remove Dielectric Layer")
            .disabled(remove_labels.is_empty())
            .open(is_open("stackup-remove"))
            .on_toggle(|s: &mut State| toggle_menu(s, "stackup-remove"))
            .on_close(|s: &mut State| dialog(s).menu = None)
            .on_choose(move |s: &mut State, picked, _| {
                dialog(s).menu = None;
                if let Some((i, j, _)) = removable.iter().find(|(.., label)| label == picked) {
                    let subs = &mut draft(s).items[*i].subs;
                    if subs.len() > 1 {
                        subs.remove(*j);
                    }
                }
            })
            .build(k, layer);
        let head = |label: &'static str, w: f32| cell(w, crate::shell::parts::section_heading(c, label));
        let header = row()
            .h(space::ROW_H)
            .items_center()
            .gap(GAP)
            .child(head("Layer", LAYER_W))
            .child(head("Type", TYPE_W))
            .child(head("Material", MATERIAL_CELL))
            .child(head("Thickness", THICKNESS_W))
            .child(cell(LOCK_W, icon(&glyphs::LOCK, 12.0).color(c.ink_muted)).justify_center().help("Lock the thickness"))
            .child(head("Color", COLOR_CELL))
            .child(head("Epsilon R", NUMBER_W))
            .child(head("Loss tan", NUMBER_W));
        let mut rows = Vec::new();
        for (i, item) in self.items.iter().enumerate() {
            if !self.shown(item) {
                continue;
            }
            for j in 0..item.subs.len() {
                rows.push(self.row_view(s, k, fault, layer, i, j, units));
            }
        }
        let unit = units_label(units);
        let total = string_from_value(&PCB_IU_SCALE, units, self.thickness(units) as f64, true, EdaDataType::Distance);
        let adjust = match &self.adjust {
            None => Button::new("Adjust Dielectric Thickness").variant(ButtonVariant::Ghost).on_press(open_adjust).build(k),
            Some(edit) => row()
                .gap(8.0)
                .items_center()
                .child(text(self.adjust_title(units)).font(ty::LABEL).color(c.ink))
                .child(unit_input(k, edit, "stackup-adjust".into(), false, THICKNESS_W, unit, |s: &mut State| draft(s).adjust.as_mut().expect("the adjust field is open")))
                .child(Button::new("Apply adjustment").variant(ButtonVariant::Ghost).on_press(apply_adjust).build(k))
                .child(Button::new("Cancel").variant(ButtonVariant::Neutral).on_press(|s: &mut State| draft(s).adjust = None).build(k)),
        };
        col()
            .gap(10.0)
            .child(
                row()
                    .gap(16.0)
                    .items_center()
                    .child(row().gap(8.0).items_center().child(text("Copper layers:").font(ty::LABEL).color(c.ink)).child(copper))
                    .child(impedance)
                    .child(add)
                    .child(remove),
            )
            .child(col().gap(2.0).child(header).children(rows))
            .child(
                row()
                    .gap(12.0)
                    .items_center()
                    .child(text("Board thickness from stackup:").font(ty::LABEL).color(c.ink))
                    .child(text(total).font(ty::LABEL).color(c.ink))
                    .child(Button::new("Export to Clipboard").variant(ButtonVariant::Ghost).on_press_tx(|s: &mut State, tx| {
                        if let Some(report) = s.stackup_report() {
                            tx.copy(report);
                        }
                    }).build(k)),
            )
            .child(row().child(adjust))
            .children(self.notice.clone().map(|notice| text(notice).font(ty::LABEL).color(c.warning)))
    }

    fn adjust_title(&self, units: EdaUnits) -> String {
        let min = self.locked_thickness(units);
        if min == 0 {
            "Board thickness".to_owned()
        } else {
            format!("Enter expected board thickness (min value {}):", string_from_value(&PCB_IU_SCALE, units, min as f64, true, EdaDataType::Distance))
        }
    }

    fn locked_thickness(&self, units: EdaUnits) -> i64 {
        self.items
            .iter()
            .filter(|item| self.shown(item) && item.thickness_editable())
            .flat_map(|item| item.subs.iter().map(move |sub| (item, sub)))
            .filter(|(item, sub)| !(item.dielectric() && !sub.locked))
            .map(|(_, sub)| sub.thickness.get(units).ok().flatten().unwrap_or(0))
            .sum()
    }

    fn row_view(&self, s: &State, k: &Kit, fault: Option<&Fault>, layer: &mut Vec<El>, i: usize, j: usize, units: EdaUnits) -> El {
        let c = &s.theme.c;
        let (item, sub) = (&self.items[i], &self.items[i].subs[j]);
        let menu = s.setup.as_ref().and_then(|d| d.menu.clone());
        let is_open = |key: &str| menu.as_deref() == Some(key);
        let invalid = |key: &str| fault.is_some_and(|f| f.field == key);
        let name = if item.dielectric() && item.subs.len() > 1 { format!("{}  ({}/{})", item.name, j + 1, item.subs.len()) } else if let Some(layer) = item.layer.as_deref().and_then(kelvin_engine::pcb::layer::PcbLayerId::name_to_layer) {
            s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).map_or_else(|| layer.standard_name(), |(_, board)| crate::shell::names::layer_name(board, layer))
        } else {
            item.name.clone()
        };
        let kind: El = if item.dielectric() && j == 0 {
            let key = format!("stackup-type-{i}");
            let toggle = key.clone();
            Select::new(key.clone(), &CORE_PREPREG)
                .appearance(SelectAppearance::Field)
                .width(TYPE_W)
                .current(Some(if item.type_name == "core" { "Core" } else { "PrePreg" }))
                .label("Dielectric type")
                .open(is_open(&key))
                .on_toggle(move |s: &mut State| toggle_menu(s, &toggle))
                .on_close(|s: &mut State| dialog(s).menu = None)
                .on_choose(move |s: &mut State, picked, _| {
                    dialog(s).menu = None;
                    draft(s).items[i].type_name = if picked == "Core" { "core" } else { "prepreg" }.to_owned();
                })
                .build(k, layer)
        } else if item.dielectric() {
            el()
        } else {
            let shown = if item.type_name == "copper" { "Copper".to_owned() } else { item.type_name.clone() };
            Cut::Tail.text(shown).font(ty::LABEL).color(c.ink).max_lines(1)
        };
        let hint = super::hint_kit(s);
        let material: El = if item.material_editable() {
            let list = self.materials(&item.kind);
            let labels: Vec<String> = list.iter().map(|(label, ..)| label.clone()).collect();
            let details: Vec<Option<String>> = list.iter().map(|(_, _, eps, loss)| Some(format!("{}  {}", ui_double_2_str(*eps), ui_double_2_str(*loss)))).collect();
            let key = format!("stackup-material-{i}-{j}");
            let toggle = key.clone();
            let material_kit = if sub.material.text == NOT_SPECIFIED { hint } else { k };
            let field = input(material_kit, &sub.material, format!("stackup-material-text-{i}-{j}"), false, MATERIAL_W, move |s: &mut State| &mut draft(s).items[i].subs[j].material);
            let pick = Select::new(key.clone(), &labels)
                .details(&details)
                .width(PICK_W)
                .current(None)
                .label("Choose a material")
                .open(is_open(&key))
                .on_toggle(move |s: &mut State| toggle_menu(s, &toggle))
                .on_close(|s: &mut State| dialog(s).menu = None)
                .on_choose(move |s: &mut State, picked, _| {
                    dialog(s).menu = None;
                    let d = draft(s);
                    if let Some((_, name, eps, loss)) = d.materials(&d.items[i].kind).into_iter().find(|(label, ..)| label == picked) {
                        choose_material(d, i, j, &name, eps, loss);
                    }
                })
                .build(k, layer);
            row().gap(2.0).items_center().child(field).child(cell(PICK_W, pick))
        } else {
            el()
        };
        let thickness: El = if item.thickness_editable() {
            let key = format!("stackup-thickness-{i}-{j}");
            unit_input(k, &sub.thickness.edit, key.clone(), invalid(&key), THICKNESS_W, units_label(units), move |s: &mut State| &mut draft(s).items[i].subs[j].thickness.edit)
        } else {
            el()
        };
        let lock: El = if item.dielectric() {
            Checkbox::new(sub.locked)
                .label(format!("Lock the thickness of {name}"))
                .hide_label()
                .on_toggle(move |s: &mut State| {
                    let sub = &mut draft(s).items[i].subs[j];
                    sub.locked = !sub.locked;
                })
                .build(k)
        } else {
            el()
        };
        let chip = el().size(ICON_W, ICON_W).radius(radius::MARK).border(0.5, c.edge).fill(swatch(item, sub));
        let color: El = if item.material_editable() {
            let list = item.colors();
            let user = sub.color.starts_with('#');
            let mut labels: Vec<String> = list.iter().map(|name| (*name).to_owned()).collect();
            if user {
                *labels.last_mut().expect("a colour list ends with User defined") = sub.color.clone();
            }
            let current = if user {
                sub.color.clone()
            } else {
                list.iter().find(|name| **name == sub.color).map_or(NOT_SPECIFIED.to_owned(), |name| (*name).to_owned())
            };
            let key = format!("stackup-color-{i}-{j}");
            let toggle = key.clone();
            let default_user = item.default_user_color();
            let last = labels.len() - 1;
            let chosen = labels.clone();
            let unspecified = current == NOT_SPECIFIED;
            let select = Select::new(key.clone(), &labels)
                .appearance(SelectAppearance::Field)
                .width(COLOR_W)
                .current((!unspecified).then_some(current.as_str()))
                .placeholder(NOT_SPECIFIED)
                .label("Color")
                .open(is_open(&key))
                .on_toggle(move |s: &mut State| toggle_menu(s, &toggle))
                .on_close(|s: &mut State| dialog(s).menu = None)
                .on_choose(move |s: &mut State, picked, _| {
                    dialog(s).menu = None;
                    let index = chosen.iter().position(|label| label == picked).unwrap_or(0);
                    let sub = &mut draft(s).items[i].subs[j];
                    if index == last {
                        let current = if sub.color.starts_with('#') { sub.color.clone() } else { default_user.to_owned() };
                        s.press_stackup_user_color(i, j, &current, default_user);
                    } else {
                        sub.color = picked.to_owned();
                    }
                })
                .build(if unspecified && !is_open(&key) { hint } else { k }, layer)
                .help_when_truncated(current);
            row().items_center().gap(GAP).child(chip).child(select)
        } else {
            let name = if item.kind == "copper" { "Copper" } else { "Solder paste" };
            row().items_center().gap(GAP).child(chip).child(text(name).font(ty::LABEL).color(c.ink))
        };
        let numbers: Vec<El> = if item.has_epsilon() {
            let eps_key = format!("stackup-epsilon-{i}-{j}");
            let loss_key = format!("stackup-loss-{i}-{j}");
            vec![
                input(k, &sub.epsilon, eps_key.clone(), invalid(&eps_key), NUMBER_W, move |s: &mut State| &mut draft(s).items[i].subs[j].epsilon),
                input(k, &sub.loss, loss_key.clone(), invalid(&loss_key), NUMBER_W, move |s: &mut State| &mut draft(s).items[i].subs[j].loss),
            ]
        } else {
            vec![]
        };
        row()
            .gap(GAP)
            .items_center()
            .child(cell(LAYER_W, Cut::Middle.text(name).font(ty::LABEL).color(c.ink).max_lines(1)))
            .child(cell(TYPE_W, kind))
            .child(cell(MATERIAL_CELL, material))
            .child(cell(THICKNESS_W, thickness))
            .child(cell(LOCK_W, lock).justify_center())
            .child(cell(COLOR_CELL, color))
            .children(numbers)
    }
}

fn cell(width: f32, content: El) -> El {
    row().w(width).min_w(width).items_center().child(content)
}

fn empty_sub(units: EdaUnits) -> Sub {
    Sub {
        material: TextEdit::new(NOT_SPECIFIED),
        thickness: Length::new(Some(0), units),
        locked: false,
        color: String::new(),
        epsilon: TextEdit::new("1"),
        loss: TextEdit::new("0"),
    }
}

fn choose_material(d: &mut Draft, i: usize, j: usize, name: &str, epsilon: f64, loss: f64) {
    let item = &mut d.items[i];
    let dielectric = item.dielectric();
    let has_epsilon = item.has_epsilon();
    let sub = &mut item.subs[j];
    sub.material = TextEdit::new(name);
    if dielectric && !sub.color.starts_with('#') {
        sub.color = match name {
            "PTFE" | "Teflon" => "PTFE natural",
            "Polyimide" | "Kapton" => "Polyimide",
            "Al" => "Aluminum",
            _ => "FR4 natural",
        }
        .to_owned();
    }
    if has_epsilon {
        sub.epsilon = TextEdit::new(&ui_double_2_str(epsilon));
        sub.loss = TextEdit::new(&ui_double_2_str(loss));
    }
}

fn open_adjust(s: &mut State) {
    let d = draft(s);
    d.notice = None;
    d.adjust = Some(TextEdit::new(""));
}

fn apply_adjust(s: &mut State) {
    let units = dialog(s).units;
    let d = draft(s);
    let Some(edit) = d.adjust.take() else { return };
    let text = edit.text.clone();
    let mut target = Length::new(None, units);
    target.edit = edit;
    let value = match target.get(units) {
        Ok(Some(value)) => value,
        Ok(None) => {
            d.adjust = Some(rune::TextEdit::new(&text));
            d.notice = Some("Enter a length.".to_owned());
            return;
        }
        Err(message) => {
            d.adjust = Some(rune::TextEdit::new(&text));
            d.notice = Some(message);
            return;
        }
    };
    let min = d.locked_thickness(units);
    if value < min {
        d.notice = Some(format!("Value too small (min value {}).", string_from_value(&PCB_IU_SCALE, units, min as f64, true, EdaDataType::Distance)));
        return;
    }
    let unlocked = d.items.iter().filter(|item| d.shown(item) && item.dielectric()).flat_map(|item| &item.subs).any(|sub| !sub.locked);
    if unlocked {
        d.set_default_layer_widths(value, units);
    } else {
        d.notice = Some("All dielectric thickness layers are locked.".to_owned());
    }
}

fn swatch(item: &Item, sub: &Sub) -> Color {
    let kind = match item.kind.as_str() {
        "copper" => return srgb([220.0, 180.0, 30.0].map(|channel| channel / 255.0)),
        "solderpaste" => return srgb([200.0 / 255.0; 3]),
        "dielectric" => StackupItemType::Dielectric,
        "soldermask" => StackupItemType::SolderMask,
        _ => StackupItemType::Silkscreen,
    };
    let Some([r, g, b, a]) = color_from_stackup(kind, &sub.color) else { return Color::TRANSPARENT };
    srgb([r, g, b]).alpha(a)
}
