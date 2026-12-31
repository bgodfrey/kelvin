use kelvin_engine::core::Call;
use kelvin_engine::sch::screen::SchItem;
use rune::{TextEdit, Tx};
use serde_json::json;

use super::{Column, Step, table};
use crate::shell::{State, View};

fn open_on_sheet(s: &mut State) {
    s.set_view(View::Schematic);
    s.open_fields_table();
}

pub fn open(s: &mut State) {
    open_on_sheet(s);
}

pub fn inherited(s: &mut State) {
    s.set_view(View::Schematic);
    let sheet = match (&s.engine, &s.sheets) {
        (Some(engine), Some(sheets)) => engine
            .design()
            .schematic
            .as_ref()
            .and_then(|schematic| sheets.screen(schematic).items.iter().find(|item| matches!(item, SchItem::Sheet(_))).map(SchItem::uuid)),
        _ => None,
    };
    if let Some(id) = sheet {
        s.engine_apply(Call { command: "item.set".into(), args: json!({ "id": id.to_string(), "property": "Do not Populate", "value": true }) }).expect("scene fields_table inherited: item.set");
    }
    s.open_fields_table();
    if s.fields_table.is_some() {
        table(s).columns.push(Column { name: "${DNP}".into(), label: "DNP".into(), show: true, group_by: false });
        s.fields_table_load();
    }
}

pub fn probe(s: &mut State) {
    s.set_view(View::Schematic);
    s.open_fields_table();
    if s.fields_table.is_none() {
        eprintln!("kelvin: scene set-up symbol-fields-table-probe: the fields table did not open");
        return;
    }
    let current = s.sheets.as_ref().map(|sheets| sheets.entries[sheets.current].path.clone()).unwrap_or_default();
    let (row, column) = {
        let t = table(s);
        t.probe = 1;
        let row = t.rows.iter().position(|row| row.members.first().is_some_and(|member| member.sheet != current)).unwrap_or(0);
        (row, t.active.1)
    };
    s.fields_table_activate(row, column, &mut rune::Tx::default());
    s.fields_table_locate();
}

pub fn variants(s: &mut State) {
    s.set_view(View::Schematic);
    s.open_fields_table();
    if s.fields_table.is_none() {
        eprintln!("kelvin: scene set-up symbol-fields-table-variants: the fields table did not open");
        return;
    }
    for name in ["Without sockets", "Assembly B"] {
        s.fields_table_variant_begin(super::VariantAction::Add);
        table(s).variants.entry.as_mut().expect("a variant is being named").input = rune::TextEdit::new(name);
        s.fields_table_variant_commit();
    }
}

pub fn grouped(s: &mut State) {
    open_on_sheet(s);
    if s.fields_table.is_some() {
        s.fields_table_apply_preset("Grouped By Value");
    }
}

pub fn export(s: &mut State) {
    open_on_sheet(s);
    if s.fields_table.is_some() {
        s.fields_table_tab(super::Tab::Export);
    }
}

pub fn export_tsv(s: &mut State) {
    export(s);
    if s.fields_table.is_some() {
        s.fields_table_apply_format("TSV");
    }
}

pub fn export_naming(s: &mut State) {
    export(s);
    if s.fields_table.is_none() {
        eprintln!("kelvin: scene set-up symbol-fields-table-export-name: the fields table did not open");
        return;
    }
    table(s).export.field = TextEdit::new(";");
    s.fields_table_preview();
    table(s).export.output = TextEdit::new("");
    s.fields_table_export();
}

pub fn preset_naming(s: &mut State) {
    open_on_sheet(s);
    if s.fields_table.is_none() {
        eprintln!("kelvin: scene set-up symbol-fields-table-preset-name: the fields table did not open");
        return;
    }
    s.workspace.supplies.foot.presets = true;
    s.fields_table_apply_preset("Grouped By Value");
    s.fields_table_begin_preset();
    table(s).naming = Some(TextEdit::new("Attributes"));
    s.fields_table_save_preset();
}

pub fn filter(s: &mut State) {
    open_on_sheet(s);
    if s.fields_table.is_none() {
        return;
    }
    table(s).filter = TextEdit::new("R1*");
    s.fields_table_filter();
}

pub fn edit(s: &mut State) {
    open_on_sheet(s);
    let Some(column) = s.fields_table.as_ref().and_then(|t| t.shown().into_iter().find(|(_, c)| c.name == "Value").map(|(at, _)| at)) else { return };
    let mut tx = Tx::default();
    s.fields_table_begin(0, column, None, &mut tx);
}

pub fn edited(s: &mut State) {
    open_on_sheet(s);
    let Some(column) = s.fields_table.as_ref().and_then(|t| t.shown().into_iter().find(|(_, c)| c.name == "Value").map(|(at, _)| at)) else { return };
    let mut tx = Tx::default();
    s.fields_table_begin(0, column, Some("4k7"), &mut tx);
    s.fields_table_commit(Step::Down, &mut tx);
}

pub fn field(s: &mut State) {
    open_on_sheet(s);
    if s.fields_table.is_none() {
        return;
    }
    let mut tx = Tx::default();
    table(s).new_field = Some(TextEdit::new("MPN"));
    s.fields_table_add_field(&mut tx);
    let Some(at) = table(s).columns.iter().position(|c| c.name == "MPN") else { return };
    s.fields_table_select_field(at);
    table(s).new_field = Some(TextEdit::new("MPN"));
    s.fields_table_add_field(&mut tx);
}

pub fn mandatory(s: &mut State) {
    open_on_sheet(s);
    let Some(at) = s.fields_table.as_ref().and_then(|t| t.columns.iter().position(|c| c.name == "Footprint")) else { return };
    s.fields_table_select_field(at);
}

pub fn none(s: &mut State) {
    open_on_sheet(s);
    if s.fields_table.is_none() {
        return;
    }
    table(s).find = TextEdit::new("ZZZ*");
    s.fields_table_find();
}

pub fn generate(s: &mut State) {
    s.set_view(View::Schematic);
    s.generate_bom();
}

pub fn expanded(s: &mut State) {
    grouped(s);
    if s.fields_table.is_none() {
        return;
    }
    s.fields_table_expand_all();
    let t = table(s);
    let value = t.columns.iter().position(|c| c.name == "Value").unwrap_or(0);
    let child = t.rows.iter().position(|row| row.place == super::Place::Child).unwrap_or(0);
    t.active = (child, value);
    t.anchor = Some((child + 1, value));
}

pub fn prices(s: &mut State) {
    grouped(s);
    if s.fields_table.is_none() {
        return;
    }
    let edits: Vec<_> = [("R1", "C900001"), ("R2", "C900001"), ("C1", "C900002")].map(|(reference, number)| json!({ "reference": reference, "field": "LCSC", "value": number })).into();
    let calls = [Call { command: "symbol.add_field".into(), args: json!({ "name": "LCSC" }) }, Call { command: "symbol.set_fields".into(), args: json!({ "edits": edits }) }];
    s.engine_apply_all(&calls).expect("scene bom-prices: the part numbers");
    s.fields_table_load();
    table(s).columns.iter_mut().filter(|column| column.name == "LCSC").for_each(|column| (column.show, column.group_by) = (true, true));
    s.fields_table_load();
    s.workspace.supplies.boards = TextEdit::new("700");
    s.supplies_read();
}

pub fn finding(s: &mut State) {
    grouped(s);
    if s.fields_table.is_none() {
        return;
    }
    table(s).find = TextEdit::new("bat");
    s.fields_table_find();
}
