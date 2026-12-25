// Port of KiCad 10.0.8 pcbnew/dialogs/panel_assign_component_classes.cpp.

use crate::shell::chrome::Cut;
use rune::{El, TextEdit, col, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Checkbox, IconButton, IconButtonVariant, Kit, SegmentedControl, Select};
use serde_json::{Value, json};

use super::fields::{input, unit_input};
use super::{Body, Fault, body_mut, dialog, toggle_menu};
use crate::shell::{State, icons};
use crate::theme::{Colors, radius, text as ty};

const TYPES: [(&str, &str, &str, Option<&str>); 7] = [
    ("REFERENCE", "Add Reference Condition", "Reference:", None),
    ("FOOTPRINT", "Add Footprint Condition", "Footprint:", None),
    ("SIDE", "Add Side Condition", "Side:", None),
    ("ROTATION", "Add Rotation Condition", "Rotation:", None),
    ("FOOTPRINT_FIELD", "Add Footprint Field Value Condition", "Footprint field:", Some("Field value:")),
    ("SHEET_NAME", "Add Sheet Condition", "Sheet name:", None),
    ("CUSTOM", "Add Custom Expression Condition", "Custom:", None),
];
const SIDES: [&str; 3] = ["Any", "Front", "Back"];
const TITLE_W: f32 = 120.0;
const FIELD_W: f32 = 240.0;

pub struct Condition {
    ty: usize,
    primary: TextEdit,
    secondary: TextEdit,
}

pub struct Assignment {
    class: TextEdit,
    match_all: bool,
    conditions: Vec<Condition>,
}

pub struct Draft {
    sheets: bool,
    pub assignments: Vec<Assignment>,
}

fn draft(s: &mut State) -> &mut Draft {
    match body_mut(s) {
        Body::ComponentClasses(d) => d,
        _ => unreachable!("the current page is Component Classes"),
    }
}

fn type_index(name: &str) -> usize {
    TYPES.iter().position(|(ty, ..)| *ty == name).unwrap_or(0)
}

impl Draft {
    pub(super) fn labels(&self) -> Vec<&str> {
        let mut labels = vec!["Assign component class per sheet", "Custom assignments", "Component class", "Match all", "Match any", "Conditions"];
        for (_, action, name, second) in TYPES {
            labels.extend([action, name]);
            labels.extend(second);
        }
        labels
    }

    pub fn load(value: &Value) -> Draft {
        let text = |v: &Value| TextEdit::new(v.as_str().unwrap_or_default());
        let assignments = value["assignments"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|a| Assignment {
                class: text(&a["component_class"]),
                match_all: a["match_all"].as_bool().unwrap_or(true),
                conditions: a["conditions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|c| Condition { ty: type_index(c["type"].as_str().unwrap_or_default()), primary: text(&c["primary"]), secondary: text(&c["secondary"]) })
                    .collect(),
            })
            .collect();
        Draft { sheets: value["sheet_component_classes"].as_bool().unwrap_or(false), assignments }
    }

    pub fn args(&self) -> Value {
        let assignments: Vec<Value> = self
            .assignments
            .iter()
            .map(|a| {
                let conditions: Vec<Value> = a
                    .conditions
                    .iter()
                    .map(|c| json!({ "type": TYPES[c.ty].0, "primary": c.primary.text, "secondary": c.secondary.text }))
                    .collect();
                json!({ "component_class": a.class.text, "match_all": a.match_all, "conditions": conditions })
            })
            .collect();
        json!({ "sheet_component_classes": self.sheets, "assignments": assignments })
    }

    pub fn view(&self, s: &State, k: &Kit, fault: Option<&Fault>, layer: &mut Vec<El>) -> El {
        let c = &s.theme.c;
        let menu = s.setup.as_ref().and_then(|d| d.menu.clone());
        let cards = self
            .assignments
            .iter()
            .enumerate()
            .map(|(i, assignment)| card(c, k, assignment, i, fault.is_some_and(|f| f.field == format!("assignments[{i}]")), menu.as_deref(), layer));
        col()
            .gap(16.0)
            .child(
                Checkbox::new(self.sheets)
                    .label("Assign component class per sheet")
                    .on_toggle(|s: &mut State| {
                        let d = draft(s);
                        d.sheets = !d.sheets;
                    })
                    .build(k),
            )
            .child(text("Custom Assignments:").font(ty::MICRO).color(c.ink_muted))
            .children(cards)
            .child(row().child(
                Button::new("Add Custom Assignment")
                    .variant(ButtonVariant::Ghost)
                    .on_press(|s: &mut State| {
                        draft(s).assignments.push(Assignment { class: TextEdit::new(""), match_all: true, conditions: Vec::new() });
                    })
                    .build(k),
            ))
    }
}

fn card(c: &Colors, k: &Kit, assignment: &Assignment, i: usize, invalid: bool, menu: Option<&str>, layer: &mut Vec<El>) -> El {
    let class = input(k, &assignment.class, format!("assignments[{i}]"), invalid, FIELD_W, move |s: &mut State| &mut draft(s).assignments[i].class);
    let matching = SegmentedControl::new(&["Match all", "Match any"], Some(usize::from(!assignment.match_all)))
        .label("Conditions")
        .width(Some(200.0))
        .on_pick(move |s: &mut State, picked, _| draft(s).assignments[i].match_all = picked == 0)
        .build(k);
    let remove = IconButton::new(&icons::REMOVE)
        .variant(IconButtonVariant::Ghost)
        .label("Delete row")
        .on_press(move |s: &mut State| {
            draft(s).assignments.remove(i);
        })
        .build(k);
    let conditions = assignment.conditions.iter().enumerate().map(|(j, condition)| condition_row(c, k, condition, i, j));
    let key = format!("component-class-add-{i}");
    let labels: Vec<&str> = TYPES.iter().map(|(_, label, ..)| *label).collect();
    let add = Select::new(&key, &labels)
        .width(260.0)
        .current(None)
        .placeholder("Add Condition")
        .label("Add Condition")
        .open(menu == Some(key.as_str()))
        .on_toggle(move |s: &mut State| toggle_menu(s, &key))
        .on_close(|s: &mut State| dialog(s).menu = None)
        .on_choose(move |s: &mut State, choice, _| {
            dialog(s).menu = None;
            let ty = TYPES.iter().position(|(_, label, ..)| *label == choice).unwrap_or(0);
            let first = if matches!(TYPES[ty].0, "SIDE" | "ROTATION") { "Any" } else { "" };
            draft(s).assignments[i].conditions.push(Condition { ty, primary: TextEdit::new(first), secondary: TextEdit::new("") });
        })
        .build(k, layer);
    col()
        .key(format!("component-class-{i}"))
        .gap(8.0)
        .padding(12.0)
        .radius(radius::ROW)
        .border(0.5, c.rule)
        .child(row().gap(8.0).items_center().child(text("Component class:").font(ty::LABEL).color(c.ink).w(TITLE_W)).child(class).child(spacer()).child(remove))
        .child(row().gap(8.0).items_center().child(spacer().w(TITLE_W)).child(matching))
        .children(conditions)
        .child(row().gap(8.0).child(spacer().w(TITLE_W)).child(add))
}

fn condition_row(c: &Colors, k: &Kit, condition: &Condition, i: usize, j: usize) -> El {
    let (name, _, title, second) = TYPES[condition.ty];
    let first: El = if name == "SIDE" {
        let current = SIDES.iter().position(|side| *side == condition.primary.text);
        SegmentedControl::new(&SIDES, current)
            .label("Side")
            .width(Some(FIELD_W))
            .on_pick(move |s: &mut State, picked, _| draft(s).assignments[i].conditions[j].primary = TextEdit::new(SIDES[picked]))
            .build(k)
    } else if name == "ROTATION" {
        unit_input(k, &condition.primary, format!("assignments[{i}].conditions[{j}].primary"), false, FIELD_W, "°", move |s: &mut State| {
            &mut draft(s).assignments[i].conditions[j].primary
        })
    } else {
        input(k, &condition.primary, format!("assignments[{i}].conditions[{j}].primary"), false, FIELD_W, move |s: &mut State| {
            &mut draft(s).assignments[i].conditions[j].primary
        })
    };
    let remove = IconButton::new(&icons::REMOVE)
        .variant(IconButtonVariant::Ghost)
        .label("Delete row")
        .on_press(move |s: &mut State| {
            draft(s).assignments[i].conditions.remove(j);
        })
        .build(k);
    let mut line = row().gap(8.0).items_center().child(Cut::Tail.text(title).font(ty::LABEL).color(c.ink).w(TITLE_W).max_lines(1)).child(first);
    if let Some(second) = second {
        line = line.child(text(second).font(ty::LABEL).color(c.ink)).child(input(
            k,
            &condition.secondary,
            format!("assignments[{i}].conditions[{j}].secondary"),
            false,
            FIELD_W / 2.0,
            move |s: &mut State| &mut draft(s).assignments[i].conditions[j].secondary,
        ));
    }
    line.child(spacer()).child(remove)
}

