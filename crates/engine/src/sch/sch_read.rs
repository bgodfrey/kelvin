// Port of KiCad 10.0.8 eeschema/sch_io/kicad_sexpr/sch_io_kicad_sexpr_parser.cpp (ParseSchematic, parseSchField,
// parseSchematicSymbol, parseSheet, parseSchSheetPin, the instance sections, page and title block) and
// eeschema/sch_screen.cpp (UpdateLocalLibSymbolLinks, FixupEmbeddedData).

use crate::drawing_sheet::{PageInfo, PageSizeType, TitleBlock};
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sexpr::{self, List};

use super::common::{KiidPath, LibId, LineStyle, Stroke, default_line_width};
use super::embedded::parse_embedded;
use super::field::{Field, FieldId, FieldParent, MANDATORY_FIELDS, SHEET_MANDATORY_FIELDS, is_netclass_label_field_name};
use super::label::LabelShape;
use super::lib_read::parse_lib_symbol;
use super::read::{
    R, Reader, bool_arg, child_lists, lists_named, expect_list, f64_arg, int_arg, iu_arg, maybe_absent_bool, parse_err, parse_fill,
    parse_header, parse_stroke, string_arg, token, xy_arg,
};
use super::sch_read_items::GroupInfo;
use super::screen::{LegacySymbolInstance, SchItem, Screen};
use super::sheet::{Sheet, SheetInstance, SheetPin, SheetSide};
use super::plot::{inverse_transform, transform_coordinate};
use super::symbol::{SYM_MIRROR_X, SYM_MIRROR_Y, Symbol, SymbolInstance, SymbolPin, Transform, Variant};
use super::{SEXPR_SCHEMATIC_FILE_VERSION, SchError, write_schematic};
use crate::kicad11::{Kind, View, exact_image_ppi, header_version};
use std::sync::Arc;

pub fn parse_schematic(source: &str) -> Result<Screen, SchError> {
    match parse_root_sheet(source)? {
        (screen, None) => Ok(screen),
        (_, Some(error)) => Err(error),
    }
}

pub(super) fn parse_root_sheet(source: &str) -> Result<(Screen, Option<SchError>), SchError> {
    let view = view_of(source)?;
    let tree = sexpr::parse(view.as_ref().map_or(source, |view| &view.text)).map_err(SchError::Syntax)?;
    let mut screen = Screen::new();
    let unread = read_into(&tree, None, None, true, view.is_some(), &mut screen)?;
    if let Some(view) = view {
        keep_origin(&mut screen, view, source);
    }
    Ok((screen, unread))
}

fn view_of(source: &str) -> Result<Option<View>, SchError> {
    View::of(source, Kind::Schematic).map_err(|error| parse_err(0, error.to_string()))
}

fn keep_origin(screen: &mut Screen, view: View, source: &str) {
    screen.version = header_version(source).unwrap_or(screen.version);
    if exact_image_ppi(source) {
        for item in &mut screen.items {
            if let SchItem::Bitmap(bitmap) = item {
                bitmap.ppi = crate::drawing_sheet::PngHeader::read(&bitmap.data).map_or(bitmap.ppi, |header| header.exact_ppi as i32);
            }
        }
    }
    let base = write_schematic(screen);
    screen.kicad11 = Some(Arc::new(view.origin(source, base)));
    crate::kicad11::mark_pad_maps(source, screen.lib_symbols.values_mut());
    crate::sch::variant_override::apply(screen, source);
}

pub(super) fn parse_sub_sheet(source: &str, newer_root: bool) -> (Screen, Option<SchError>) {
    let mut screen = Screen::new();
    let view = match view_of(source) {
        Ok(view) => view,
        Err(error) => return (screen, Some(error)),
    };
    let read = match sexpr::parse_partial(view.as_ref().map_or(source, |view| &view.text)) {
        Ok(partial) => read_into(&partial.root, partial.unfinished.as_ref(), partial.error, false, newer_root || view.is_some(), &mut screen),
        Err(error) => Err(SchError::Syntax(error)),
    };
    let error = read.unwrap_or_else(|error| {
        update_local_lib_symbol_links(&mut screen);
        Some(error)
    });
    if let Some(view) = view
        && error.is_none()
    {
        keep_origin(&mut screen, view, source);
    }
    (screen, error)
}

pub(super) struct SchReader {
    pub r: Reader,
    pub root: bool,
    pub root_uuid: Kiid,
    pub groups: Vec<GroupInfo>,
}

fn read_into(tree: &List, unfinished: Option<&List>, syntax: Option<sexpr::ParseError>, root: bool, kicad11: bool, screen: &mut Screen) -> Result<Option<SchError>, SchError> {
    if tree.name() != "kicad_sch" {
        return Err(parse_err(tree.span.start, "Expecting kicad_sch"));
    }
    let (version, items) = parse_header(tree, SEXPR_SCHEMATIC_FILE_VERSION)?;
    let mut s = SchReader { r: Reader::new(version), root, root_uuid: Kiid::random(), groups: Vec::new() };
    let check_version = |s: &SchReader| {
        if s.r.version > SEXPR_SCHEMATIC_FILE_VERSION {
            Err(SchError::FutureFormat { version: s.r.version, generator_version: s.r.generator_version.clone() })
        } else {
            Ok(())
        }
    };
    if version < 20210406 {
        s.root_uuid = screen.uuid;
    }
    if version < 20231120 {
        check_version(&s)?;
    }
    screen.version = version;
    let mut file_has_uuid = false;
    let mut unread = None;
    for node in items {
        let item = expect_list(node)?;
        let name = if item.name() == "page" && version <= 20200506 { "paper" } else { item.name() };
        match name {
            "group" => s.parse_group(item)?,
            "generator" | "host" => {}
            "generator_version" => {
                s.r.generator_version = string_arg(item, 0)?;
                screen.generator_version = s.r.generator_version.clone();
                check_version(&s)?;
            }
            "uuid" => {
                screen.uuid = s.r.kiid(item, 0)?;
                if root {
                    s.root_uuid = screen.uuid;
                    file_has_uuid = true;
                }
            }
            "paper" => screen.page = parse_page_info(item)?,
            "page" => {}
            "title_block" => screen.title_block = parse_title_block(item)?,
            "lib_symbols" => s.parse_lib_symbols(item, screen)?,
            "symbol" => screen.items.push(SchItem::Symbol(s.parse_schematic_symbol(item, kicad11)?)),
            "image" => screen.items.push(SchItem::Bitmap(s.parse_image(item)?)),
            "sheet" => screen.items.push(SchItem::Sheet(s.parse_sheet(item)?)),
            "junction" => screen.items.push(SchItem::Junction(s.parse_junction(item)?)),
            "no_connect" => screen.items.push(SchItem::NoConnect(s.parse_no_connect(item)?)),
            "bus_entry" => screen.items.push(SchItem::BusEntry(s.parse_bus_entry(item)?)),
            "polyline" => screen.items.push(s.parse_polyline_item(item)?),
            "bus" | "wire" => screen.items.push(SchItem::Line(s.parse_line(item)?)),
            "arc" | "circle" | "rectangle" | "bezier" | "ellipse" | "ellipse_arc" => screen.items.push(SchItem::Shape(s.parse_sch_shape(item)?)),
            "rule_area" => screen.items.push(SchItem::RuleArea(s.parse_rule_area(item)?)),
            "netclass_flag" | "text" | "label" | "global_label" | "hierarchical_label" | "directive_label" => {
                screen.items.push(s.parse_sch_text(item)?);
            }
            "text_box" => screen.items.push(SchItem::TextBox(s.parse_text_box(item, false)?)),
            "table" => screen.items.push(SchItem::Table(s.parse_table(item)?)),
            "sheet_instances" => s.parse_sheet_instances(item, screen)?,
            "symbol_instances" => s.parse_symbol_instances(item, screen)?,
            "bus_alias" => screen.bus_aliases.push(s.parse_bus_alias(item)?),
            "embedded_fonts" => screen.embedded_fonts = Some(bool_arg(item, 0)?),
            "embedded_files" => unread = parse_embedded(item, &mut screen.embedded_files).err(),
            _ => {
                return Err(parse_err(
                    item.span.start,
                    "Expecting bitmap, bus, bus_alias, bus_entry, class_label, embedded_files, global_label, \
                     hierarchical_label, junction, label, line, no_connect, page, paper, rule_area, sheet, symbol, \
                     symbol_instances, text, title_block",
                ));
            }
        }
    }
    if let Some(list) = unfinished.filter(|list| list.name() == "lib_symbols") {
        s.parse_lib_symbols(list, screen)?;
    }
    if let Some(error) = syntax {
        return Err(SchError::Syntax(error));
    }
    if root && !file_has_uuid {
        s.root_uuid = screen.uuid;
    }
    update_local_lib_symbol_links(screen);
    let files = screen.embedded_files.clone();
    fixup_embedded_data(screen, &files);
    s.resolve_groups(screen);
    Ok(unread)
}

impl SchReader {
    fn parse_lib_symbols(&mut self, item: &List, screen: &mut Screen) -> Result<(), SchError> {
        for child in lists_named(item, 0, "symbol") {
            let child = child?;
            let symbol = parse_lib_symbol(&mut self.r, child)?;
            screen.lib_symbols.insert(symbol.lib_id.format(), symbol);
        }
        Ok(())
    }
}

pub fn update_local_lib_symbol_links(screen: &mut Screen) {
    for item in &mut screen.items {
        if let SchItem::Symbol(symbol) = item {
            let lib_symbol = screen.lib_symbols.get(&symbol.sch_symbol_library_name());
            symbol.update_pins(lib_symbol);
        }
    }
}

pub fn fixup_embedded_data(screen: &mut Screen, schematic_files: &crate::pcb::embedded::EmbeddedFiles) {
    for symbol in screen.lib_symbols.values_mut() {
        for (name, file) in &mut symbol.embedded_files {
            if let Some(source) = schematic_files.get(name) {
                file.compressed_encoded_data = source.compressed_encoded_data.clone();
                file.data_hash = source.data_hash.clone();
            }
        }
    }
}

fn parse_page_info(list: &List<'_>) -> R<PageInfo> {
    let kind = PageSizeType::from_name(&string_arg(list, 0)?).ok_or_else(|| parse_err(list.span.start, "Invalid page type"))?;
    let mut page = PageInfo::with_user_size(kind);
    let mut next = 1;
    if kind == PageSizeType::User {
        let width = f64_arg(list, 1)?.clamp(25.4, 120000.0 * 0.0254);
        let height = f64_arg(list, 2)?.clamp(25.4, 120000.0 * 0.0254);
        page.set_user_size_mm(width, height);
        next = 3;
    }
    match list.args().get(next) {
        None => {}
        Some(node) if token(node) == Some("portrait") => page.set_portrait(true),
        Some(node) => return Err(parse_err(node.span().start, "Expecting portrait")),
    }
    Ok(page)
}

fn parse_title_block(list: &List<'_>) -> R<TitleBlock> {
    let mut block = TitleBlock::default();
    for child in child_lists(list) {
        let child = child?;
        match child.name() {
            "title" => block.title = string_arg(child, 0)?,
            "date" => block.date = string_arg(child, 0)?,
            "rev" => block.revision = string_arg(child, 0)?,
            "company" => block.company = string_arg(child, 0)?,
            "comment" => {
                let number = int_arg(child, 0)?;
                if !(1..=9).contains(&number) {
                    return Err(parse_err(child.span.start, "Invalid title block comment number"));
                }
                block.comments[number as usize - 1] = string_arg(child, 1)?;
            }
            _ => return Err(parse_err(child.span.start, "Expecting title, date, rev, company, or comment")),
        }
    }
    Ok(block)
}

fn parse_variant(r: &Reader, list: &List<'_>, mut variant: Variant, variants: &mut std::collections::BTreeMap<String, Variant>) -> R<()> {
    for child in child_lists(list) {
        let child = child?;
        match child.name() {
            "name" => variant.name = string_arg(child, 0)?,
            "dnp" => variant.dnp = bool_arg(child, 0)?,
            "exclude_from_sim" => variant.excluded_from_sim = bool_arg(child, 0)?,
            "in_bom" => {
                variant.excluded_from_bom = bool_arg(child, 0)?;
                if r.version >= 20260306 {
                    variant.excluded_from_bom = !variant.excluded_from_bom;
                }
            }
            "on_board" => variant.excluded_from_board = !bool_arg(child, 0)?,
            "in_pos_files" => variant.excluded_from_pos_files = !bool_arg(child, 0)?,
            "field" => {
                let (mut name, mut value) = (String::new(), String::new());
                for entry in child_lists(child) {
                    let entry = entry?;
                    match entry.name() {
                        "name" => name = string_arg(entry, 0)?,
                        "value" => value = string_arg(entry, 0)?,
                        _ => return Err(parse_err(entry.span.start, "Expecting name or value")),
                    }
                }
                variant.fields.insert(name, value);
            }
            _ => {
                return Err(parse_err(
                    child.span.start,
                    "Expecting dnp, exclude_from_sim, field, in_bom, in_pos_files, name, or on_board",
                ));
            }
        }
        variants.insert(variant.name.clone(), variant.clone());
    }
    Ok(())
}

fn clean_page_number(page: String) -> String {
    if page.is_empty() { "#".to_string() } else { page.chars().filter(|c| !matches!(c, '\r' | '\n' | '\t' | ' ')).collect() }
}

impl SchReader {
    pub(super) fn parse_sch_field(&self, list: &List<'_>, parent: FieldParent, next_ordinal: i32, symbol: Option<(&Symbol, &mut Vec<FieldId>)>) -> R<Field> {
        let mut args = list.args();
        let mut is_private = false;
        if args.first().and_then(token) == Some("private") {
            is_private = true;
            args = &args[1..];
        }
        let name_node = args.first().ok_or_else(|| parse_err(list.span.start, "Invalid property name"))?;
        let mut name = name_node.as_atom().map(|a| a.text().into_owned()).ok_or_else(|| parse_err(name_node.span().start, "Invalid property name"))?;
        if name.is_empty() {
            return Err(parse_err(name_node.span().start, "Empty property name"));
        }
        if matches!(parent, FieldParent::Label | FieldParent::GlobalLabel) && is_netclass_label_field_name(&name) {
            name = "Netclass".to_string();
        }
        let value_node = args.get(1).ok_or_else(|| parse_err(list.span.start, "Invalid property value"))?;
        let value_atom = value_node.as_atom().ok_or_else(|| parse_err(value_node.span().start, "Invalid property value"))?;
        let value = if self.r.version < 20250318 && value_atom.raw == "~" { String::new() } else { value_atom.text().into_owned() };
        let same = |id: FieldId| name.eq_ignore_ascii_case(id.canonical_name());
        let mut id = match parent {
            FieldParent::Symbol => MANDATORY_FIELDS.iter().copied().find(|&id| same(id)).unwrap_or(FieldId::User),
            FieldParent::Sheet => {
                let mut id = SHEET_MANDATORY_FIELDS.iter().copied().find(|&id| same(id)).unwrap_or(FieldId::SheetUser);
                if name.eq_ignore_ascii_case("Sheet name") {
                    id = FieldId::SheetName;
                } else if name.eq_ignore_ascii_case("Sheet file") {
                    id = FieldId::SheetFilename;
                }
                id
            }
            FieldParent::GlobalLabel => {
                if same(FieldId::IntersheetRefs) || name.eq_ignore_ascii_case("Intersheet References") {
                    FieldId::IntersheetRefs
                } else {
                    FieldId::User
                }
            }
            FieldParent::Label | FieldParent::LibSymbol => FieldId::User,
        };
        if let Some((symbol, seen)) = symbol && id.is_mandatory() {
            if seen.contains(&id) {
                let original = name;
                id = FieldId::User;
                name = (1..10).map(|i| format!("{original}_{i}")).find(|candidate| symbol.field_by_name(candidate).is_none())
                    .unwrap_or_else(|| format!("{original}_9"));
            } else {
                seen.push(id);
            }
        }
        let mut field = Field::new(id, &name, if id == FieldId::User { next_ordinal } else { 0 });
        field.set_text(&value);
        if id == FieldId::User {
            field.private = is_private;
        }
        for node in &args[2..] {
            let child = expect_list(node)?;
            match child.name() {
                "id" => {
                    int_arg(child, 0)?;
                }
                "at" => {
                    field.text.pos = xy_arg(child, 0)?;
                    field.text.angle = f64_arg(child, 2)?;
                }
                "hide" => field.text.visible = !bool_arg(child, 0)?,
                "effects" => self.r.parse_eda_text(child, &mut field.text, field.id == FieldId::Value, true)?,
                "show_name" => field.show_name = maybe_absent_bool(node, true)?,
                "do_not_autoplace" => field.can_autoplace = !maybe_absent_bool(node, true)?,
                _ => return Err(parse_err(child.span.start, "Expecting id, at, hide, show_name, do_not_autoplace or effects")),
            }
        }
        Ok(field)
    }

    fn parse_schematic_symbol(&mut self, list: &List<'_>, kicad11: bool) -> R<Symbol> {
        let mut read = kicad11.then(Vec::new);
        let mut symbol = Symbol::new();
        let mut lib_name = String::new();
        for node in list.args() {
            let child = expect_list(node)?;
            match child.name() {
                "lib_name" => lib_name = string_arg(child, 0)?.replace("{slash}", "/"),
                "lib_id" => {
                    let name = string_arg(child, 0)?.replace("{slash}", "/");
                    symbol.lib_id = LibId::parse(&name).map_err(|at| {
                        let bad = name[at..].chars().next().unwrap_or(' ');
                        parse_err(child.span.start, format!("Symbol {name} contains invalid character '{bad}'"))
                    })?;
                }
                "at" => {
                    let position = xy_arg(child, 0)?;
                    let delta = position - symbol.position;
                    symbol.position = position;
                    for field in &mut symbol.fields {
                        field.text.pos += delta;
                    }
                    let transform = match f64_arg(child, 2)? as i32 {
                        0 => Transform::IDENTITY,
                        90 => Transform::new(0, 1, -1, 0),
                        180 => Transform::new(-1, 0, 0, -1),
                        270 => Transform::new(0, -1, 1, 0),
                        _ => return Err(parse_err(child.span.start, "Expecting 0, 90, 180, or 270")),
                    };
                    set_transform(&mut symbol, transform);
                }
                "mirror" => {
                    let mut transform = symbol.transform;
                    match child.args().first().and_then(token) {
                        Some("x") => transform.set_orientation(SYM_MIRROR_X),
                        Some("y") => transform.set_orientation(SYM_MIRROR_Y),
                        _ => return Err(parse_err(child.span.start, "Expecting x or y")),
                    }
                    set_transform(&mut symbol, transform);
                }
                "unit" => symbol.unit = int_arg(child, 0)?,
                "convert" | "body_style" => symbol.body_style = int_arg(child, 0)?,
                "exclude_from_sim" => symbol.excluded_from_sim = bool_arg(child, 0)?,
                "in_bom" => symbol.excluded_from_bom = !bool_arg(child, 0)?,
                "on_board" => symbol.excluded_from_board = !bool_arg(child, 0)?,
                "in_pos_files" => symbol.excluded_from_pos_files = !bool_arg(child, 0)?,
                "dnp" => symbol.dnp = bool_arg(child, 0)?,
                "fields_autoplaced" => {
                    if maybe_absent_bool(node, true)? {
                        symbol.fields_autoplaced = true;
                    }
                }
                "uuid" => symbol.uuid = self.r.kiid(child, 0)?,
                "default_instance" => {
                    for entry in child_lists(child) {
                        let entry = entry?;
                        match entry.name() {
                            "reference" => {
                                string_arg(entry, 0)?;
                            }
                            "unit" => {
                                int_arg(entry, 0)?;
                            }
                            "value" => {
                                let value = self.r.legacy_empty(entry, 0)?;
                                symbol.field_mut(FieldId::Value).set_text(&value);
                            }
                            "footprint" => {
                                let value = self.r.legacy_empty(entry, 0)?;
                                symbol.field_mut(FieldId::Footprint).set_text(&value);
                            }
                            _ => return Err(parse_err(entry.span.start, "Expecting reference, unit, value or footprint")),
                        }
                    }
                }
                "instances" => self.parse_symbol_instances_token(child, &mut symbol)?,
                "property" => self.add_symbol_property(child, &mut symbol, read.as_mut())?,
                "pin" => {
                    let number = string_arg(child, 0)?;
                    let mut uuid = Kiid::random();
                    let mut alt = String::new();
                    for entry in child_lists_from(child, 1) {
                        let entry = entry?;
                        match entry.name() {
                            "alternate" => alt = string_arg(entry, 0)?,
                            "uuid" => {
                                if self.r.version >= 20210126 {
                                    uuid = self.r.kiid(entry, 0)?;
                                }
                            }
                            _ => return Err(parse_err(entry.span.start, "Expecting alternate or uuid")),
                        }
                    }
                    symbol.pins.push(SymbolPin { number, alt, uuid, base_name: String::new(), lib_pin: None });
                }
                _ => {
                    return Err(parse_err(
                        child.span.start,
                        "Expecting lib_id, lib_name, at, mirror, uuid, exclude_from_sim, on_board, in_bom, dnp, \
                         default_instance, property, pin, or instances",
                    ));
                }
            }
        }
        if !lib_name.is_empty() && symbol.lib_id.format() != lib_name {
            symbol.lib_name = lib_name;
        }
        Ok(symbol)
    }

    fn parse_symbol_instances_token(&mut self, list: &List<'_>, symbol: &mut Symbol) -> R<()> {
        for project in lists_named(list, 0, "project") {
            let project = project?;
            let project_name = string_arg(project, 0)?;
            for path in lists_named(project, 1, "path") {
                let path = path?;
                let mut instance = SymbolInstance::new(KiidPath::parse(&string_arg(path, 0)?));
                instance.project_name = project_name.clone();
                for entry in child_lists_from(path, 1) {
                    let entry = entry?;
                    match entry.name() {
                        "reference" => instance.reference = string_arg(entry, 0)?,
                        "unit" => instance.unit = int_arg(entry, 0)?,
                        "value" => {
                            let value = self.r.legacy_empty(entry, 0)?;
                            symbol.field_mut(FieldId::Value).set_text(&value);
                        }
                        "footprint" => {
                            let value = self.r.legacy_empty(entry, 0)?;
                            symbol.field_mut(FieldId::Footprint).set_text(&value);
                        }
                        "variant" => {
                            let variant = Variant {
                                name: String::new(),
                                dnp: symbol.dnp,
                                excluded_from_sim: symbol.excluded_from_sim,
                                excluded_from_bom: symbol.excluded_from_bom,
                                excluded_from_board: symbol.excluded_from_board,
                                excluded_from_pos_files: symbol.excluded_from_pos_files,
                                ..Variant::default()
                            };
                            parse_variant(&self.r, entry, variant, &mut instance.variants)?;
                        }
                        _ => return Err(parse_err(entry.span.start, "Expecting reference, unit, value, footprint, or variant")),
                    }
                }
                symbol.add_hierarchical_reference(instance);
            }
        }
        Ok(())
    }

    fn add_symbol_property(&mut self, list: &List<'_>, symbol: &mut Symbol, read: Option<&mut Vec<FieldId>>) -> R<()> {
        let mut field = self.parse_sch_field(list, FieldParent::Symbol, symbol.next_field_ordinal(), read.map(|seen| (&*symbol, seen)))?;
        let canonical = field.canonical_name(FieldParent::Symbol);
        if canonical == "Sim.Enable" {
            symbol.excluded_from_sim = field.text.text == "0";
            return Ok(());
        }
        if canonical == "Spice_Netlist_Enabled" {
            symbol.excluded_from_sim = field.text.text == "N";
            return Ok(());
        }
        let mandatory = field.id.is_mandatory();
        let mut existing = if mandatory {
            symbol.field_mut(field.id);
            symbol.fields.iter().position(|f| f.id == field.id)
        } else {
            symbol.field_by_name(&field.display_name())
        };
        if existing.is_some() && !mandatory {
            let base_name = field.display_name().into_owned();
            for ii in 1..10 {
                if existing.is_none() {
                    break;
                }
                let new_name = format!("{base_name}_{ii}");
                existing = symbol.field_by_name(&new_name);
                if existing.is_none() {
                    field.set_name(&new_name);
                }
            }
        }
        let is_reference = field.id == FieldId::Reference;
        match existing {
            Some(at) => symbol.fields[at] = field,
            None => symbol.fields.push(field),
        }
        if is_reference {
            symbol.update_prefix();
        }
        Ok(())
    }

    fn parse_sheet(&mut self, list: &List<'_>) -> R<Sheet> {
        let mut stroke = Stroke::new(default_line_width(), LineStyle::Default);
        let mut fields: Vec<Field> = Vec::new();
        let mut sheet = Sheet::new();
        for node in list.args() {
            let child = expect_list(node)?;
            match child.name() {
                "at" => sheet.position = xy_arg(child, 0)?,
                "size" => sheet.size = V2::new(iu_arg(child, 0)?, iu_arg(child, 1)?),
                "exclude_from_sim" => sheet.excluded_from_sim = bool_arg(child, 0)?,
                "in_bom" => sheet.excluded_from_bom = !bool_arg(child, 0)?,
                "on_board" => sheet.excluded_from_board = !bool_arg(child, 0)?,
                "dnp" => sheet.dnp = bool_arg(child, 0)?,
                "fields_autoplaced" => {
                    if maybe_absent_bool(node, true)? {
                        sheet.fields_autoplaced = true;
                    }
                }
                "stroke" => {
                    parse_stroke(child, &mut stroke)?;
                    sheet.border_width = stroke.width;
                    sheet.border_color = stroke.color;
                }
                "fill" => sheet.background_color = parse_fill(child)?.color,
                "uuid" => sheet.uuid = self.r.kiid(child, 0)?,
                "property" => {
                    let mut field = self.parse_sch_field(child, FieldParent::Sheet, 0, None)?;
                    if self.r.version <= 20200310 {
                        field.id = if fields.is_empty() { FieldId::SheetName } else { FieldId::SheetFilename };
                    }
                    fields.push(field);
                }
                "pin" => {
                    let pin = self.parse_sheet_pin(child, &sheet)?;
                    sheet.pins.push(pin);
                }
                "instances" => sheet.instances = self.parse_sheet_instances_token(child, &sheet)?,
                _ => return Err(parse_err(child.span.start, "Expecting at, size, stroke, background, instances, uuid, property, or pin")),
            }
        }
        sheet.set_fields(fields);
        if sheet.field(FieldId::SheetName).is_none() {
            return Err(parse_err(list.span.end.saturating_sub(1), "Missing sheet name property"));
        }
        Ok(sheet)
    }

    fn parse_sheet_instances_token(&mut self, list: &List<'_>, sheet: &Sheet) -> R<Vec<SheetInstance>> {
        let mut instances = Vec::new();
        for project in lists_named(list, 0, "project") {
            let project = project?;
            let project_name = string_arg(project, 0)?;
            for path in lists_named(project, 1, "path") {
                let path = path?;
                let mut instance = SheetInstance {
                    path: KiidPath::parse(&string_arg(path, 0)?),
                    page_number: String::new(),
                    project_name: project_name.clone(),
                    variants: Default::default(),
                };
                for entry in child_lists_from(path, 1) {
                    let entry = entry?;
                    match entry.name() {
                        "page" => instance.page_number = clean_page_number(string_arg(entry, 0)?),
                        "variant" => {
                            let variant = Variant {
                                name: String::new(),
                                dnp: sheet.dnp,
                                excluded_from_sim: sheet.excluded_from_sim,
                                excluded_from_bom: sheet.excluded_from_bom,
                                excluded_from_board: sheet.excluded_from_board,
                                excluded_from_pos_files: false,
                                ..Variant::default()
                            };
                            parse_variant(&self.r, entry, variant, &mut instance.variants)?;
                        }
                        _ => return Err(parse_err(entry.span.start, "Expecting page or variant")),
                    }
                }
                instances.push(instance);
            }
        }
        Ok(instances)
    }

    fn parse_sheet_pin(&mut self, list: &List<'_>, sheet: &Sheet) -> R<SheetPin> {
        let name = string_arg(list, 0)?;
        let mut pin = sheet.new_pin(&name);
        pin.shape = match list.args().get(1).and_then(token) {
            Some("input") => LabelShape::Input,
            Some("output") => LabelShape::Output,
            Some("bidirectional") => LabelShape::Bidi,
            Some("tri_state") => LabelShape::TriState,
            Some("passive") => LabelShape::Unspecified,
            _ => return Err(parse_err(list.span.start, "Expecting input, output, bidirectional, tri_state, or passive")),
        };
        for child in child_lists_from(list, 2) {
            let child = child?;
            match child.name() {
                "at" => {
                    sheet.constrain_on_edge(&mut pin, xy_arg(child, 0)?);
                    let side = match f64_arg(child, 2)? {
                        0.0 => SheetSide::Right,
                        90.0 => SheetSide::Top,
                        180.0 => SheetSide::Left,
                        270.0 => SheetSide::Bottom,
                        _ => return Err(parse_err(child.span.start, "Expecting 0, 90, 180, or 270")),
                    };
                    sheet.set_side(&mut pin, side);
                }
                "effects" => self.r.parse_eda_text(child, &mut pin.text, true, true)?,
                "uuid" => pin.uuid = self.r.kiid(child, 0)?,
                _ => return Err(parse_err(child.span.start, "Expecting at, uuid or effects")),
            }
        }
        Ok(pin)
    }

    fn parse_sheet_instances(&mut self, list: &List<'_>, screen: &mut Screen) -> R<()> {
        for path in lists_named(list, 0, "path") {
            let path = path?;
            let mut instance_path = KiidPath::parse(&string_arg(path, 0)?);
            if self.root && self.r.version < 20221002 {
                instance_path.0.insert(0, self.root_uuid);
            }
            let mut page_number = String::new();
            for entry in child_lists_from(path, 1) {
                let entry = entry?;
                match entry.name() {
                    "page" => page_number = clean_page_number(string_arg(entry, 0)?),
                    _ => return Err(parse_err(entry.span.start, "Expecting path or page")),
                }
            }
            if self.r.version >= 20221110 && instance_path.0.is_empty() {
                screen.root_page = Some(page_number);
            } else {
                screen.legacy_sheet_instances.push((instance_path, page_number));
            }
        }
        Ok(())
    }

    fn parse_symbol_instances(&mut self, list: &List<'_>, screen: &mut Screen) -> R<()> {
        for path in lists_named(list, 0, "path") {
            let path = path?;
            let mut instance = LegacySymbolInstance {
                path: KiidPath::parse(&string_arg(path, 0)?),
                reference: String::new(),
                unit: 1,
                value: String::new(),
                footprint: String::new(),
            };
            instance.path.0.insert(0, self.root_uuid);
            for entry in child_lists_from(path, 1) {
                let entry = entry?;
                match entry.name() {
                    "reference" => instance.reference = string_arg(entry, 0)?,
                    "unit" => instance.unit = int_arg(entry, 0)?,
                    "value" => instance.value = self.r.legacy_empty(entry, 0)?,
                    "footprint" => instance.footprint = self.r.legacy_empty(entry, 0)?,
                    _ => return Err(parse_err(entry.span.start, "Expecting path, unit, value or footprint")),
                }
            }
            screen.legacy_symbol_instances.push(instance);
        }
        Ok(())
    }
}

pub(super) fn child_lists_from<'b, 'a>(list: &'b List<'a>, skip: usize) -> impl Iterator<Item = R<&'b List<'a>>> {
    list.args().iter().skip(skip).map(expect_list)
}

fn set_transform(symbol: &mut Symbol, transform: Transform) {
    let back = inverse_transform(&symbol.transform);
    for field in &mut symbol.fields {
        let relative = transform_coordinate(&back, field.text.pos - symbol.position);
        field.text.pos = transform_coordinate(&transform, relative) + symbol.position;
    }
    symbol.transform = transform;
}
