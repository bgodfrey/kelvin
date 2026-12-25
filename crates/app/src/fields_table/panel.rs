// Port of KiCad 10.0.8 eeschema/dialogs/dialog_symbol_fields_table_base.cpp: the view controls grid (Show, Group by, label), the Add, Rename and Remove Field buttons, and the DNP and BOM items of the menu, as a list that opens its field in place.

use rune::{Color, Cursor, El, Key, col, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Checkbox, ControlSize, IconButton, IconButtonVariant, TextInput};

use super::presets::Preset;
use super::{Column, FieldsTable, table};
use crate::cells::{self, AddField, ROW_H};
use crate::shell::chrome::{Cut, group_label};
use crate::shell::{State, icons};
use crate::theme::{Colors, motion, radius, space, text as ty};

pub const SIDE_W: f32 = 300.0;

fn field_row(t: &FieldsTable, at: usize, column: &Column, c: &Colors) -> El {
    let k = &t.kit;
    let selected = t.selected == Some(at);
    let show = Checkbox::new(column.show)
        .on_toggle(move |s: &mut State| s.fields_table_toggle(at, false))
        .build(k)
        .key(format!("fields-show-{at}"))
        .label(format!("Show {}", column.label));
    let group = Checkbox::new(column.group_by)
        .on_toggle(move |s: &mut State| s.fields_table_toggle(at, true))
        .build(k)
        .key(format!("fields-group-{at}"))
        .label(format!("Group by {}", column.label));
    let name = cells::field_name(format!("fields-field-{at}"), &column.label, c)
        .help(if selected { "Close the field." } else { "Rename, relabel, reorder or remove this field." })
        .on_press(move |s: &mut State| s.fields_table_select_field(at));
    let line = row().h(ROW_H).px(space::ROW_PAD).gap(8.0).items_center().radius(radius::TIP).hover(c.hover).press(c.pressed).child(show).child(name).child(group);
    let body = col().child(line);
    if !selected {
        return body;
    }
    col().mx(4.0).my(2.0).radius(radius::ROW).fill(c.well).child(body).child(detail(t, at, column, c))
}

fn labelled(c: &Colors, name: &str, input: El) -> El {
    row().gap(8.0).items_center().child(text(name.to_owned()).font(ty::LABEL).color(c.ink_muted).w(40.0).shrink()).child(input.grow(1.0).min_w(0.0))
}

fn detail(t: &FieldsTable, at: usize, column: &Column, c: &Colors) -> El {
    let k = &t.kit;
    let user = column.user_field();
    let invalid = t.field_error.is_some();
    let name = TextInput::new(&t.name_edit)
        .width(None)
        .label("Field name")
        .text_style(ty::LABEL)
        .height(ROW_H)
        .disabled(!user)
        .invalid(invalid)
        .on_edit(|s: &mut State| &mut table(s).name_edit)
        .on_submit(|s: &mut State, _| s.fields_table_commit_name())
        .on_key(|s: &mut State, ev: &rune::KeyEvent, _| {
            let t = table(s);
            let revert = ev.key == Key::Escape && (t.field_error.is_some() || t.selected.and_then(|at| t.columns.get(at)).is_some_and(|c| c.name != t.name_edit.text));
            if revert {
                let name = t.selected.and_then(|at| t.columns.get(at)).map(|c| c.name.clone()).unwrap_or_default();
                t.name_edit = rune::TextEdit::new(name);
                t.field_error = None;
            }
            revert
        })
        .build(k)
        .key("fields-name");
    let name = if user {
        name
    } else {
        let reason = if column.mandatory() { "A mandatory field keeps its name." } else { "A generated column has a fixed name." };
        name.help(reason)
    };
    let label = TextInput::new(&t.label_edit)
        .width(None)
        .label("Column label")
        .text_style(ty::LABEL)
        .height(ROW_H)
        .on_edit(|s: &mut State| &mut table(s).label_edit)
        .on_submit(|s: &mut State, _| s.fields_table_commit_label())
        .build(k)
        .key("fields-label");
    let error = t.field_error.as_ref().map(|message| text(message.clone()).font(ty::LABEL).color(c.error).wrap().w_full());
    let last = t.columns.len().saturating_sub(1);
    let up = IconButton::new(&icons::MOVE_UP)
        .variant(IconButtonVariant::Ghost)
        .label("Move up")
        .help("Move the column left")
        .disabled(at == 0)
        .on_press(|s: &mut State| s.fields_table_move_field(false))
        .build(k)
        .key("fields-up");
    let down = IconButton::new(&icons::MOVE_DOWN)
        .variant(IconButtonVariant::Ghost)
        .label("Move down")
        .help("Move the column right")
        .disabled(at >= last)
        .on_press(|s: &mut State| s.fields_table_move_field(true))
        .build(k)
        .key("fields-down");
    let remove = Button::new("Remove")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .icon(&icons::REMOVE)
        .disabled(!user)
        .help(if user { "Every symbol loses this field. Undo brings it back." } else { "Mandatory and generated columns cannot be removed. Untick Show to hide one." })
        .on_press(|s: &mut State| s.fields_table_remove_field())
        .build(k)
        .key("fields-remove");
    col().px(8.0).pb(8.0).gap(6.0).child(labelled(c, "Name", name)).children(error).child(labelled(c, "Label", label)).child(row().gap(2.0).child(up).child(down).child(spacer()).child(remove))
}

fn add_field(t: &FieldsTable, c: &Colors) -> El {
    let add = AddField {
        key: "fields",
        edit: &t.new_field,
        error: t.new_error.as_deref(),
        disabled: t.new_field.text.is_empty(),
        help: "Every symbol gets the field, and the column shows in the table.",
        field: |s| &mut table(s).new_field,
        changed: |s| table(s).new_error = None,
        add: |s, tx| s.fields_table_add_field(tx),
    };
    cells::add_field(&t.kit, add, c)
}

fn include(t: &FieldsTable, c: &Colors) -> El {
    let mode = t.probe;
    let k = &t.kit;
    let dnp = Checkbox::new(t.includes_dnp()).on_toggle(|s: &mut State| s.fields_table_include(true)).build(k).key("fields-include-dnp").label("Include symbols marked Do not populate");
    let bom = Checkbox::new(t.includes_excluded_from_bom())
        .on_toggle(|s: &mut State| s.fields_table_include(false))
        .build(k)
        .key("fields-include-bom")
        .label("Include symbols excluded from the BOM");
    let line = |check: El, name: &str| row().h(ROW_H).px(space::ROW_PAD).gap(8.0).items_center().child(check).child(Cut::Middle.text(name.to_owned()).font(ty::LABEL).color(c.ink).grow(1.0).min_w(0.0));
    let probe = |key: &'static str, label: &'static str, on: bool, value: i32| {
        Checkbox::new(on).on_toggle(move |s: &mut State| s.fields_table_cross_probe(value)).build(k).key(key).label(label)
    };
    col()
        .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
        .child(group_label(c, "Include in the table"))
        .child(line(dnp, "Do not populate (DNP)"))
        .child(line(bom, "Excluded from the BOM"))
        .child(group_label(c, "Cross-probe"))
        .child(line(probe("fields-probe-highlight", "Highlight on cross-probe", mode == 0, 0), "Highlight on canvas"))
        .child(line(probe("fields-probe-select", "Select on cross-probe", mode == 1, 1), "Select on canvas"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bom,
    Format,
}

impl Kind {
    fn apply(self, s: &mut State, name: &str) {
        match self {
            Kind::Bom => s.fields_table_apply_preset(name),
            Kind::Format => s.fields_table_apply_format(name),
        }
    }

    fn begin(self, s: &mut State) {
        match self {
            Kind::Bom => s.fields_table_begin_preset(),
            Kind::Format => s.fields_table_format_begin(),
        }
    }

    fn cancel(self, s: &mut State) {
        match self {
            Kind::Bom => s.fields_table_cancel_preset(),
            Kind::Format => s.fields_table_format_cancel(),
        }
    }

    fn save(self, s: &mut State) {
        match self {
            Kind::Bom => s.fields_table_save_preset(),
            Kind::Format => s.fields_table_format_save(),
        }
    }

    fn delete(self, s: &mut State) {
        match self {
            Kind::Bom => s.fields_table_delete_preset(),
            Kind::Format => s.fields_table_format_delete(),
        }
    }

    fn naming(self, s: &mut State) -> &mut rune::TextEdit {
        let t = table(s);
        match self {
            Kind::Bom => t.naming.as_mut(),
            Kind::Format => t.export.naming.as_mut(),
        }
        .expect("a preset is being named")
    }

    fn key(self) -> &'static str {
        match self {
            Kind::Bom => "fields-preset",
            Kind::Format => "fields-format",
        }
    }

    fn noun(self) -> &'static str {
        match self {
            Kind::Bom => "preset",
            Kind::Format => "format preset",
        }
    }

    fn custom(self) -> &'static str {
        match self {
            Kind::Bom => "Custom view",
            Kind::Format => "Custom format",
        }
    }
}

pub struct PresetList<'a> {
    pub kind: Kind,
    pub title: &'static str,
    pub presets: &'a [Preset],
    pub current: Option<usize>,
    pub naming: Option<&'a rune::TextEdit>,
    pub error: Option<&'a String>,
}

fn preset_row(kind: Kind, at: usize, name: &str, on: bool, c: &Colors) -> El {
    row().key(format!("{}-{at}", kind.key()))
        .h(ROW_H)
        .px(space::ROW_PAD)
        .items_center()
        .radius(radius::ROW)
        .fill(if on { c.accent_wash } else { Color::TRANSPARENT })
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("radio")
        .checked(on)
        .label(name.to_owned())
        .motion(motion::FAST)
        .child(Cut::Middle.text(name.to_owned()).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(if on { c.ink } else { c.ink_muted }).grow(1.0).min_w(0.0))
        .on_press({
            let name = name.to_owned();
            move |s: &mut State| kind.apply(s, &name)
        })
}

pub fn presets(t: &FieldsTable, list: &PresetList, c: &Colors) -> El {
    let (k, kind) = (&t.kit, list.kind);
    let rows = list.presets.iter().enumerate().map(|(at, preset)| preset_row(kind, at, &preset.name, list.current == Some(at), c));
    let rows = crate::shell::chrome::scrolled(col().px(4.0).max_h(ROW_H * 5.0)).children(rows);
    let title = row().h(space::ROW_H).px(space::ROW_PAD).items_center().child(text(list.title).font(ty::MICRO).color(c.ink_muted)).child(spacer()).children(list.current.is_none().then(|| text(kind.custom()).font(ty::MICRO).color(c.ink_muted)));
    let user = list.current.and_then(|at| list.presets.get(at)).is_some_and(|p| !p.read_only);
    let actions = match list.naming {
        None => {
            let save = Button::new("Save as preset…")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Regular)
                .help(format!("Keep this {} in the project under a name.", kind.noun()))
                .on_press(move |s: &mut State| kind.begin(s))
                .build(k)
                .key(format!("{}-save", kind.key()));
            let delete = Button::new("Delete preset")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Regular)
                .icon(&icons::REMOVE)
                .disabled(!user)
                .help(if user { "Undo brings the preset back." } else { "A built-in preset cannot be deleted." })
                .on_press(move |s: &mut State| kind.delete(s))
                .build(k)
                .key(format!("{}-delete", kind.key()));
            row().gap(4.0).child(save).child(spacer()).child(delete)
        }
        Some(edit) => {
            let input = TextInput::new(edit)
                .width(None)
                .label("Preset name")
                .placeholder("Preset name")
                .text_style(ty::LABEL)
                .height(ROW_H)
                .invalid(list.error.is_some())
                .on_edit(move |s: &mut State| kind.naming(s))
                .on_change(move |s: &mut State, _| match kind {
                    Kind::Bom => table(s).preset_error = None,
                    Kind::Format => table(s).export.preset_error = None,
                })
                .on_submit(move |s: &mut State, _| kind.save(s))
                .on_key(move |s: &mut State, ev: &rune::KeyEvent, _| {
                    let cancel = ev.key == Key::Escape;
                    if cancel {
                        kind.cancel(s);
                    }
                    cancel
                })
                .build(k)
                .key(format!("{}-name", kind.key()))
                .autofocus();
            let save = Button::new("Save").control_size(ControlSize::Regular).disabled(edit.text.trim().is_empty()).on_press(move |s: &mut State| kind.save(s)).build(k).key(format!("{}-ok", kind.key()));
            row().gap(6.0).items_center().child(input.grow(1.0).min_w(0.0)).child(save)
        }
    };
    let error = list.error.map(|message| text(message.clone()).font(ty::LABEL).color(c.error).wrap().w_full());
    col().pb(8.0).gap(6.0).child(title).child(rows).child(col().px(space::ROW_PAD).gap(6.0).child(actions).children(error))
}

pub fn controls(t: &FieldsTable, c: &Colors, short: bool) -> El {
    let rows = t.columns.iter().enumerate().map(|(at, column)| field_row(t, at, column, c));
    let fields = col().px(4.0).children(rows);
    let fields = if short { fields } else { crate::shell::chrome::scrolled(fields.grow(1.0).min_h(0.0)) };
    let titles = row().h(space::ROW_H).px(space::ROW_PAD).gap(8.0).items_center().child(text("Show").font(ty::MICRO).color(c.ink_muted)).child(spacer()).child(text("Group by").font(ty::MICRO).color(c.ink_muted));
    col().w(SIDE_W)
        .border_sides([0.0, 0.5, 0.0, 0.0], c.rule)
        .child(presets(t, &PresetList { kind: Kind::Bom, title: "Preset", presets: &t.presets, current: t.current_preset(), naming: t.naming.as_ref(), error: t.preset_error.as_ref() }, c))
        .child(group_label(c, "Fields"))
        .child(titles)
        .child(fields)
        .child(add_field(t, c))
        .child(include(t, c))
}
