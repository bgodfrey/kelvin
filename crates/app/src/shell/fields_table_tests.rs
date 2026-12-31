
use super::State;
use crate::fields_table::table;


fn opened_pic() -> State {
    let mut s = crate::test_ref::pic_schematic();
    s.open_fields_table();
    s
}

fn name_variant(s: &mut State, action: crate::fields_table::VariantAction, text: &str) {
    s.fields_table_variant_begin(action);
    table(s).variants.entry.as_mut().unwrap().input = rune::TextEdit::new(text);
    s.fields_table_variant_commit();
}

#[test]
fn cell_edits_a_pasted_range_and_the_cost_of_the_boards_reach_only_their_rows() {
    use crate::fields_table::VariantAction;
    let mut s = opened_pic();
    let value = table(&mut s).columns.iter().position(|column| column.name == "Value").expect("the table lists Value");
    let before = table(&mut s).rows[0].cells[value].clone();
    name_variant(&mut s, VariantAction::Add, "Assembly B");
    let mut tx = rune::Tx::default();
    s.fields_table_begin(0, value, Some("variant-value"), &mut tx);
    assert!(table(&mut s).cell.is_some(), "a variant is edited through the table");
    s.fields_table_commit(crate::fields_table::Step::Stay, &mut tx);
    assert!(table(&mut s).rows.iter().any(|r| r.cells[value] == "variant-value"), "the table shows the value of the variant");
    s.fields_table_choose_variant(crate::fields_table::DEFAULT_VARIANT);
    assert_eq!(table(&mut s).rows[0].cells[value], before, "the default is unchanged");
    s.fields_table_choose_variant("Assembly B");
    assert!(table(&mut s).rows.iter().any(|r| r.cells[value] == "variant-value"), "the variant keeps its value");
    s.fields_table_history(false);
    assert!(table(&mut s).rows.iter().all(|r| r.cells[value] != "variant-value"), "undo takes the value of the variant back");

    s.fields_table_choose_variant(crate::fields_table::DEFAULT_VARIANT);
    s.fields_table_apply_preset("Grouped By Value");
    let t = table(&mut s);
    let value = t.columns.iter().position(|column| column.name == "Value").unwrap();
    let group = t.rows.iter().position(|row| row.cells[0] == "C6, C7").expect("the demo groups C6 and C7");
    s.fields_table_expand(group, true);
    let values = |s: &mut State| -> Vec<(String, String)> { table(s).rows.iter().map(|row| (row.cells[0].clone(), row.cells[value].clone())).collect() };
    let before = values(&mut s);
    assert_eq!([&before[group + 1].0, &before[group + 2].0], ["C6", "C7"]);
    table(&mut s).active = (group + 1, value);
    s.fields_table_paste("33nF\r\n68nF\r\n");
    let after = values(&mut s);
    let of = |list: &[(String, String)], name: &str| list.iter().find(|(reference, _)| reference == name).map(|(_, value)| value.clone());
    assert_eq!([of(&after, "C6"), of(&after, "C7")], [Some("33nF".to_owned()), Some("68nF".to_owned())]);
    assert_eq!(of(&after, "C9"), of(&before, "C9"), "the cells past the pasted lines keep their value");
    s.fields_table_history(false);
    assert_eq!(values(&mut s), before, "one undo takes the whole paste back");

    let supply = |number: &str, stock: u64| kelvin_engine::fab::parts_order::Supply { number: number.into(), mpn: String::new(), maker: String::new(), package: String::new(), stock, basic: true, prices: vec![(1, 0.5), (10, 0.25)] };
    let wanted = |number: &str| kelvin_engine::parts::jlc::Wanted::Number(kelvin_engine::parts::PartNumber::parse(number).unwrap());
    let call = |command: &str, args: serde_json::Value| kelvin_engine::core::Call { command: command.into(), args };
    let edits = serde_json::json!({ "edits": [{ "reference": "C6", "field": "LCSC", "value": "C11" }, { "reference": "C7", "field": "LCSC", "value": "C11" }, { "reference": "C9", "field": "LCSC", "value": "C22" }] });
    s.engine_apply_all(&[call("symbol.add_field", serde_json::json!({ "name": "LCSC" })), call("symbol.set_fields", edits)]).unwrap();
    assert!(s.fields_table_follow(), "a change made outside the table reaches it");
    for (number, stock) in [("C11", 9), ("C22", 100)] {
        s.workspace.supplies.learn(wanted(number), Some(supply(number, stock)), std::time::SystemTime::now());
    }
    s.workspace.supplies.boards = rune::TextEdit::new("5");
    let supplies = std::mem::take(&mut s.workspace.supplies);
    let cost = table(&mut s).cost(&supplies);
    assert_eq!((cost.total, cost.priced), (10.0 * 0.25 + 5.0 * 0.5, 2), "two of C11 on five boards reach the price of ten, one of C22 does not");

    table(&mut s).settings.insert("include_excluded_from_bom".into(), true.into());
    s.fields_table_load();
    let before = table(&mut s).lines();
    s.engine_apply_all(&[call("symbol.set_fields", serde_json::json!({ "edits": [{ "reference": "C9", "field": "${EXCLUDE_FROM_BOM}", "value": "1" }] }))]).unwrap();
    s.fields_table_follow();
    let t = table(&mut s);
    assert!(t.rows.iter().any(|row| row.cells[0] == "C9"), "the row stays in sight");
    assert_eq!((t.lines().out, t.lines().all, t.cost(&supplies).total), (before.out + 1, before.all - 1, 2.5), "a symbol that the export leaves out is not counted and costs nothing");

    let found = |s: &mut State, words: &str| -> Vec<String> {
        table(s).find = rune::TextEdit::new(words);
        s.fields_table_find();
        table(s).rows.iter().filter(|row| row.place != crate::fields_table::Place::Child).map(|row| row.cells[0].clone()).collect()
    };
    assert_eq!(found(&mut s, "bat43"), ["D2-D7, D11"], "a value is found without its case");
    assert_eq!(found(&mut s, "d4"), ["D2-D7, D11"], "a reference inside a range is found");
    assert_eq!(found(&mut s, "led green"), ["D9"], "every word has to be there, in any field");
    assert_eq!(found(&mut s, "c22"), ["C9"], "a field without a column is found");

    found(&mut s, "");
    let mut faults = Vec::new();
    let field = table(&mut s).columns.iter().position(|column| column.name == "Datasheet").unwrap();
    let place = |s: &mut State, name: &str| table(s).rows.iter().position(|row| row.cells[0] == name).unwrap_or_else(|| panic!("{name} has a row"));
    let of = |s: &mut State, name: &str| {
        let row = place(s, name);
        table(s).rows[row].cells[field].clone()
    };
    let group = place(&mut s, "Q2, Q3");
    s.fields_table_expand(group, true);
    table(&mut s).anchor = None;
    table(&mut s).active = (group, field);
    s.fields_table_paste("a");
    s.fields_table_paste("b\na\nc\n");
    if [of(&mut s, "Q2"), of(&mut s, "Q3")] != ["a", "c"] {
        faults.push("a pasted value that a symbol already had is lost to the group above it");
    }
    let first = place(&mut s, "Q2");
    table(&mut s).active = (first, field);
    s.fields_table_paste("\"two\nlines and \"\"quotes\"\"\"\nnext\n");
    if [of(&mut s, "Q2"), of(&mut s, "Q3")] != ["two\nlines and \"quotes\"", "next"] {
        faults.push("a line break inside a pasted cell moves the cells after it to other symbols");
    }
    table(&mut s).anchor = Some((first + 1, field));
    let copied = table(&mut s).range_text();
    s.fields_table_paste(&copied);
    if table(&mut s).range_text() != copied || of(&mut s, "Q3") != "next" {
        faults.push("a copied range does not paste back as it was");
    }
    table(&mut s).anchor = None;
    s.fields_table_begin(first, field, Some("typed"), &mut tx);
    crate::fields_table::keys::takes(&mut s, crate::shell::keymap::Action::Save);
    if of(&mut s, "Q2") != "typed" {
        faults.push("Save leaves out the text of the open cell");
    }

    let lost = |s: &mut State| table(s).cell.is_some() || of(s, "Q2") != "open";
    for (name, press) in [("Sort", (|s| s.fields_table_sort(0)) as fn(&mut State)), ("Search", |s| { table(s).find = rune::TextEdit::new("bat43"); s.fields_table_find(); }), ("Export", |s| s.fields_table_tab(crate::fields_table::Tab::Export)), ("Variant", |s| s.fields_table_choose_variant("Assembly B"))] {
        let row = place(&mut s, "Q2");
        s.fields_table_begin(row, field, Some("open"), &mut tx);
        press(&mut s);
        s.fields_table_tab(crate::fields_table::Tab::Edit);
        found(&mut s, "");
        s.fields_table_choose_variant(crate::fields_table::DEFAULT_VARIANT);
        if lost(&mut s) {
            faults.push(match name { "Sort" => "sorting drops the text of the open cell", "Search" => "a search gives the text of the open cell to another symbol, or drops it", "Export" => "Export drops the text of the open cell", _ => "choosing a variant drops the text of the open cell" });
        }
        let row = place(&mut s, "Q2");
        s.fields_table_begin(row, field, Some("typed"), &mut tx);
        s.fields_table_commit(crate::fields_table::Step::Stay, &mut tx);
    }
    let row = place(&mut s, "Q2");
    table(&mut s).active = (row, field);
    s.engine_apply(call("symbol.set_fields", serde_json::json!({ "edits": [{ "reference": "R10", "field": "Value", "value": "22K" }] }))).unwrap();
    s.fields_table_follow();
    let row = table(&mut s).active.0;
    if table(&mut s).rows[row].cells[0] != "Q2" {
        faults.push("an edit made elsewhere moves the active cell to another symbol");
    }

    let sheet = s.engine.as_ref().unwrap().design().schematic().screens[0].screen.items.iter().find(|item| matches!(item, kelvin_engine::sch::screen::SchItem::Sheet(_))).map(|item| item.uuid().to_string()).unwrap();
    s.engine_apply(call("item.set", serde_json::json!({ "id": sheet, "property": "Do not Populate", "value": true }))).unwrap();
    s.engine_apply_all(&[call("symbol.set_fields", serde_json::json!({ "edits": [{ "reference": "C6", "field": "LCSC", "value": "" }, { "reference": "C9", "field": "Value", "value": "100nF" }, { "reference": "C9", "field": "${EXCLUDE_FROM_BOM}", "value": "0" }, { "reference": "C9", "field": "${DNP}", "value": "1" }] }))]).unwrap();
    s.fields_table_follow();
    let dnp = table(&mut s).columns.iter().position(|column| column.name == "${DNP}").unwrap();
    table(&mut s).columns[dnp].group_by = false;
    s.fields_table_load();
    let group = place(&mut s, "C6, C7, C9");
    table(&mut s).anchor = None;
    table(&mut s).active = (group, dnp);
    s.fields_table_paste("0");
    let counted = |s: &mut State| {
        let row = place(s, "C6, C7, C9");
        let row = &table(s).rows[row];
        (row.populated, row.dnp, row.cells[dnp].clone())
    };
    let shown = counted(&mut s);
    let cost = table(&mut s).cost(&supplies);
    s.fields_table_load();
    if shown != counted(&mut s) {
        faults.push("an edit of a group counts the symbols that their sheet marks as not populated");
    }
    if cost.priced != 1 {
        faults.push("a symbol that is not populated and has no part number hides the cost of its group");
    }
    let loose: Vec<String> = ["R9", "R10"].iter().map(|name| { let row = table(&mut s).rows.iter().flat_map(|row| &row.members).find(|member| member.reference == *name).unwrap(); row.id.clone() }).collect();
    s.engine_apply_all(&loose.iter().map(|id| call("item.set", serde_json::json!({ "id": id, "property": "Reference", "value": "R?" }))).collect::<Vec<_>>()).unwrap();
    s.fields_table_follow();
    s.fields_table_group_symbols();
    let row = place(&mut s, "R?");
    s.fields_table_begin(row, field, Some("one"), &mut tx);
    s.fields_table_commit(crate::fields_table::Step::Stay, &mut tx);
    if table(&mut s).cell.is_none() {
        faults.push("an edit of a symbol without a number changes every symbol without a number");
    }
    s.fields_table_cancel(&mut tx);
    s.engine_apply(call("item.set", serde_json::json!({ "id": loose[1], "property": "Do not Populate", "value": true }))).unwrap();
    if table(&mut s).includes_dnp() {
        s.fields_table_include(true);
    }
    let row = place(&mut s, "R?");
    s.fields_table_begin(row, field, Some("two"), &mut tx);
    s.fields_table_commit(crate::fields_table::Step::Stay, &mut tx);
    if table(&mut s).cell.is_none() {
        faults.push("an edit of a symbol without a number changes one that the table hides");
    }
    s.fields_table_cancel(&mut tx);
    s.engine_apply(call("item.set", serde_json::json!({ "id": loose[0], "property": "Value", "value": "alone" }))).unwrap();
    s.fields_table_follow();
    s.fields_table_include(true);
    s.fields_table_group_symbols();
    s.fields_table_sort(0);
    let group = table(&mut s).rows.iter().position(|row| row.group() && row.cells[0] != "R?").expect("a group");
    s.fields_table_expand(group, false);
    let value = table(&mut s).columns.iter().position(|column| column.name == "Value").unwrap();
    let loose = table(&mut s).rows.iter().position(|row| row.cells[value] == "alone").expect("the symbol without a number has its own row");
    assert!(group < loose, "the group stands above the symbol without a number");
    s.fields_table_begin(loose, field, Some("kept"), &mut tx);
    s.fields_table_expand(group, true);
    let at = table(&mut s).cell.map(|(row, _)| table(&mut s).rows[row].cells[value].clone());
    if at.is_some_and(|value| value != "alone") {
        faults.push("opening a group moves a refused cell to another symbol");
    }
    s.fields_table_cancel(&mut tx);

    s.fields_table_expand(group, true);
    let symbols = |s: &mut State| table(s).rows[group + 1..group + 4].iter().map(|row| row.cells[field].clone()).collect::<Vec<_>>();
    let next = symbols(&mut s)[2].clone();
    (table(&mut s).active, table(&mut s).anchor) = ((group + 2, field), Some((group + 1, field)));
    s.fields_table_paste("1\n2\n3");
    if symbols(&mut s) != ["1", "2", next.as_str()] {
        faults.push("a paste runs past the selected cells");
    }
    s.fields_table_paste_content(&rune::ClipboardContent::new("").with_html("<img>"));
    if symbols(&mut s)[..2] != ["1", "2"] {
        faults.push("pasting a picture empties the selected cells");
    }
    if !crate::fields_table::keys::takes(&mut s, crate::shell::keymap::Action::Paste) || s.fields_table.is_none() {
        faults.push("Edit > Paste leaves the table and pastes onto the schematic");
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}
