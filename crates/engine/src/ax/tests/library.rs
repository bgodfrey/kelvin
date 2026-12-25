use std::path::Path;

use super::*;

fn stock_manager() -> Option<crate::library::LibraryManager> {
    let dir = crate::project::env_vars::stock_data_dir()?;
    Some(crate::library::LibraryManager::new(crate::project::env_vars::Environment::from_process(), None, None, Some(&dir)))
}

fn symbol_block<'a>(text: &'a str, name: &str) -> &'a str {
    let start = text.find(&format!("(symbol \"{name}\"")).expect("the symbol is in the file");
    let mut depth = 0i32;
    let mut quoted = false;
    let mut escaped = false;
    for (at, ch) in text[start..].char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => {
                depth -= 1;
                if depth == 0 {
                    return &text[start..start + at + 1];
                }
            }
            _ => {}
        }
    }
    panic!("the symbol block closes");
}

fn quoted_after(block: &str, from: usize, key: &str) -> String {
    quoted_after_opt(block, from, key).expect("the key is in the pin")
}

fn quoted_after_opt(block: &str, from: usize, key: &str) -> Option<String> {
    let at = from + block[from..].find(key)?;
    let rest = &block[at + key.len()..];
    let open = rest.find('"')?;
    let rest = &rest[open + 1..];
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(next) = chars.next() {
                out.push(next);
            }
        } else if ch == '"' {
            break;
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

fn file_pins(path: &Path, name: &str) -> Vec<(String, String, String)> {
    let text = std::fs::read_to_string(path).unwrap();
    let block = symbol_block(&text, name);
    let mut pins = Vec::new();
    let mut from = 0;
    while let Some(at) = block[from..].find("(pin ") {
        let start = from + at;
        let kind = block[start + 5..].split_whitespace().next().unwrap_or("").to_owned();
        let pin_name = quoted_after(block, start, "(name ");
        let number = quoted_after(block, start, "(number ");
        pins.push((number, if pin_name == "~" { String::new() } else { pin_name }, kind));
        from = start + 5;
    }
    pins.sort_by(|a, b| crate::sch::lib_symbol::str_num_cmp(&a.0, &b.0));
    pins
}

fn card_pins(card: &SymbolCard) -> Vec<(String, String, String)> {
    card.pins.iter().map(|pin| (pin.n.clone(), pin.name.clone(), pin.kind.to_owned())).collect()
}

#[test]
fn symbol_card_lists_the_pins_of_a_stock_symbol_as_its_file_does() {
    let Some(manager) = stock_manager() else { return };
    let dir = crate::project::env_vars::stock_data_dir().unwrap();
    for (lib, name) in [("Device", "R"), ("Connector", "USB_C_Receptacle_PowerOnly_6P")] {
        let id = format!("{lib}:{name}");
        let card = symbol_card(&manager, &id, None).unwrap();
        let want = file_pins(&dir.join("symbols").join(format!("{lib}.kicad_sym")), name);
        assert_eq!(card_pins(&card), want, "{id}");
        assert_eq!(card.pins_more, 0, "{id}");
    }
    let card = symbol_card(&manager, "RF_Module:ESP32-S3-MINI-1", None).unwrap();
    let want = file_pins(&dir.join("symbols").join("RF_Module.kicad_sym"), "ESP32-S3-MINI-1");
    assert!(want.len() > 60, "{}", want.len());
    assert_eq!(card_pins(&card), want[..60].to_vec());
    assert_eq!(card.pins_more, want.len() - 60);
}

#[test]
fn the_largest_stock_symbol_card_fits_its_byte_budget() {
    let Some(manager) = stock_manager() else { return };
    manager.load_all(crate::library::LibraryKind::Symbol);
    let mut largest: Option<(usize, String)> = None;
    for row in manager.chooser_rows(crate::library::LibraryKind::Symbol) {
        if let Ok(library) = manager.symbol_library(&row.nickname) {
            for info in &library.infos {
                if largest.as_ref().is_none_or(|(pins, _)| info.pins > *pins) {
                    largest = Some((info.pins, format!("{}:{}", row.nickname, info.name)));
                }
            }
        }
    }
    let (pins, id) = largest.expect("a stock symbol");
    let card = symbol_card(&manager, &id, None).unwrap();
    let bytes = toon::to_string(&card).len();
    assert!(bytes <= crate::ax::library::SYMBOL_CARD_BYTES, "{id} has {pins} pins; the card is {bytes} bytes");
    assert!(card.pins_more > 0 || card.pins.len() == pins, "{id}");
}

#[test]
fn pick_finds_stock_parts_for_the_needs_we_ask_for() {
    let Some(manager) = stock_manager() else { return };
    let needs: [(&str, &str, &str); 11] = [
        ("cap 100nF 0603", "Device:C", "Capacitor_SMD:C_0603_1608Metric"),
        ("cap 10uF 1206", "Device:C", "Capacitor_SMD:C_1206_3216Metric"),
        ("res 10k 0805", "Device:R", "Resistor_SMD:R_0805_2012Metric"),
        ("res 4k7 0603", "Device:R", "Resistor_SMD:R_0603_1608Metric"),
        ("led red 0603", "Device:LED", "LED_SMD:LED_0603_1608Metric"),
        ("diode 1N4148 sod-123", "Device:D", "Diode_SMD:D_SOD-123"),
        ("ind 10uH 0603", "Device:L", "Inductor_SMD:L_0603_1608Metric"),
        ("hole M2", "Mechanical:MountingHole", "MountingHole:MountingHole_2.2mm_M2"),
        ("hole M3", "Mechanical:MountingHole", "MountingHole:MountingHole_3.2mm_M3"),
        ("button smd", "Switch:SW_Push", ""),
        ("header 1x04", "Connector_Generic:Conn_01x04", "Connector_PinHeader_2.54mm:PinHeader_1x04_P2.54mm_Vertical"),
    ];
    for (need, symbol, footprint) in needs {
        let got = pick(&manager, need).unwrap_or_else(|error| panic!("{need}: {error:?}"));
        assert_eq!(got.symbol, symbol, "{need}");
        assert_eq!(got.footprint, footprint, "{need}");
        assert!(symbol_card(&manager, &got.symbol, None).is_ok(), "{need}");
        if !got.footprint.is_empty() {
            assert!(footprint_card(&manager, &got.footprint).is_ok(), "{need}");
        }
    }
}

#[test]
fn symbol_card_places_each_pin_end_where_the_library_file_does() {
    let Some(manager) = stock_manager() else { return };
    let card = symbol_card(&manager, "Device:R", None).unwrap();
    let ends: Vec<(&str, f64, f64, f64)> = card.pins.iter().map(|pin| (pin.n.as_str(), pin.x_mm, pin.y_mm, pin.length_mm)).collect();
    assert_eq!(ends, [("1", 0.0, 3.81, 1.27), ("2", 0.0, -3.81, 1.27)]);
}

fn text_of(row: &Row, key: &str) -> String {
    match row.0.iter().find(|(name, _)| *name == key).map(|(_, cell)| cell) {
        Some(Cell::Text(text)) => text.clone(),
        Some(Cell::Number(value)) => value.to_string(),
        Some(Cell::Count(value)) => value.to_string(),
        _ => String::new(),
    }
}

fn count_of(row: &Row, key: &str) -> usize {
    text_of(row, key).parse().unwrap_or(0)
}

#[test]
fn pin_find_matches_the_netlist_of_a_demo_schematic() {
    let file = whole_project("pic_programmer");
    let engine = Engine::open(&file).unwrap();
    let netlist = engine.query("schematic.kicad_netlist", &serde_json::json!({})).unwrap();
    let text = netlist["text"].as_str().unwrap_or_default().to_owned();
    let mut want: Vec<(String, String)> = Vec::new();
    let mut current: Option<String> = None;
    let mut from = text.find("(nets").unwrap_or(0);
    while from < text.len() {
        let name_at = text[from..].find("(name ").map(|at| from + at);
        let node_at = text[from..].find("(node").map(|at| from + at);
        match (name_at, node_at) {
            (Some(at), Some(node)) if at < node => {
                let name = quoted_after(&text, at, "(name ");
                current = Some(name.strip_prefix('/').unwrap_or(&name).to_owned());
                from = at + 6;
            }
            (_, Some(node)) => {
                if let Some(net_name) = &current {
                    let reference = quoted_after(&text, node, "(ref ");
                    let pin = quoted_after(&text, node, "(pin ");
                    want.push((format!("{reference}.{pin}"), net_name.clone()));
                }
                from = node + 5;
            }
            _ => break,
        }
    }
    assert!(!want.is_empty(), "the netlist has nets: {}", &text[..text.len().min(300)]);
    let found = engine.ax().find( &Query { kind: Some(Kind::Pin), limit: Some(100000), ..Query::default() }).unwrap();
    let matches = found.matches;
    let mut have: Vec<(String, String)> = found
        .rows
        .iter()
        .map(|row| {
            let raw = text_of(row, "net");
            (text_of(row, "pin"), raw.strip_prefix('/').unwrap_or(&raw).to_owned())
        })
        .collect();
    have.sort();
    want.sort();
    assert_eq!(matches, want.len(), "pin rows and netlist nodes");
    assert_eq!(have, want);
}

#[test]
fn label_sheet_and_field_finds_list_a_demo_schematic() {
    let file = whole_project("pic_programmer");
    let engine = Engine::open(&file).unwrap();
    let labels = engine.ax().find( &Query { kind: Some(Kind::Label), limit: Some(100000), ..Query::default() }).unwrap();
    let in_files: usize = std::fs::read_dir(file.parent().unwrap())
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|extension| extension == "kicad_sch"))
        .map(|entry| std::fs::read_to_string(entry.path()).unwrap().lines().filter(|line| ["(label ", "(global_label ", "(hierarchical_label "].iter().any(|head| line.trim_start().starts_with(head))).count())
        .sum();
    assert_eq!(labels.matches, in_files, "label rows and labels in the files");
    assert!(labels.rows.iter().all(|row| ["local", "global", "hier"].contains(&text_of(row, "scope").as_str())), "{:?}", labels.rows[0]);
    let sheets = engine.ax().find( &Query { kind: Some(Kind::Sheet), ..Query::default() }).unwrap();
    assert_eq!(sheets.matches, sheets.rows.len());
    assert!(sheets.rows.iter().any(|row| count_of(row, "parts") > 0), "{:?}", sheets.rows);
    let fields = engine.ax().find( &Query { kind: Some(Kind::Field), field: Some("Value".into()), limit: Some(100000), ..Query::default() }).unwrap();
    assert!(fields.matches >= 10, "{}", fields.matches);
    assert!(fields.rows.iter().all(|row| text_of(row, "field") == "Value"), "{:?}", fields.rows[0]);
}

#[test]
fn a_missing_item_names_the_nearest_items_of_its_own_library_before_any_other() {
    let Some(manager) = stock_manager() else { return };
    let miss = symbol_card(&manager, "MCU_Microchip_ATmega:ATmega328P-AU", None).unwrap_err();
    assert_eq!(miss.choices.first().map(String::as_str), Some("MCU_Microchip_ATmega:ATmega328P-A"), "{:?}", miss.choices);
    assert!(miss.choices.len() <= 5 && miss.choices.iter().all(|id| id.starts_with("MCU_Microchip_ATmega:")), "{:?}", miss.choices);
    let case = symbol_card(&manager, "MCU_Microchip_ATmega:atmega328p-a", None).unwrap_err();
    assert_eq!(case.choices.first().map(String::as_str), Some("MCU_Microchip_ATmega:ATmega328P-A"), "{:?}", case.choices);
    let typo = footprint_card(&manager, "Resistor_SMD:R_0603_1609Metric").unwrap_err();
    assert_eq!(typo.choices.first().map(String::as_str), Some("Resistor_SMD:R_0603_1608Metric"), "{:?}", typo.choices);
    assert!(symbol_card(&manager, "MCU_Microchip_ATmega:ATmega328P-A", None).is_ok());
}

#[test]
fn a_footprint_search_for_a_symbol_reports_the_filters_and_pad_count_it_applied() {
    let Some(manager) = stock_manager() else { return };
    let found = find_cards(&manager, "footprint", "", 0, 5, Some("Connector:USB_C_Receptacle_PowerOnly_6P")).unwrap();
    assert_eq!(found.total, 4, "{found:?}");
    assert_eq!(found.filter_pins, 7);
    assert!(!found.filters.is_empty() && found.filters.len() <= 4, "{:?}", found.filters);
    assert!(found.hits.iter().all(|hit| hit.id.starts_with("Connector_USB:USB_C_Receptacle")), "{found:?}");
    let plain = find_cards(&manager, "footprint", "resistor", 0, 5, None).unwrap();
    assert!(plain.filters.is_empty() && plain.filter_pins == 0);
}
