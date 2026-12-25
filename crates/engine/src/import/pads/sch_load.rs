// Port of KiCad 10.0.8 eeschema/sch_io/pads/sch_io_pads.cpp: LoadSchematicFile, with the static helpers that it uses.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::io_error::IoError;
use crate::import::common::imported_schematic::imported_schematic;
use crate::drawing_sheet::{PageInfo, PageSizeType};
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::annotate::set_ref;
use crate::sch::common::{HAlign, KiidPath, LibId, VAlign};
use crate::sch::connectivity::items::transform_coordinate;
use crate::sch::field::FieldId;
use crate::sch::format::{ki_round, mils_to_iu};
use crate::sch::hierarchy::{LoadedScreen, Schematic};
use crate::sch::label::{set_spin_style, Label, LabelKind, SpinStyle};
use crate::sch::lib_symbol::{LibItem, LibSymbol, PowerKind};
use crate::sch::screen::{SchItem, Screen};
use crate::sch::sheet::SheetInstance;
use crate::sch::symbol::{
    Symbol, SYM_MIRROR_X, SYM_MIRROR_Y, SYM_ORIENT_0, SYM_ORIENT_180, SYM_ORIENT_270, SYM_ORIENT_90,
};
use crate::sch::transform::symbol_set_orientation;

use super::super::common::sch_screen::append_symbol;
use super::super::common::wx_log::WxLog;
use super::common::generate_deterministic_uuid;
use super::pcb_io_pads::from_utf8;
use super::sch_parser::PadsSchParser;
use super::sch_schematic_builder::PadsSchSchematicBuilder;
use super::sch_symbol_builder::PadsSchSymbolBuilder;
use super::sch_symbol_power::{
    build_kicad_power_symbol, get_kicad_power_symbol_id, get_power_style_from_variant, is_power_symbol,
};
use super::sch_types::{OffPageConnector, ParttypeDef, PartPlacement};

pub struct LoadedSchematic {
    pub schematic: Schematic,
    pub subpart_id_separator: Option<char>,
}

pub(super) struct SheetContext {
    pub screen: usize,
    pub path: KiidPath,
}

fn is_alpha_after(reference: &str, sep_pos: usize) -> bool {
    reference.as_bytes().get(sep_pos + 1).is_some_and(u8::is_ascii_alphabetic)
}

fn separator_position(reference: &str) -> Option<usize> {
    reference.rfind('-').or_else(|| reference.rfind('.'))
}

fn extract_connector_pin_number(reference: &str) -> String {
    match separator_position(reference) {
        Some(sep_pos) if reference.as_bytes().get(sep_pos + 1).is_some_and(u8::is_ascii_digit) => reference[sep_pos + 1..].to_string(),
        _ => String::new(),
    }
}

fn extract_connector_base_ref(reference: &str) -> String {
    match separator_position(reference) {
        Some(sep_pos) if reference.as_bytes().get(sep_pos + 1).is_some_and(u8::is_ascii_digit) => reference[..sep_pos].to_string(),
        _ => reference.to_string(),
    }
}

fn strip_gate_suffix(reference: &str) -> String {
    match separator_position(reference) {
        Some(sep_pos) if is_alpha_after(reference, sep_pos) => reference[..sep_pos].to_string(),
        _ => reference.to_string(),
    }
}

fn pin_number_value(pin_number: &str) -> i32 {
    let digits: String = pin_number.chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<i64>().map_or(i32::MAX, |value| value.min(i64::from(i32::MAX)) as i32)
}

#[derive(Default)]
struct ConnectorGroup {
    pin_numbers: Vec<String>,
    pin_to_unit: BTreeMap<String, i32>,
}

fn pads_page_info(name: &str) -> (PageInfo, i32) {
    let page_type = if name.is_empty() {
        PageSizeType::A
    } else {
        PageSizeType::from_name(name).unwrap_or(PageSizeType::A3)
    };
    let page = PageInfo::standard(page_type, false);
    let height_iu = (page.height_mils * crate::sch::format::IU_PER_MILS) as i32;
    (page, height_iu)
}

pub(super) struct Loader<'a> {
    pub parser: &'a PadsSchParser,
    pub page_height_iu: i32,
    pub screens: Vec<LoadedScreen>,
    pub sheet_screens: Vec<Vec<usize>>,
    pub contexts: BTreeMap<i32, SheetContext>,
}

impl Loader<'_> {
    pub fn kicad_point(&self, x: f64, y: f64) -> V2 {
        V2::new(mils_to_iu(f64::from(ki_round(x))), self.page_height_iu - mils_to_iu(f64::from(ki_round(y))))
    }
}

pub fn load_schematic_file(path: &Path, project_dir: &Path, project_name: &str, log: &mut WxLog) -> Result<LoadedSchematic, IoError> {
    let mut root = Screen::new();
    root.root_page = Some("1".to_string());
    let root_uuid = root.uuid;
    let root_path = KiidPath(vec![root_uuid]);
    let root_file = project_dir.join(format!("{project_name}.kicad_sch"));

    let mut parser = PadsSchParser::new();
    if !parser.parse(path) {
        return Err(IoError::new(format!("Failed to parse PADS file: {}", path.display())));
    }
    let parser = parser;
    let params = &parser.parameters;
    let mut symbol_builder = PadsSchSymbolBuilder::new(params);
    let sch_builder = PadsSchSchematicBuilder::new(params);

    let mut subpart_id_separator = None;
    for part in &parser.part_placements {
        if let Some(sep_pos) = separator_position(&part.reference) && is_alpha_after(&part.reference, sep_pos) {
            subpart_id_separator = Some(part.reference.as_bytes()[sep_pos] as char);
            break;
        }
    }

    let (page_info, page_height_iu) = pads_page_info(&params.sheet_size.name);

    for symbol_def in &parser.symbol_defs {
        symbol_builder.get_or_create_symbol(symbol_def);
    }

    let mut sheet_numbers = parser.get_sheet_numbers();
    if sheet_numbers.is_empty() {
        sheet_numbers.insert(1);
    }
    let is_single_sheet = sheet_numbers.len() == 1;

    let mut loader = Loader {
        parser: &parser,
        page_height_iu,
        screens: vec![LoadedScreen { file: root_file, screen: root.into() }],
        sheet_screens: vec![Vec::new()],
        contexts: BTreeMap::new(),
    };

    if is_single_sheet {
        let sheet_num = *sheet_numbers.iter().next().expect("one sheet number");
        loader.screens[0].screen.page = page_info;
        loader.contexts.insert(sheet_num, SheetContext { screen: 0, path: root_path.clone() });
    } else {
        let total_sheets = sheet_numbers.len() as i32;
        for &sheet_num in &sheet_numbers {
            let (mut sheet, sheet_filename) = sch_builder.create_hierarchical_sheet(sheet_num, total_sheets, path);
            for header in &parser.sheet_headers {
                if header.sheet_num == sheet_num && !header.sheet_name.is_empty() {
                    if let Some(field) = sheet.fields.iter_mut().find(|field| field.id == FieldId::SheetName) {
                        field.set_text(&from_utf8(&header.sheet_name));
                    }
                    break;
                }
            }
            let page_number = sheet_num.to_string();
            sheet.instances.push(SheetInstance {
                path: root_path.clone(),
                page_number,
                project_name: String::new(),
                variants: Default::default(),
            });

            let mut sub_path = root_path.clone();
            sub_path.0.push(sheet.uuid);

            let screen_index = loader.screens.len();
            let mut screen = Screen::new();
            screen.page = page_info;
            loader.screens.push(LoadedScreen { file: project_dir.join(&sheet_filename), screen: screen.into() });
            loader.sheet_screens.push(Vec::new());
            loader.screens[0].screen.items.push(SchItem::Sheet(sheet));
            loader.sheet_screens[0].push(screen_index);
            loader.contexts.insert(sheet_num, SheetContext { screen: screen_index, path: sub_path });
        }
    }

    let mut connector_groups: BTreeMap<String, ConnectorGroup> = BTreeMap::new();
    for &sheet_num in loader.contexts.keys() {
        for part in parser.get_parts_on_sheet(sheet_num) {
            let Some(pt_def) = parser.part_types.get(&part.part_type) else { continue };
            if !pt_def.is_connector {
                continue;
            }
            let pin_num = extract_connector_pin_number(&part.reference);
            if pin_num.is_empty() {
                continue;
            }
            let group = connector_groups.entry(extract_connector_base_ref(&part.reference)).or_default();
            group.pin_numbers.push(pin_num);
        }
    }
    for group in connector_groups.values_mut() {
        group.pin_numbers.sort_by_key(|pin_number| pin_number_value(pin_number));
        for (i, pin_number) in group.pin_numbers.iter().enumerate() {
            group.pin_to_unit.insert(pin_number.clone(), i as i32 + 1);
        }
    }

    let mut connector_base_refs: BTreeSet<String> = BTreeSet::new();
    let sheet_nums: Vec<i32> = loader.contexts.keys().copied().collect();
    for &sheet_num in &sheet_nums {
        for part in parser.get_parts_on_sheet(sheet_num) {
            loader.place_part(&mut symbol_builder, &sch_builder, &connector_groups, &mut connector_base_refs, sheet_num, &part, &root_path, log);
        }
    }

    loader.place_wires_and_connectors(&sch_builder, &connector_base_refs, &sheet_nums);
    loader.place_texts_and_lines();

    loader.screens[0].screen.title_block = sch_builder.create_title_block();

    let mut schematic = imported_schematic(loader.screens, loader.sheet_screens, root_uuid, project_name);
    schematic.refresh_hierarchy();
    Ok(LoadedSchematic { schematic, subpart_id_separator })
}

fn variant_index(pt_def: &ParttypeDef, gate_index: i32) -> usize {
    (gate_index.max(0) as usize).min(pt_def.special_variants.len() - 1)
}

impl Loader<'_> {
    #[allow(clippy::too_many_arguments)]
    fn place_part(
        &mut self,
        symbol_builder: &mut PadsSchSymbolBuilder,
        sch_builder: &PadsSchSchematicBuilder,
        connector_groups: &BTreeMap<String, ConnectorGroup>,
        connector_base_refs: &mut BTreeSet<String>,
        sheet_num: i32,
        part: &PartPlacement,
        root_path: &KiidPath,
        log: &mut WxLog,
    ) {
        let parser = self.parser;
        let pt_def = parser.part_types.get(&part.part_type);

        let mut lib_key: Option<String> = None;
        let mut lib_item_name = String::new();
        let mut is_multi_gate = false;
        let mut is_connector = false;
        let mut is_power = false;
        let mut connector_pin_number = String::new();

        if let Some(pt_def) = pt_def {
            if pt_def.gates.len() > 1 {
                symbol_builder.get_or_create_multi_unit_symbol(pt_def, &parser.symbol_defs);
                lib_key = Some(format!("parttype:{}", pt_def.name));
                lib_item_name = pt_def.name.clone();
                is_multi_gate = true;
            } else if let Some(gate) = pt_def.gates.first() {
                let idx = part.gate_index.max(0) as usize;
                let decal_name = match gate.decal_names.get(idx).or_else(|| gate.decal_names.first()) {
                    Some(name) => name.clone(),
                    None => String::new(),
                };
                let sym_def = parser.get_symbol_def(&decal_name);
                connector_pin_number = if pt_def.is_connector { extract_connector_pin_number(&part.reference) } else { String::new() };

                if let (Some(sym_def), false) = (sym_def, connector_pin_number.is_empty()) {
                    let base_ref = extract_connector_base_ref(&part.reference);
                    if let Some(group) = connector_groups.get(&base_ref) {
                        let cache_key = format!("{}:conn:{}", pt_def.name, base_ref);
                        symbol_builder.get_or_create_multi_unit_connector_symbol(pt_def, sym_def, &group.pin_numbers, &cache_key);
                        lib_key = Some(cache_key);
                        lib_item_name = format!("{}_{}", pt_def.name, base_ref);
                        is_connector = true;
                        is_multi_gate = true;
                        connector_base_refs.insert(base_ref);
                    }
                } else if let Some(sym_def) = sym_def && symbol_builder.get_or_create_part_type_symbol(pt_def, sym_def).is_some() {
                    lib_key = Some(format!("{}:{}", pt_def.name, sym_def.name));
                    lib_item_name = decal_name;
                }
            } else if !pt_def.special_variants.is_empty() {
                let decal_name = pt_def.special_variants[variant_index(pt_def, part.gate_index)].decal_name.clone();
                if let Some(sym_def) = parser.get_symbol_def(&decal_name) {
                    symbol_builder.get_or_create_symbol(sym_def);
                    lib_key = Some(sym_def.name.clone());
                    lib_item_name = decal_name;
                }
            }

            if !pt_def.special_keyword.is_empty() && pt_def.special_keyword != "OFF" {
                is_power = true;
            }
        }

        if lib_key.is_none() {
            let Some(sym_def) = parser.get_symbol_def(&part.symbol_name) else {
                log.warning(&format!(
                    "PADS Import: symbol '{}' not found, part '{}' skipped",
                    from_utf8(&part.symbol_name),
                    from_utf8(&part.reference)
                ));
                return;
            };
            symbol_builder.get_or_create_symbol(sym_def);
            lib_key = Some(sym_def.name.clone());
            lib_item_name = sym_def.name.clone();
        }
        let lib_key = lib_key.expect("a library symbol was found");

        if let Some(pt_def) = pt_def && !pt_def.sigpins.is_empty() {
            symbol_builder.add_hidden_power_pins_cached(&lib_key, &pt_def.sigpins);
        }

        if !is_power {
            is_power = is_power_symbol(&part.part_type);
        }

        let mut power_style = String::new();
        if is_power && let Some(pt_def) = pt_def.filter(|pt_def| !pt_def.special_variants.is_empty()) {
            let variant = &pt_def.special_variants[variant_index(pt_def, part.gate_index)];
            power_style = get_power_style_from_variant(&variant.decal_name, &variant.pin_type).to_string();
        }
        if is_power && power_style.is_empty() {
            let raw_net_name = if part.power_net_name.is_empty() { &part.symbol_name } else { &part.power_net_name };
            if let Some(power_lib_id) = get_kicad_power_symbol_id(raw_net_name) {
                power_style = power_lib_id.item_name;
            }
        }

        let mut symbol = Symbol::new();
        let mut instance_symbol: LibSymbol;
        if is_power && !power_style.is_empty() {
            instance_symbol = build_kicad_power_symbol(&power_style);
            symbol.lib_id = LibId { lib_nickname: "power".to_string(), item_name: from_utf8(&power_style) };
        } else {
            symbol.lib_id = LibId { lib_nickname: "pads_import".to_string(), item_name: from_utf8(&lib_item_name) };
            instance_symbol = symbol_builder.get_symbol(&lib_key).expect("the library symbol is cached").clone();
            if is_power {
                instance_symbol.power = PowerKind::Global;
            }
        }
        symbol.update_pins(Some(&instance_symbol));

        let position = self.kicad_point(part.position.x, part.position.y);
        symbol.move_by(position);

        let mut orientation = SYM_ORIENT_0;
        if part.rotation == 90.0 {
            orientation = SYM_ORIENT_90;
        } else if part.rotation == 180.0 {
            orientation = SYM_ORIENT_180;
        } else if part.rotation == 270.0 {
            orientation = SYM_ORIENT_270;
        }
        if part.mirror_flags & 1 != 0 {
            orientation |= SYM_MIRROR_Y;
        }
        if part.mirror_flags & 2 != 0 {
            orientation |= SYM_MIRROR_X;
        }
        symbol_set_orientation(&mut symbol, orientation);

        if is_connector && !connector_pin_number.is_empty() {
            let base_ref = extract_connector_base_ref(&part.reference);
            symbol.unit = connector_groups
                .get(&base_ref)
                .and_then(|group| group.pin_to_unit.get(&connector_pin_number))
                .copied()
                .unwrap_or(1);
        } else if is_multi_gate {
            symbol.unit = part.gate_index + 1;
        } else {
            symbol.unit = 1;
        }

        let is_primary_unit = if is_connector { symbol.unit == 1 } else { !is_multi_gate || part.gate_index == 0 };
        if !is_power && is_primary_unit {
            let base_ref = if is_connector { extract_connector_base_ref(&part.reference) } else { strip_gate_suffix(&part.reference) };
            if let Some(uuid) = Kiid::parse(&generate_deterministic_uuid(&base_ref)) {
                symbol.uuid = uuid;
            }
        }

        let ctx_path = self.contexts[&sheet_num].path.clone();
        set_ref(&mut symbol, &ctx_path, &from_utf8(&part.reference), false);

        sch_builder.apply_part_attributes(&mut symbol, part, root_path);
        sch_builder.create_custom_fields(&mut symbol, part);

        if is_connector {
            set_ref(&mut symbol, &ctx_path, &from_utf8(&extract_connector_base_ref(&part.reference)), false);
        }
        if is_multi_gate && !is_connector {
            set_ref(&mut symbol, &ctx_path, &from_utf8(&strip_gate_suffix(&part.reference)), false);
        }

        if let Some(pt_def) = pt_def {
            let category = pt_def.category.as_str();
            if category == "CAP" || category == "RES" || category == "IND" {
                let value = part.attr_overrides.get("VALUE").or_else(|| part.attr_overrides.get("VALUE1"));
                if let Some(value) = value.filter(|value| !value.is_empty()) {
                    symbol.field_mut(FieldId::Value).set_text(&from_utf8(value));
                    for attr in &part.attributes {
                        if attr.name == "VALUE" || attr.name == "VALUE1" || attr.name == "Value1" {
                            let mut fx = mils_to_iu(f64::from(ki_round(attr.position.x)));
                            if part.mirror_flags & 1 != 0 {
                                fx = -fx;
                            }
                            let field_pos = V2::new(fx, -mils_to_iu(f64::from(ki_round(attr.position.y))));
                            let symbol_position = symbol.position;
                            let field = symbol.field_mut(FieldId::Value);
                            field.text.pos = symbol_position + field_pos;
                            let field_text_size = mils_to_iu(50.0);
                            field.text.set_text_size(V2::new(field_text_size, field_text_size), true);
                            field.text.h_align = HAlign::Center;
                            field.text.v_align = VAlign::Bottom;
                            break;
                        }
                    }
                }
            }
        }

        if is_power {
            symbol.field_mut(FieldId::Reference).text.visible = false;
            let mut net_name = if part.power_net_name.is_empty() { from_utf8(&part.symbol_name) } else { from_utf8(&part.power_net_name) };
            if let Some(rest) = net_name.strip_prefix('/') {
                net_name = format!("~{{{rest}}}");
            }
            let value = symbol.field_mut(FieldId::Value);
            value.set_text(&net_name);
            value.text.visible = true;
        }

        let hier_ref = if is_connector {
            extract_connector_base_ref(&part.reference)
        } else if is_multi_gate {
            strip_gate_suffix(&part.reference)
        } else {
            part.reference.clone()
        };
        let mut instance = crate::sch::symbol::SymbolInstance::new(ctx_path.clone());
        instance.reference = from_utf8(&hier_ref);
        instance.unit = symbol.unit;
        symbol.add_hierarchical_reference(instance);

        let screen_index = self.contexts[&sheet_num].screen;
        let screen = &mut self.screens[screen_index].screen;

        if is_connector && !connector_pin_number.is_empty() {
            let base_ref = extract_connector_base_ref(&part.reference);
            let label_text = format!("{}.{}", from_utf8(&base_ref), from_utf8(&connector_pin_number));
            let pin_pos = first_pin_position(&symbol, &instance_symbol).unwrap_or(symbol.position);
            let mut label = Label::new(LabelKind::Local);
            label.text.text = label_text;
            label.text.pos = pin_pos;
            let label_size = mils_to_iu(50.0);
            label.text.set_text_size(V2::new(label_size, label_size), true);
            set_spin_style(&mut label.text, SpinStyle::Right, false);
            screen.items.push(SchItem::Label(label));
        }

        append_symbol(screen, symbol, instance_symbol);
    }
}

fn first_pin_position(symbol: &Symbol, lib: &LibSymbol) -> Option<V2> {
    symbol.pins.iter().find_map(|pin| {
        let lib_pin = match lib.items.get(pin.lib_pin?)? {
            LibItem::Pin(lib_pin) => lib_pin,
            _ => return None,
        };
        if symbol.unit != 0 && lib_pin.unit != 0 && lib_pin.unit != symbol.unit {
            return None;
        }
        Some(transform_coordinate(&symbol.transform, lib_pin.position) + symbol.position)
    })
}

pub(super) fn opc_power_style(parser: &PadsSchParser, opc: &OffPageConnector) -> String {
    if let Some(pt_def) = parser.part_types.get(&opc.symbol_lib) {
        if !pt_def.special_keyword.is_empty() && pt_def.special_keyword != "OFF" && !pt_def.special_variants.is_empty() {
            let variant = &pt_def.special_variants[variant_index(pt_def, opc.flags2)];
            return get_power_style_from_variant(&variant.decal_name, &variant.pin_type).to_string();
        }
    }
    String::new()
}
