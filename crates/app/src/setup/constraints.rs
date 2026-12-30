// Port of KiCad 10.0.8 pcbnew/dialogs/panel_setup_constraints.cpp.

use kelvin_engine::core::setup::{CONSTRAINTS, Constraint, ConstraintKind, check_range, constraint_arg};
use kelvin_engine::libeval::units::EdaUnits;
use rune::{Align, El, col, row, text};
use rune_kit::{Checkbox, IconButton, IconButtonVariant, Kit};
use serde_json::{Map, Value, json};

use super::fields::{INPUT_W, Length, unit_input, labelled, required, units_label};
use super::{Body, Fault, body_mut};
use crate::shell::{State, icons, parts};
use crate::theme::text as ty;

const HIDDEN: &str = "rules.min_groove_width";
const SPOKES: (i64, i64) = (0, 10);

pub enum Field {
    Length(Length),
    Count(i64),
    Flag(bool),
}

pub struct Draft {
    pub fields: Vec<Field>,
}

fn draft(s: &mut State) -> &mut Draft {
    match body_mut(s) {
        Body::Constraints(d) => d,
        _ => unreachable!("the current page is Constraints"),
    }
}

fn all() -> impl Iterator<Item = &'static Constraint> {
    CONSTRAINTS.iter().flat_map(|group| group.fields)
}

pub fn index_of(key: &str) -> usize {
    all().position(|field| field.key == key).expect("a constraint key")
}

impl Draft {
    pub(super) fn preview(&self, units: EdaUnits) -> Option<String> {
        self.fields.iter().zip(all()).find_map(|(field, meta)| match field {
            Field::Length(length) => length.preview(meta.label, units),
            _ => None,
        })
    }

    pub(super) fn labels(&self) -> Vec<&str> {
        CONSTRAINTS.iter().flat_map(|group| {
            std::iter::once(group.title).chain(group.fields.iter().filter(|field| field.key != HIDDEN).map(|field| field.label))
        }).collect()
    }

    pub fn load(value: &Value, units: EdaUnits) -> Draft {
        let fields = all()
            .map(|field| {
                let given = &value[constraint_arg(field.key)];
                match field.kind {
                    ConstraintKind::Length => Field::Length(Length::new(Some(given.as_i64().unwrap_or(0)), units)),
                    ConstraintKind::Count => Field::Count(given.as_i64().unwrap_or(0)),
                    ConstraintKind::Flag => Field::Flag(given.as_bool().unwrap_or(false)),
                }
            })
            .collect();
        Draft { fields }
    }

    pub fn args(&self, units: EdaUnits) -> Result<Value, (String, String)> {
        let mut out = Map::new();
        for (field, value) in all().zip(&self.fields) {
            let name = constraint_arg(field.key);
            let value = match value {
                Field::Length(length) => {
                    let iu = required(length, units, name)?;
                    if let Some(range) = field.range {
                        check_range(field.label, iu, range, units).map_err(|message| (name.to_owned(), message))?;
                    }
                    json!(iu)
                }
                Field::Count(count) => json!(count),
                Field::Flag(flag) => json!(flag),
            };
            out.insert(name.to_owned(), value);
        }
        Ok(Value::Object(out))
    }

    pub fn view(&self, s: &State, k: &Kit, fault: Option<&Fault>, units: EdaUnits) -> El {
        let c = &s.theme.c;
        let mut index = 0;
        let mut groups = Vec::new();
        for group in CONSTRAINTS {
            let mut rows = Vec::new();
            for field in group.fields {
                let i = index;
                index += 1;
                if field.key == HIDDEN {
                    continue;
                }
                let name = constraint_arg(field.key);
                let invalid = fault.is_some_and(|f| f.field == name);
                rows.push(match &self.fields[i] {
                    Field::Length(length) => labelled(
                        c,
                        field.label,
                        unit_input(k, &length.edit, name.to_owned(), invalid, INPUT_W, units_label(units), move |s: &mut State| match &mut draft(s).fields[i] {
                            Field::Length(length) => &mut length.edit,
                            _ => unreachable!("a length field"),
                        }),
                        None,
                    ),
                    Field::Count(count) => labelled(c, field.label, stepper(s, k, *count, i), None),
                    Field::Flag(flag) => Checkbox::new(*flag)
                        .label(field.label)
                        .on_toggle(move |s: &mut State| {
                            if let Field::Flag(flag) = &mut draft(s).fields[i] {
                                *flag = !*flag;
                            }
                        })
                        .build(k),
                });
            }
            groups.push(col().gap(8.0).child(parts::section_heading(c, group.title)).children(rows));
        }
        col().gap(24.0).children(groups)
    }
}

fn stepper(s: &State, k: &Kit, count: i64, i: usize) -> El {
    let step = move |delta: i64| {
        move |s: &mut State| {
            if let Field::Count(count) = &mut draft(s).fields[i] {
                *count = (*count + delta).clamp(SPOKES.0, SPOKES.1);
            }
        }
    };
    row().gap(4.0)
        .items_center()
        .child(IconButton::new(&icons::PANEL_HIDE).variant(IconButtonVariant::Ghost).label("Fewer spokes").disabled(count <= SPOKES.0).on_press(step(-1)).build(k))
        .child(text(count.to_string()).font(ty::FIGURE).color(s.theme.c.ink).w(24.0).align(Align::Center))
        .child(IconButton::new(&icons::ADD).variant(IconButtonVariant::Ghost).label("More spokes").disabled(count >= SPOKES.1).on_press(step(1)).build(k))
}
