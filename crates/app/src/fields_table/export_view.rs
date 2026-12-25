// Port of KiCad 10.0.8 eeschema/dialogs/dialog_symbol_fields_table_base.cpp, the Export tab: the format controls, the output file and the preview of the dialog in Kelvin's look.

use std::borrow::Cow;

use rune::{Color, Cursor, El, GrowthSpec, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Checkbox, ControlSize, TextInput};

use super::export::Tab;
use super::panel::{Kind, PresetList, SIDE_W, presets};
use super::{FieldsTable, table};
use crate::cells::ROW_H;
use crate::shell::State;
use crate::shell::chrome::{Cut, group_label};
use crate::theme::{Colors, motion, radius, space, text as ty};

const LINE_H: f32 = 18.0;
const LABEL_W: f32 = 112.0;
pub const TOOLBAR_H: f32 = 52.0;

fn delimiter_name(text: &str) -> &'static str {
    match text {
        "," => "comma",
        ";" => "semicolon",
        "\\t" | "\t" => "tab",
        "\"" => "double quote",
        "'" => "single quote",
        " " => "space",
        "" => "none",
        _ => "",
    }
}

fn delimiter(t: &FieldsTable, c: &Colors, name: &'static str, key: &'static str, edit: &rune::TextEdit, access: fn(&mut State) -> &mut rune::TextEdit) -> El {
    let input = TextInput::new(edit)
        .width(Some(64.0))
        .label(name)
        .text_style(ty::LABEL)
        .height(ROW_H)
        .on_edit(move |s: &mut State| access(s))
        .on_change(|s: &mut State, _| s.fields_table_preview())
        .build(&t.kit)
        .key(key);
    row().gap(8.0).items_center().px(space::ROW_PAD).child(text(name).font(ty::LABEL).color(c.ink_muted).w(LABEL_W).shrink()).child(text(delimiter_name(&edit.text)).font(ty::LABEL).color(c.ink).w(80.0).shrink()).child(input)
}

fn keep(t: &FieldsTable, c: &Colors, name: &'static str, key: &'static str, on: bool, flip: fn(&mut State)) -> El {
    let check = Checkbox::new(on).on_toggle(flip).build(&t.kit).key(key).label(name);
    row().h(ROW_H).px(space::ROW_PAD).gap(8.0).items_center().child(check).child(Cut::Middle.text(name).font(ty::LABEL).color(c.ink).grow(1.0).min_w(0.0))
}

pub fn side(t: &FieldsTable, c: &Colors) -> El {
    let e = &t.export;
    let list = PresetList { kind: Kind::Format, title: "Format preset", presets: &e.presets, current: e.current_preset(), naming: e.naming.as_ref(), error: e.preset_error.as_ref() };
    col().w(SIDE_W)
        .border_sides([0.0, 0.5, 0.0, 0.0], c.rule)
        .child(presets(t, &list, c))
        .child(group_label(c, "Delimiters"))
        .child(
            col().gap(6.0)
                .child(delimiter(t, c, "Field delimiter", "fields-delimiter-field", &e.field, |s| &mut table(s).export.field))
                .child(delimiter(t, c, "String delimiter", "fields-delimiter-string", &e.string, |s| &mut table(s).export.string))
                .child(delimiter(t, c, "Reference delimiter", "fields-delimiter-reference", &e.reference, |s| &mut table(s).export.reference))
                .child(delimiter(t, c, "Range delimiter", "fields-delimiter-range", &e.range, |s| &mut table(s).export.range)),
        )
        .child(
            col().pt(8.0)
                .child(keep(t, c, "Keep tabs", "fields-keep-tabs", e.keep_tabs, |s| {
                    let t = table(s);
                    t.export.keep_tabs = !t.export.keep_tabs;
                    s.fields_table_preview();
                }))
                .child(keep(t, c, "Keep line breaks", "fields-keep-breaks", e.keep_line_breaks, |s| {
                    let t = table(s);
                    t.export.keep_line_breaks = !t.export.keep_line_breaks;
                    s.fields_table_preview();
                })),
        )
        .child(spacer())
        .child(text("A tab is typed as \\t.").font(ty::MICRO).color(c.ink_muted).px(space::ROW_PAD).pb(8.0))
}

fn preview_key(_s: &State, i: usize) -> Cow<'_, str> {
    Cow::Owned(format!("fields-preview-{i}"))
}

fn preview_line(s: &State, i: usize) -> El {
    let Some(t) = s.fields_table.as_ref() else { return el() };
    let line = t.export.preview.lines().nth(i).unwrap_or_default();
    row().h(LINE_H).px(12.0).items_center().child(Cut::Tail.text(line.to_owned()).font(ty::MONO).color(s.theme.c.ink).grow(1.0).min_w(0.0))
}

pub fn body(t: &FieldsTable, c: &Colors) -> El {
    let output = TextInput::new(&t.export.output)
        .width(None)
        .label("Output file")
        .placeholder("Path of the file to write")
        .text_style(ty::LABEL)
        .height(ROW_H + 4.0)
        .on_edit(|s: &mut State| &mut table(s).export.output)
        .on_submit(|s: &mut State, _| s.fields_table_export())
        .build(&t.kit)
        .key("fields-output");
    let lines = t.export.preview.lines().count();
    let export = Button::new("Export")
        .variant(ButtonVariant::Submit)
        .control_size(ControlSize::Regular)
        .disabled(lines == 0)
        .help("Write the text below to the output file.")
        .on_press(|s: &mut State| s.fields_table_export())
        .build(&t.kit)
        .key("fields-export");
    let toolbar = row().h(TOOLBAR_H).px(16.0).gap(12.0).items_center().border_sides([0.0, 0.0, 0.5, 0.0], c.rule).child(text("Output file").font(ty::LABEL).color(c.ink_muted)).child(output.grow(1.0).min_w(0.0)).child(export);
    let preview = if lines == 0 {
        col().grow(1.0).center().gap(4.0).child(text("Nothing to export").font(ty::BODY_STRONG).color(c.ink)).child(text("The table has no row. Change the view on the Edit tab.").font(ty::LABEL).color(c.ink_muted))
    } else {
        let rows = col().key("fields-preview-rows").growth(GrowthSpec::default()).virtual_rows(lines, LINE_H, preview_key, preview_line);
        col().grow(1.0).min_h(0.0).mx(12.0).my(12.0).radius(radius::ROW).fill(c.well).border(0.5, c.edge).py(6.0).role("log").label("Preview of the export").child(crate::shell::chrome::scrolled(col().grow(1.0).min_h(0.0)).child(rows))
    };
    col().grow(1.0).min_w(0.0).child(toolbar).child(preview)
}

pub fn tabs(t: &FieldsTable, c: &Colors) -> El {
    let tab = |key: &'static str, label: &'static str, which: Tab| {
        let on = t.tab == which;
        row().key(key)
            .h(ROW_H)
            .px(12.0)
            .items_center()
            .radius(radius::ROW)
            .fill(if on { c.accent_wash } else { Color::TRANSPARENT })
            .hover(c.hover).press(c.pressed)
            .cursor(Cursor::Pointer)
            .focusable(true)
            .role("tab")
            .checked(on)
            .label(label)
            .motion(motion::FAST)
            .child(text(label).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(if on { c.ink } else { c.ink_muted }))
            .on_press_tx(move |s: &mut State, tx| {
            tx.instant();
            s.fields_table_tab(which);
        })
    };
    row().gap(4.0).child(tab("fields-tab-edit", "Edit", Tab::Edit)).child(tab("fields-tab-export", "Export", Tab::Export))
}
