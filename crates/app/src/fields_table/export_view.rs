// Port of KiCad 10.0.8 eeschema/dialogs/dialog_symbol_fields_table_base.cpp, the Export tab: the format controls, the output file and the preview of the dialog in Kelvin's look.

use std::borrow::Cow;

use rune::{El, GrowthSpec, col, el, row, text};
use rune_kit::{Checkbox, TextInput};

use super::export::Tab;
use super::panel::{Kind, PresetList, presets};
use super::{FieldsTable, table};
use crate::cells::ROW_H;
use crate::shell::{State, icons};
use crate::shell::chrome::{Cut, Weight, button, button_if, group_label, icon_button};
use crate::theme::{Colors, space, text as ty};

const LINE_H: f32 = 18.0;
const NAME_BESIDE_MEANING: usize = 10;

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

fn delimiter(s: &State, t: &FieldsTable, name: &str, message: &str, key: &'static str, edit: &rune::TextEdit, access: fn(&mut State) -> &mut rune::TextEdit) -> El {
    let c = &s.theme.c;
    let name = s.tr_as(name, message);
    let shown = name.trim_end_matches(" delimiter");
    let meaning = s.tr(delimiter_name(&edit.text));
    let beside = shown.chars().count() <= NAME_BESIDE_MEANING;
    let input = TextInput::new(edit)
        .width(Some(48.0))
        .label(name)
        .text_style(ty::LABEL)
        .height(ROW_H)
        .on_edit(move |s: &mut State| access(s))
        .on_change(|s: &mut State, _| s.fields_table_preview())
        .build(&t.kit)
        .key(key);
    let input = if beside { input } else { input.help(meaning) };
    row().gap(8.0).items_center().px(space::ROW_PAD).child(Cut::Tail.text(shown).font(ty::LABEL).color(c.ink_muted).grow(1.0).min_w(0.0)).children(beside.then(|| text(meaning).font(ty::LABEL).color(c.ink))).child(input)
}

fn keep(t: &FieldsTable, c: &Colors, name: &str, key: &'static str, on: bool, flip: fn(&mut State)) -> El {
    let check = Checkbox::new(on).on_toggle(flip).build(&t.kit).key(key).label(name);
    row().h(ROW_H).px(space::ROW_PAD).gap(8.0).items_center().child(check).child(Cut::Middle.text(name).font(ty::LABEL).color(c.ink).grow(1.0).min_w(0.0))
}

pub fn side(s: &State, t: &FieldsTable) -> El {
    let c = &s.theme.c;
    let e = &t.export;
    let list = PresetList { kind: Kind::Format, presets: &e.presets, current: e.current_preset(), naming: e.naming.as_ref(), error: e.preset_error.as_ref() };
    col().px(space::STRIP_PAD)
        .child(group_label(c, s.tr_as("Format presets", "Format presets:")))
        .child(presets(s, t, &list))
        .child(group_label(c, s.tr("Delimiters")))
        .child(
            col().gap(6.0)
                .child(delimiter(s, t, "Field delimiter", "Field delimiter:", "fields-delimiter-field", &e.field, |s| &mut table(s).export.field))
                .child(delimiter(s, t, "String delimiter", "String delimiter:", "fields-delimiter-string", &e.string, |s| &mut table(s).export.string))
                .child(delimiter(s, t, "Reference delimiter", "Reference delimiter:", "fields-delimiter-reference", &e.reference, |s| &mut table(s).export.reference))
                .child(delimiter(s, t, "Range delimiter", "Range delimiter:", "fields-delimiter-range", &e.range, |s| &mut table(s).export.range)),
        )
        .child(
            col().pt(8.0)
                .child(keep(t, c, s.tr("Keep tabs"), "fields-keep-tabs", e.keep_tabs, |s| {
                    let t = table(s);
                    t.export.keep_tabs = !t.export.keep_tabs;
                    s.fields_table_preview();
                }))
                .child(keep(t, c, s.tr("Keep line breaks"), "fields-keep-breaks", e.keep_line_breaks, |s| {
                    let t = table(s);
                    t.export.keep_line_breaks = !t.export.keep_line_breaks;
                    s.fields_table_preview();
                })),
        )
        .child(text(s.tr("A tab is typed as \\t.")).font(ty::MICRO).color(c.ink_muted).px(space::ROW_PAD).py(space::ROW_PAD))
}

fn preview_key(_s: &State, i: usize) -> Cow<'_, str> {
    Cow::Owned(format!("fields-preview-{i}"))
}

fn preview_line(s: &State, i: usize) -> El {
    let Some(t) = s.fields_table.as_ref() else { return el() };
    let line = t.export.preview.lines().nth(i).unwrap_or_default();
    row().h(LINE_H).px(space::EDGE).items_center().child(Cut::Tail.text(line).font(ty::MONO).color(s.theme.c.ink).grow(1.0).min_w(0.0))
}

pub fn tools(s: &State, t: &FieldsTable, c: &Colors) -> El {
    let k = &t.kit;
    let output = TextInput::new(&t.export.output)
        .width(None)
        .label(s.tr("Output file"))
        .placeholder(s.tr("Path of the file to write"))
        .text_style(ty::LABEL)
        .height(ROW_H)
        .on_edit(|s: &mut State| &mut table(s).export.output)
        .on_submit(|s: &mut State, _| s.fields_table_export())
        .build(k)
        .key("fields-output");
    let back = icon_button(c, "fields-tab-edit".into(), &icons::BACK, space::ICON_BUTTON, false).role("button").label(s.tr("Back to the table")).help(s.tr("Back to the table")).on_press(|s: &mut State| s.fields_table_tab(Tab::Edit));
    let browse = button(&s.theme.kit, "fields-browse", s.tr("Browse..."), Weight::Secondary).help(s.tr("Choose the file to write.")).on_press_tx(|s: &mut State, tx| s.fields_table_browse(tx));
    let write = button_if(&s.theme.kit, "fields-export", s.tr("Export"), Weight::Primary, !t.export.preview.is_empty()).help(s.tr("Write the text below to the output file.")).on_press(|s: &mut State| s.fields_table_export());
    row().grow(1.0).gap(space::BUTTON_GAP).items_center().child(back).child(text(s.tr("Export to")).font(ty::LABEL).color(c.ink_muted)).child(output.grow(1.0).min_w(0.0)).child(browse).child(write)
}

pub fn body(s: &State, t: &FieldsTable) -> El {
    let c = &s.theme.c;
    let lines = t.export.preview.lines().count();
    if lines == 0 {
        return col().grow(1.0).center().gap(4.0).child(text(s.tr("Nothing to export")).font(ty::BODY_STRONG).color(c.ink)).child(text(s.tr("The table has no row. Go back and change the view.")).font(ty::LABEL).color(c.ink_muted));
    }
    let rows = col().key("fields-preview-rows").growth(GrowthSpec::default()).virtual_rows(lines, LINE_H, preview_key, preview_line);
    col().grow(1.0).min_h(0.0).min_w(0.0).py(space::ROW_PAD).role("log").label(s.tr("Preview of the export")).child(crate::shell::chrome::scrolled(col().grow(1.0).min_h(0.0)).child(rows))
}
