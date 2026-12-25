// Port of KiCad 10.0.8 eeschema/sch_io/eagle/sch_io_eagle.cpp: CanReadSchematicFile, LoadSchematicFile, getLibName,
// loadDrawing, loadLayerDefs, countNets, loadSchematic, loadSheet, getSheetBbox, loadInstance, getEagleSymbol,
// getEagleSymbolFieldAttributes, checkConnections, addImplicitConnections, translateEagleBusName, and the
// SCH_SCREENS::UpdateSymbolLinks that ends the load.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use crate::drawing_sheet::PageSizeType;
use crate::core::sch_item::move_item;
use crate::font::strings::{escape_string, unescape_string, EscapeContext};
use crate::geom::box2::Box2I;
use crate::geom::shape::FlipDirection;
use crate::geom::{V2, V2D, V2L};
use crate::kiid::Kiid;
use crate::sch::bounding_box::{
    bus_entry_bbox, field_drawn_pos, field_shown_text, junction_bbox, label_bbox, line_bbox, shape_bbox, symbol_bbox,
    text_bbox, DrawingSettings,
};
use crate::sch::common::{KiidPath, LibId};
use crate::sch::connectivity::connection::parse_bus_vector;
use crate::pcb::embedded::EmbeddedFiles;
use crate::sch::field::{Field, FieldId};
use crate::sch::format::{mils_to_iu, IU_PER_MILS};
use crate::sch::hierarchy::{LoadedScreen, Schematic, TopLevel};
use crate::sch::items::LineLayer;
use crate::sch::label::{set_spin_style, Label, LabelKind, SpinStyle};
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin, PinOrientation, PinType, PowerKind};
use crate::sch::screen::{SchItem, Screen};
use crate::sch::symbol::{Symbol, SymbolInstance, Variant, SYM_ORIENT_0, SYM_ORIENT_180, SYM_ORIENT_270, SYM_ORIENT_90};
use crate::sch::transform::{label_autoplace_fields, symbol_mirror, symbol_set_orientation};
use crate::sch::{parse_symbol_lib, write_symbol_lib, SymbolLib};

use super::super::common::string_utils::{fix_illegal_library_name_chars, replace_illegal_file_name_chars_hex};
use super::super::common::wx_log::WxLog;
use super::parser::{convert_eagle_text_size, EagleError, Result, BOTTOM_LEFT, DISPLAY_NAME, DISPLAY_OFF};
use super::pcb_io_eagle::check_header;
use super::sch_io_eagle_library::load_xml_document;
use super::sch_io_eagle_nets::SegDesc;
use super::sch_io_eagle_symbols::{
    eagle_to_kicad_alignment, extract_net_name, last_symbol_field_position, load_frame, load_library, set_attributes,
    EagleLibrary, LibraryContext, SymbolCache,
};
use super::sch_parser::{EagleDoc, Edrawing, Einstance, Elibrary, Epart, Eschematic, Esheet, Esymbol};

pub struct EagleSchematic {
    pub schematic: Schematic,
    pub sheet_names: Vec<String>,
    pub library_name: String,
    pub library: SymbolLib,
    pub bus_entry_needed: Vec<(usize, V2)>,
}

pub fn can_read_schematic_file(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("sch")) && check_header(path)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum ConnItem {
    Wire(usize),
    Pin(usize, usize),
}

#[derive(Default)]
pub(super) struct Page {
    pub screen: Screen,
    pub appended_bbox: HashMap<usize, Box2I>,
    pub parts: HashMap<usize, LibSymbol>,
    pub markers: Vec<V2>,
    pub segments: Vec<SegDesc>,
    pub wire_intersections: BTreeSet<i64>,
    pub conn_points: BTreeMap<i64, BTreeSet<ConnItem>>,
}

pub(super) fn norm_key(point: V2) -> i64 {
    i64::from(point.x) * i64::from(point.x) + i64::from(point.y) * i64::from(point.y)
}

pub(super) struct Loader<'a> {
    doc: &'a EagleDoc,
    file_stem: String,
    project_dir: PathBuf,
    project_name: String,
    lib_name: String,
    eagle_libs: BTreeMap<String, EagleLibrary>,
    cache: SymbolCache,
    library: SymbolLib,
    user_value: HashMap<String, bool>,
    sheet_index: i32,
    pub net_counts: BTreeMap<String, i32>,
    layer_map: BTreeMap<i32, LineLayer>,
    pub power_ports: BTreeMap<String, String>,
    pub page: Page,
    pub settings: DrawingSettings,
    log: &'a mut WxLog,
}

pub fn load_schematic_file(path: &Path, project_dir: &Path, project_name: &str, log: &mut WxLog) -> Result<EagleSchematic> {
    let root = load_xml_document(path, log)?;
    let doc = EagleDoc::parse(&root)?;
    let lib_name = lib_name(project_name);
    let mut loader = Loader {
        doc: &doc,
        file_stem: path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        project_dir: project_dir.to_path_buf(),
        project_name: project_name.to_string(),
        lib_name: lib_name.clone(),
        eagle_libs: BTreeMap::new(),
        cache: SymbolCache::default(),
        library: SymbolLib::default(),
        user_value: HashMap::new(),
        sheet_index: 1,
        net_counts: BTreeMap::new(),
        layer_map: BTreeMap::new(),
        power_ports: BTreeMap::new(),
        page: Page::default(),
        settings: DrawingSettings::default(),
        log,
    };
    let mut imported = EagleSchematic {
        schematic: Schematic {
            screens: Vec::new(),
            top_levels: Vec::new(),
            sheet_screens: Vec::new(),
            hierarchy: Vec::new(),
            project_name: project_name.to_string(),
            embedded_fonts: false,
            embedded_files: EmbeddedFiles::default(),
            errors: Vec::new(),
            bus_aliases: Vec::new(),
            variants: Default::default(),
        },
        sheet_names: Vec::new(),
        library_name: lib_name,
        library: SymbolLib::default(),
        bus_entry_needed: Vec::new(),
    };
    if let Some(drawing) = &doc.drawing {
        loader.load_drawing(drawing, &mut imported)?;
    }
    let saved = write_symbol_lib(&cache_library(&loader.cache));
    imported.library = parse_symbol_lib(&saved).map_err(|error| EagleError::Io(error.to_string().into()))?;
    update_symbol_links(&mut imported);
    imported.schematic.refresh_hierarchy();
    Ok(imported)
}

fn lib_name(project_name: &str) -> String {
    let name = if project_name.is_empty() { "noname" } else { project_name };
    fix_illegal_library_name_chars(&format!("{name}-eagle-import"))
}

fn cache_library(cache: &SymbolCache) -> SymbolLib {
    SymbolLib {
        kicad11: None,
        version: crate::backplane::symbol_lib_file_version(),
        generator_version: crate::backplane::generator_version().to_string(),
        symbols: cache.symbols.values().cloned().collect(),
    }
}

fn update_symbol_links(imported: &mut EagleSchematic) {
    for loaded in &mut imported.schematic.screens {
        let screen = &mut *loaded.screen;
        screen.lib_symbols.clear();
        for item in &mut screen.items {
            let SchItem::Symbol(symbol) = item else { continue };
            let key = symbol.sch_symbol_library_name();
            if !screen.lib_symbols.contains_key(&key) {
                if symbol.lib_id.lib_nickname != imported.library_name {
                    continue;
                }
                let Some(found) = imported.library.symbol(&symbol.lib_id.item_name) else { continue };
                let mut flat = imported.library.flatten(found);
                flat.lib_id = symbol.lib_id.clone();
                screen.lib_symbols.insert(key.clone(), flat);
            }
            symbol.update_pins(screen.lib_symbols.get(&key));
        }
    }
}

impl Loader<'_> {
    fn load_drawing(&mut self, drawing: &Edrawing, imported: &mut EagleSchematic) -> Result<()> {
        self.load_layer_defs(drawing);
        if let Some(library) = &drawing.library {
            let name = self.lib_name.clone();
            self.load_library_into(library, &name)?;
        }
        if let Some(schematic) = &drawing.schematic {
            self.load_schematic(schematic, imported)?;
        }
        Ok(())
    }

    fn load_layer_defs(&mut self, drawing: &Edrawing) {
        for layer in &drawing.layers {
            let kicad_layer = match layer.number {
                91 => LineLayer::Wire,
                92 => LineLayer::Bus,
                97 | 98 => LineLayer::Notes,
                _ => continue,
            };
            self.layer_map.insert(layer.number, kicad_layer);
        }
    }

    pub(super) fn kicad_layer(&self, eagle_layer: i32) -> LineLayer {
        self.layer_map.get(&eagle_layer).copied().unwrap_or(LineLayer::Notes)
    }

    fn load_library_into(&mut self, library: &Elibrary, name: &str) -> Result<()> {
        let mut eagle_library = self.eagle_libs.remove(name).unwrap_or_default();
        eagle_library.name = name.to_string();
        let mut reports = Vec::new();
        let context = LibraryContext {
            footprint_lib_name: &self.project_name,
            cache: Some(&mut self.cache),
            user_value: &mut self.user_value,
            reports: &mut reports,
        };
        let loaded = load_library(library, &mut eagle_library, context);
        for report in &reports {
            self.log.message(report);
        }
        self.eagle_libs.insert(name.to_string(), eagle_library);
        loaded
    }

    fn count_nets(&mut self, schematic: &Eschematic) {
        let sheets = schematic.sheets.iter().chain(schematic.modules.values().flat_map(|module| &module.sheets));
        for sheet in sheets {
            for net in &sheet.nets {
                *self.net_counts.entry(net.netname.clone()).or_insert(0) += 1;
            }
        }
    }

    fn load_schematic(&mut self, schematic: &Eschematic, imported: &mut EagleSchematic) -> Result<()> {
        if schematic.sheets.is_empty() {
            return Ok(());
        }
        let variants = &mut imported.schematic.variants;
        for (name, def) in &schematic.variantdefs {
            variants.add_variant(name);
            if def.current == Some(true) {
                variants.set_current_variant(name);
            }
        }
        for library in schematic.libraries.values() {
            self.load_library_into(library, &library.get_name())?;
        }
        self.library = cache_library(&self.cache);
        self.count_nets(schematic);
        for esheet in &schematic.sheets {
            let uuid = Kiid::random();
            let page_number = self.sheet_index.to_string();
            self.page = Page::default();
            let (name, file_name) = self.load_sheet(esheet, schematic, &KiidPath(vec![uuid]))?;
            let mut page = std::mem::take(&mut self.page);
            page.screen.root_page = Some(page_number);
            let screen = imported.schematic.screens.len();
            imported.bus_entry_needed.extend(page.markers.iter().map(|&position| (screen, position)));
            imported.schematic.screens.push(LoadedScreen { file: self.project_dir.join(&file_name), screen: page.screen.into() });
            imported.schematic.sheet_screens.push(Vec::new());
            imported.schematic.top_levels.push(TopLevel { screen, uuid });
            imported.sheet_names.push(name);
            self.sheet_index += 1;
        }
        Ok(())
    }

    fn load_sheet(&mut self, esheet: &Esheet, schematic: &Eschematic, sheet_path: &KiidPath) -> Result<(String, String)> {
        let file_stem = format!("{}_{}", self.file_stem, self.sheet_index);
        let name = esheet.description.as_ref().map_or_else(|| file_stem.clone(), |description| description.text.clone());
        let file_name = format!("{}.kicad_sch", replace_illegal_file_name_chars_hex(&file_stem).replace(' ', "_"));
        if !esheet.moduleinsts.is_empty() {
            return Err(EagleError::Io("Eagle module instances are not ported: no file of the corpus has one.".into()));
        }
        if let Some(plain) = &esheet.plain {
            for polygon in &plain.polygons {
                let shape = self.load_poly_line(polygon);
                self.append(SchItem::Shape(shape));
            }
            for wire in &plain.wires {
                let (item, _) = self.load_wire(wire)?;
                self.append(item);
            }
            for text in &plain.texts {
                let text = self.load_plain_text(text);
                self.append(SchItem::Text(text));
            }
            for circle in &plain.circles {
                let shape = self.load_circle(circle);
                self.append(SchItem::Shape(shape));
            }
            for rectangle in &plain.rectangles {
                let shape = self.load_rectangle(rectangle);
                self.append(SchItem::Shape(shape));
            }
            for frame in &plain.frames {
                let (shapes, texts) = load_frame(frame);
                for shape in shapes {
                    self.append(SchItem::Shape(shape));
                }
                for text in texts {
                    self.append(SchItem::Text(text));
                }
            }
        }
        for instance in &esheet.instances {
            self.load_instance(instance, &schematic.parts, sheet_path)?;
        }
        for bus in &esheet.busses {
            self.load_segments(&bus.segments, &translate_eagle_bus_name(&bus.name), true)?;
        }
        for net in &esheet.nets {
            self.load_segments(&net.segments, &net.netname, false)?;
        }
        self.adjust_net_labels();
        self.add_bus_entries();

        let sheet_bbox = self.sheet_bbox();
        let size = sheet_bbox.size();
        let target = V2::new(size.x as i32 + mils_to_iu(1500.0), size.y as i32 + mils_to_iu(1500.0));
        let page_size = page_size_iu(&self.page.screen);
        let width = (page_size.x < target.x).then(|| iu_to_mils(target.x));
        let height = (page_size.y < target.y).then(|| iu_to_mils(target.y));
        set_page_size_mils(&mut self.page.screen, width, height);
        let page_size = page_size_iu(&self.page.screen);
        let mut translation = V2::new(page_size.x / 2, page_size.y / 2) - sheet_bbox.centre();
        let grid = mils_to_iu(100.0);
        translation.x -= translation.x % grid;
        translation.y -= translation.y % grid;

        let symbols: Vec<usize> =
            (0..self.page.screen.items.len()).filter(|&i| matches!(self.page.screen.items[i], SchItem::Symbol(_))).collect();
        for index in symbols {
            self.add_implicit_connections(index);
        }
        self.page.conn_points.clear();

        for item in &mut self.page.screen.items {
            move_item(item, translation);
            if let SchItem::Label(label) = item {
                let shown = unescape_string(&label.text.text);
                label_autoplace_fields(label, &shown, &self.settings);
            }
        }
        for marker in &mut self.page.markers {
            *marker += translation;
        }
        Ok((name, file_name))
    }

    pub(super) fn append(&mut self, item: SchItem) -> usize {
        let index = self.page.screen.items.len();
        if matches!(item, SchItem::Label(_)) {
            let bbox = self.item_bbox(index, &item);
            self.page.appended_bbox.insert(index, bbox);
        }
        self.page.screen.items.push(item);
        index
    }

    fn sheet_bbox(&self) -> Box2I {
        let mut bbox = Box2I::default();
        for (index, item) in self.page.screen.items.iter().enumerate() {
            bbox.merge(&self.item_bbox(index, item));
        }
        for &marker in &self.page.markers {
            let size = i64::from(MARKER_SCALING_FACTOR) * MARKER_SHAPE_SIZE;
            bbox.merge(&Box2I::new(marker, V2L::new(size, size)));
        }
        bbox
    }

    fn item_bbox(&self, index: usize, item: &SchItem) -> Box2I {
        let max_error = self.settings.max_error;
        let field_shown = |field: &Field| field_shown_text(field, &field.text.text);
        match item {
            SchItem::Symbol(symbol) => symbol_bbox(symbol, self.page.parts.get(&index), max_error, &field_shown),
            SchItem::Label(label) => label_bbox(label, &unescape_string(&label.text.text), &self.settings, &field_shown),
            SchItem::Line(line) => line_bbox(line, &self.settings),
            SchItem::Shape(shape) => shape_bbox(shape, max_error),
            SchItem::Text(text) => text_bbox(&text.text, &unescape_string(&text.text.text)),
            SchItem::Junction(junction) => junction_bbox(junction, &self.settings),
            SchItem::BusEntry(entry) => bus_entry_bbox(entry, &self.settings),
            _ => unreachable!("the Eagle importer makes no other item"),
        }
    }

    fn load_instance(&mut self, instance: &Einstance, parts: &BTreeMap<String, Epart>, sheet_path: &KiidPath) -> Result<()> {
        let Some(epart) = parts.get(&instance.part) else {
            self.log.error(&format!(
                "Error parsing Eagle file. Could not find '{}' instance but it is referenced in the schematic.",
                instance.part
            ));
            return Ok(());
        };
        let mut lib_name = epart.library.clone();
        if let Some(urn) = &epart.library_urn {
            lib_name = format!("{lib_name}_{}", urn.asset_id);
        }
        let gate_name = format!("{}_{}_{}", epart.deviceset, epart.device, instance.gate);
        let mut symbol_name = format!("{}{}", epart.deviceset, epart.device);
        let ki_package_name = symbol_name.replace('*', "");
        if let Some(technology) = &epart.technology {
            symbol_name.push_str(technology);
        }
        let symbol_name = symbol_name.replace('*', "");
        let ki_symbol_name = escape_string(&symbol_name, EscapeContext::LibId);
        let alt_symbol_name = escape_string(&format!("{lib_name}_{symbol_name}"), EscapeContext::LibId);
        let Some(elib) = self.eagle_libs.get(&lib_name) else {
            self.log.message(&format!(
                "Eagle library '{lib_name}' not found while looking up symbol for deviceset '{}', device '{}', and gate '{}.",
                epart.deviceset, epart.device, instance.gate
            ));
            return Ok(());
        };
        let Some(&unit) = elib.gate_to_unit.get(&gate_name) else {
            self.log.message(&format!(
                "Symbol not found for deviceset '{}', device '{}', and gate '{} in library '{lib_name}'.",
                epart.deviceset, epart.device, instance.gate
            ));
            return Ok(());
        };
        let package = elib.package.get(&ki_symbol_name).or_else(|| elib.package.get(&ki_package_name)).cloned().unwrap_or_default();
        let (part, lib_id_symbol_name) = match self.library.symbol(&alt_symbol_name) {
            Some(part) => (part, alt_symbol_name),
            None => match self.library.symbol(&ki_symbol_name) {
                Some(part) => (part, ki_symbol_name.clone()),
                None => {
                    self.log.error(&format!("Could not find '{}' in the imported library.", unescape_string(&ki_symbol_name)));
                    return Ok(());
                }
            },
        };
        let root = self.library.root(part);
        let (unit_count, global_power) = (root.unit_count, root.power == PowerKind::Global);
        let flat = self.library.flatten(part);

        let mut symbol = Symbol::new();
        symbol.lib_id = LibId { lib_nickname: self.lib_name.clone(), item_name: lib_id_symbol_name.clone() };
        symbol.unit = unit;
        set_symbol_position(&mut symbol, V2::new(instance.x.to_sch_units(), -instance.y.to_sch_units()));
        if !package.is_empty() {
            symbol.field_mut(FieldId::Footprint).set_text(&format!("{}:{package}", self.project_name));
        }
        if let Some(rot) = instance.rot {
            symbol_set_orientation(&mut symbol, kicad_component_rotation(rot.degrees));
            if rot.mirror {
                symbol_mirror(&mut symbol, instance.x.to_sch_units(), FlipDirection::LeftRight);
            }
        }
        let mut next_field_position = last_symbol_field_position(part) + symbol.position;
        for part_field in part.ordered_fields() {
            let existing = if part_field.id.is_mandatory() {
                symbol.fields.iter().position(|field| field.id == part_field.id)
            } else {
                symbol.field_by_name(&part_field.display_name())
            };
            match existing {
                None => {
                    let mut new_field = Field::new(FieldId::User, &part_field.display_name(), symbol.next_field_ordinal());
                    new_field.text.visible = false;
                    new_field.set_text(&part_field.text.text);
                    next_field_position.y += new_field.text.size.y + mils_to_iu(10.0);
                    new_field.text.pos = next_field_position;
                    symbol.fields.push(new_field);
                }
                Some(index) => {
                    let drawn = field_drawn_pos(&symbol, symbol.position + part_field.text.pos);
                    let field = &mut symbol.fields[index];
                    import_values(field, part_field);
                    field.text.pos = drawn;
                }
            }
        }
        let mut reference = if package.is_empty() { format!("#{}", instance.part) } else { instance.part.clone() };
        if !reference.ends_with(|c: char| c.is_ascii_digit()) {
            reference.push('0');
        }
        if reference.starts_with(|c: char| c.is_ascii_digit()) {
            reference.insert_str(0, "UNK");
        }
        if instance.part.starts_with('#') || instance.part.is_empty() {
            reference.insert_str(0, "UNK");
        }
        symbol.field_mut(FieldId::Reference).set_text(&reference);
        let Some(&user_value) = self.user_value.get(&lib_id_symbol_name) else {
            return Err(EagleError::Io(format!("map::at: no user value for '{lib_id_symbol_name}'").into()));
        };
        if unit_count > 1 {
            self.eagle_symbol_field_attributes(instance, ">NAME", &mut symbol, FieldId::Reference);
            self.eagle_symbol_field_attributes(instance, ">VALUE", &mut symbol, FieldId::Value);
        }
        match epart.value.as_deref() {
            Some(value) if !value.is_empty() => symbol.field_mut(FieldId::Value).set_text(value),
            _ => {
                let value = symbol.field_mut(FieldId::Value);
                value.set_text(&ki_symbol_name);
                if user_value {
                    value.text.visible = false;
                }
            }
        }
        for (attr_name, attr) in &epart.attributes {
            let mut new_field = Field::new(FieldId::User, "", symbol.next_field_ordinal());
            new_field.set_name(attr_name);
            if let Some(last) = symbol.fields.last() {
                new_field.text.pos = field_drawn_pos(&symbol, last.text.pos);
            }
            if let Some(value) = &attr.value {
                new_field.set_text(value);
            }
            new_field.text.visible = attr.display != Some(DISPLAY_OFF);
            symbol.fields.push(new_field);
        }
        let mut value_attribute_found = false;
        let mut name_attribute_found = false;
        for eattr in instance.attributes.values() {
            let index = match eattr.name.to_lowercase().as_str() {
                "name" => {
                    name_attribute_found = true;
                    symbol.fields.iter().position(|field| field.id == FieldId::Reference)
                }
                "value" => {
                    value_attribute_found = true;
                    symbol.fields.iter().position(|field| field.id == FieldId::Value)
                }
                _ => symbol.field_by_name(&eattr.name),
            };
            let Some(index) = index else { continue };
            let field = &mut symbol.fields[index];
            field.text.visible = true;
            field.text.pos = V2::new(eattr.x.map_or(0, |x| x.to_sch_units()), -eattr.y.map_or(0, |y| y.to_sch_units()));
            if let Some(size) = eattr.size {
                field.text.set_text_size(convert_eagle_text_size(eattr.font.as_deref(), size), true);
            }
            let align = eattr.align.unwrap_or(BOTTOM_LEFT);
            let abs_degrees = eattr.rot.map_or(0, |rot| rot.degrees as i32);
            let mirror = eattr.rot.is_some_and(|rot| rot.mirror) != instance.rot.is_some_and(|rot| rot.mirror);
            if eattr.display == Some(DISPLAY_OFF) || eattr.display == Some(DISPLAY_NAME) {
                field.text.visible = false;
            }
            let rotation = instance.rot.map_or(0, |rot| rot.degrees as i32);
            let rel_degrees = (f64::from(abs_degrees - rotation) + 360.0) as i32 % 360;
            eagle_to_kicad_alignment(&mut field.text, align, rel_degrees, mirror, abs_degrees);
        }
        if instance.smashed == Some(true) {
            symbol.field_mut(FieldId::Value).text.visible = value_attribute_found;
            symbol.field_mut(FieldId::Reference).text.visible = name_attribute_found;
        }
        let mut symbol_instance = SymbolInstance::new(sheet_path.clone());
        symbol_instance.reference = reference.clone();
        symbol_instance.unit = unit;
        symbol.add_hierarchical_reference(symbol_instance);
        symbol.update_pins(Some(&flat));

        for (name, evariant) in &epart.variants {
            let mut variant = Variant { name: name.clone(), dnp: evariant.populate == Some(false), ..Variant::default() };
            if let Some(value) = &evariant.value {
                variant.fields.insert(FieldId::Value.canonical_name().to_owned(), value.clone());
            }
            if let Some(technology) = &evariant.technology {
                let Some(attributes) = self.technology_attributes(epart, technology) else { continue };
                variant.fields.extend(attributes);
            }
            symbol.add_variant(sheet_path, variant);
        }
        let index = self.page.screen.items.len();
        for (pin_index, pin) in graphical_pins(&flat, symbol.unit, symbol.body_style) {
            let position = pin_physical_position(&symbol, pin);
            self.page.conn_points.entry(norm_key(position)).or_default().insert(ConnItem::Pin(index, pin_index));
        }
        if global_power {
            self.power_ports.insert(reference, symbol.field_mut(FieldId::Value).text.text.clone());
        }
        self.page.parts.insert(index, flat);
        self.append(SchItem::Symbol(symbol));
        Ok(())
    }

    fn technology_attributes(&mut self, epart: &Epart, technology: &str) -> Option<Vec<(String, String)>> {
        let schematic = self.doc.drawing.as_ref()?.schematic.as_ref()?;
        let Some(library) = schematic.libraries.get(&epart.library) else {
            self.log.message(&format!("Library '{}' not found in schematic.", epart.library));
            return None;
        };
        let Some(deviceset) = library.devicesets.get(&epart.deviceset) else {
            self.log.message(&format!("Device set '{}' not found in library '{}'.", epart.deviceset, epart.library));
            return None;
        };
        let Some(device) = deviceset.devices.get(&epart.device) else {
            self.log.message(&format!(
                "Device '{}' not found in device set '{}' in library '{}'.",
                epart.device, epart.deviceset, epart.library
            ));
            return None;
        };
        let Some(found) = device.technologies.get(technology) else {
            self.log.message(&format!(
                "Technology '{technology}' not found in device '{}'  in device set '{}' in library '{}'.",
                epart.device, epart.deviceset, epart.library
            ));
            return None;
        };
        Some(found.attributes.iter().map(|attr| (attr.name.clone(), attr.value.clone().unwrap_or_default())).collect())
    }

    fn eagle_symbol(&self, instance: &Einstance) -> Option<&Esymbol> {
        let schematic = self.doc.drawing.as_ref()?.schematic.as_ref()?;
        let epart = schematic.parts.get(&instance.part)?;
        if epart.deviceset.is_empty() {
            return None;
        }
        let library = schematic.libraries.get(&epart.library)?;
        let gate = library.devicesets.get(&epart.deviceset)?.gates.get(&instance.gate)?;
        library.symbols.get(&gate.symbol)
    }

    fn eagle_symbol_field_attributes(&self, instance: &Einstance, eagle_field_name: &str, symbol: &mut Symbol, id: FieldId) {
        let Some(esymbol) = self.eagle_symbol(instance) else { return };
        for text in esymbol.texts.iter().filter(|text| text.text == eagle_field_name) {
            let mut pos =
                V2::new(text.x.to_sch_units() + instance.x.to_sch_units(), -text.y.to_sch_units() - instance.y.to_sch_units());
            let mirror = text.rot.is_some_and(|rot| rot.mirror) != instance.rot.is_some_and(|rot| rot.mirror);
            if mirror {
                pos.y = -instance.y.to_sch_units() + text.y.to_sch_units();
            }
            let field = symbol.field_mut(id);
            field.text.visible = true;
            field.text.pos = pos;
        }
    }

    fn check_connections(&self, symbol_index: usize, pin_index: usize, position: V2) -> bool {
        let Some(items) = self.page.conn_points.get(&norm_key(position)) else { return false };
        items.contains(&ConnItem::Pin(symbol_index, pin_index)) && items.len() > 1
    }

    fn add_implicit_connections(&mut self, symbol_index: usize) {
        let SchItem::Symbol(symbol) = &self.page.screen.items[symbol_index] else { return };
        let Some(part) = self.page.parts.get(&symbol_index) else { return };
        if part.power == PowerKind::Global {
            return;
        }
        let mut labels = Vec::new();
        for (pin_index, pin) in graphical_pins(part, 0, 0) {
            if pin.kind != PinType::PowerIn || (symbol.unit != 0 && pin.unit != symbol.unit) {
                continue;
            }
            let position = pin_physical_position(symbol, pin);
            if self.check_connections(symbol_index, pin_index, position) {
                continue;
            }
            let mut label = Label::new(LabelKind::Global);
            set_label_position(&mut label, position);
            label.text.text = extract_net_name(&pin.name).to_string();
            label.text.set_text_size(V2::new(mils_to_iu(40.0), mils_to_iu(40.0)), true);
            let spin = match pin.orientation {
                PinOrientation::Right => SpinStyle::Left,
                PinOrientation::Left => SpinStyle::Right,
                PinOrientation::Up => SpinStyle::Bottom,
                PinOrientation::Down => SpinStyle::Up,
            };
            set_spin_style(&mut label.text, spin, true);
            labels.push(label);
        }
        for label in labels {
            self.append(SchItem::Label(label));
        }
    }
}

fn import_values(field: &mut Field, source: &Field) {
    set_attributes(&mut field.text, &source.text, true);
    field.text.visible = source.text.visible;
    field.show_name = source.show_name;
    field.can_autoplace = source.can_autoplace;
}

fn set_symbol_position(symbol: &mut Symbol, position: V2) {
    let delta = position - symbol.position;
    symbol.position = position;
    for field in &mut symbol.fields {
        field.text.pos += delta;
    }
}

pub(super) fn set_label_position(label: &mut Label, position: V2) {
    let delta = position - label.text.pos;
    label.text.pos = position;
    for field in &mut label.fields {
        field.text.pos += delta;
    }
}

fn kicad_component_rotation(eagle_degrees: f64) -> i32 {
    match eagle_degrees as f32 as i32 {
        90 => SYM_ORIENT_90,
        180 => SYM_ORIENT_180,
        270 => SYM_ORIENT_270,
        _ => SYM_ORIENT_0,
    }
}

fn translate_eagle_bus_name(eagle_name: &str) -> String {
    if parse_bus_vector(eagle_name).is_some() {
        return eagle_name.to_string();
    }
    let mut members: Vec<&str> = eagle_name.split(',').collect();
    if members.last() == Some(&"") {
        members.pop();
    }
    let mut ret = String::from("{");
    for member in members {
        ret.push_str(member);
        if member.matches('!').count() % 2 > 0 {
            ret.push('!');
        }
        ret.push(' ');
    }
    let trimmed = ret.trim_end_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']).len();
    ret.truncate(trimmed);
    ret.push('}');
    ret
}

fn graphical_pins(part: &LibSymbol, unit: i32, body_style: i32) -> Vec<(usize, &Pin)> {
    part.items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| if let LibItem::Pin(pin) = item { Some((index, pin)) } else { None })
        .filter(|(_, pin)| unit == 0 || pin.unit == 0 || pin.unit == unit)
        .filter(|(_, pin)| body_style == 0 || pin.body_style == 0 || pin.body_style == body_style)
        .collect()
}

fn pin_physical_position(symbol: &Symbol, pin: &Pin) -> V2 {
    let t = &symbol.transform;
    V2::new(t.x1 * pin.position.x + t.y1 * pin.position.y, t.x2 * pin.position.x + t.y2 * pin.position.y) + symbol.position
}

const MARKER_SCALING_FACTOR: i32 = 1500;
const MARKER_SHAPE_SIZE: i64 = 13;

pub(crate) fn page_size_iu(screen: &Screen) -> V2 {
    let (width, height) = page_size_mils(screen);
    V2D::new(width * IU_PER_MILS, height * IU_PER_MILS).to_v2()
}

fn page_size_mils(screen: &Screen) -> (f64, f64) {
    match screen.page.page_type {
        PageSizeType::User => (screen.page.width_mils, screen.page.height_mils),
        PageSizeType::A4 => (11693.0, 8268.0),
        _ => unreachable!("a new screen has the A4 landscape page"),
    }
}

pub(crate) fn set_page_size_mils(screen: &mut Screen, width: Option<i32>, height: Option<i32>) {
    let (mut width_mils, mut height_mils) = page_size_mils(screen);
    let mut user = screen.page.page_type == PageSizeType::User;
    if let Some(width) = width.map(f64::from).filter(|&w| w != width_mils) {
        width_mils = width.max(10.0);
        user = true;
    }
    if let Some(height) = height.map(f64::from).filter(|&h| h != height_mils) {
        height_mils = height.max(10.0);
        user = true;
    }
    if user {
        screen.page.page_type = PageSizeType::User;
        screen.page.width_mils = width_mils;
        screen.page.height_mils = height_mils;
        screen.page.portrait = height_mils > width_mils;
    }
}

pub(crate) fn iu_to_mils(iu: i32) -> i32 {
    crate::ctext::iu_to_mils(iu)
}
