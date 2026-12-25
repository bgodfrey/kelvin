// Port of KiCad 10.0.8 eeschema/sch_io/geda/sch_io_geda.cpp: flushPendingComponent, importHierarchicalSheet,
// postProcess, processNetAttributes, addJunctions, addBusEntries, loadDeferredSheets, fitPageToContent and the
// additional_schematics pages.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::core::sch_item::move_item;
use crate::font::strings::unescape_string;
use crate::geom::box2::Box2I;
use crate::geom::V2;
use crate::import::common::sch_screen::{append_symbol, new_symbol};
use crate::import::eagle::sch_io_eagle::{iu_to_mils, page_size_iu, set_page_size_mils};
use crate::kiid::Kiid;
use crate::sch::bounding_box::{
    bitmap_bbox, bus_entry_bbox, field_shown_text, field_text_pos, junction_bbox, label_bbox, line_bbox, no_connect_bbox,
    shape_bbox, sheet_bbox, symbol_bbox, text_bbox, DrawingSettings,
};
use crate::sch::common::LibId;
use crate::sch::connectivity::items::transform_coordinate;
use crate::sch::field::{Field, FieldId};
use crate::sch::format::mils_to_iu;
use crate::sch::items::{BusEntry, Junction, LineLayer, NoConnect};
use crate::sch::label::{set_spin_style, Label, LabelKind, SpinStyle};
use crate::sch::lib_symbol::{LibItem, LibSymbol, PinOrientation, PinType, PowerKind};
use crate::sch::screen::{SchItem, Screen};
use crate::sch::sheet::Sheet;
use crate::sch::symbol::{SYM_MIRROR_Y, SYM_ORIENT_0, SYM_ORIENT_180, SYM_ORIENT_270, SYM_ORIENT_90};
use crate::sch::transform::sheet_autoplace_fields;

use super::sch::{
    find_attr, find_attr_struct, to_kicad_dist, DeferredSheet, NetAttrRecord, Pending, SchIoGeda, ScreenNode, SymEntry,
    GEDA_DEFAULT_TEXT_SIZE_MILS, MILS_TO_IU,
};
use super::wx::{normalize, to_long, trim_right, Tokenizer};

const DEFAULT_SCH_ENTRY_SIZE: f64 = 100.0;

fn to_kicad_orientation(angle: i32, mirror: i32) -> i32 {
    let mut orientation = match angle {
        90 => SYM_ORIENT_90,
        180 => SYM_ORIENT_180,
        270 => SYM_ORIENT_270,
        _ => SYM_ORIENT_0,
    };
    if mirror != 0 {
        orientation |= SYM_MIRROR_Y;
    }
    orientation
}

fn lib_pins(lib: &LibSymbol) -> impl Iterator<Item = &crate::sch::lib_symbol::Pin> {
    lib.items.iter().filter_map(|item| if let LibItem::Pin(pin) = item { Some(pin) } else { None })
}

fn lib_pins_mut(lib: &mut LibSymbol) -> impl Iterator<Item = &mut crate::sch::lib_symbol::Pin> {
    lib.items.iter_mut().filter_map(|item| if let LibItem::Pin(pin) = item { Some(pin) } else { None })
}

impl SchIoGeda {
    pub fn flush_pending_component(&mut self) {
        let Some(pending) = self.pending.take() else { return };
        if pending.basename.starts_with("title-") {
            return;
        }

        let nc_value = find_attr(&pending.attrs, "value");
        let is_no_connect = pending.basename.starts_with("nc-") && nc_value == "NoConnection";
        if is_no_connect {
            let nc_sym = self.get_or_load_symbol(&pending.basename);
            let (mut pin_local_x, mut pin_local_y) = (0, 0);
            if let Some(pin) = lib_pins(&nc_sym).next() {
                pin_local_x = pin.position.x / MILS_TO_IU;
                pin_local_y = -pin.position.y / MILS_TO_IU;
            }
            let (mut rx, mut ry) = (pin_local_x, pin_local_y);
            match pending.angle {
                90 => {
                    rx = -pin_local_y;
                    ry = pin_local_x;
                }
                180 => {
                    rx = -pin_local_x;
                    ry = -pin_local_y;
                }
                270 => {
                    rx = pin_local_y;
                    ry = -pin_local_x;
                }
                _ => {}
            }
            if pending.mirror != 0 {
                rx = -rx;
            }
            let position = self.to_kicad(pending.x + rx, pending.y + ry);
            self.screen.items.push(SchItem::NoConnect(NoConnect { position, uuid: Kiid::random() }));
            return;
        }

        let source_attr = find_attr(&pending.attrs, "source");
        if !source_attr.is_empty() && source_attr.ends_with(".sch") {
            self.import_hierarchical_sheet(&pending, &source_attr);
            return;
        }

        let mut lib_sym = match (pending.embedded, &pending.embedded_sym) {
            (true, Some(embedded)) => {
                self.lib_symbols.insert(pending.basename.clone(), embedded.clone());
                embedded.clone()
            }
            _ => self.get_or_load_symbol(&pending.basename),
        };

        let comp_symver = find_attr(&pending.attrs, "symversion");
        if !comp_symver.is_empty() {
            let sym_symver = self.sym_library.get(&pending.basename).map(|entry| entry.symversion.clone()).unwrap_or_default();
            if !sym_symver.is_empty() {
                let comp_major = to_long(comp_symver.split('.').next().unwrap_or("")).unwrap_or(0);
                let sym_major = to_long(sym_symver.split('.').next().unwrap_or("")).unwrap_or(0);
                if comp_major != sym_major {
                    let refdes = find_attr(&pending.attrs, "refdes");
                    let label = if refdes.is_empty() { pending.basename.clone() } else { refdes };
                    self.reports.push(format!(
                        "Symbol version mismatch for '{label}' ({}): schematic has symversion {comp_symver}, library symbol has symversion {sym_symver}.",
                        pending.basename
                    ));
                }
            }
        }

        let sym_net_attr = self.sym_library.get(&pending.basename).map(|entry| entry.net_attr.clone()).unwrap_or_default();
        let is_power_sym = !sym_net_attr.is_empty();
        let mut power_net_name = String::new();
        if is_power_sym {
            let schematic_net = find_attr(&pending.attrs, "net");
            let effective_net = if schematic_net.is_empty() { sym_net_attr } else { schematic_net };
            power_net_name = match effective_net.find(':') {
                Some(colon) => effective_net[..colon].to_string(),
                None => effective_net,
            };
            lib_sym.power = PowerKind::Global;
            lib_sym.show_pin_names = false;
            lib_sym.show_pin_numbers = false;
            if let Some(field) = lib_sym.field_mut(FieldId::Reference) {
                field.set_text("#PWR");
                field.text.visible = false;
            }
            if let Some(field) = lib_sym.field_mut(FieldId::Value) {
                field.set_text(&power_net_name);
                field.text.visible = true;
            }
            for pin in lib_pins_mut(&mut lib_sym) {
                pin.set_name(&power_net_name);
                pin.kind = PinType::PowerIn;
            }
        }

        let lib_id = LibId { lib_nickname: self.lib_name(), item_name: lib_sym.name.clone() };
        let pos = self.to_kicad(pending.x, pending.y);
        let mut symbol = new_symbol(&lib_sym, lib_id, &self.root_path, 1);
        symbol.move_by(pos);
        symbol.transform.set_orientation(to_kicad_orientation(pending.angle, pending.mirror));

        if is_power_sym {
            self.power_counter += 1;
            let power_ref = format!("#PWR{:04}", self.power_counter);
            crate::sch::annotate::set_ref(&mut symbol, &self.root_path, &power_ref, false);
            let reference = symbol.field_mut(FieldId::Reference);
            reference.set_text(&power_ref);
            reference.text.visible = false;
            let value = symbol.field_mut(FieldId::Value);
            value.set_text(&power_net_name);
            value.text.visible = true;
        }

        if find_attr(&pending.attrs, "graphical") == "1" {
            symbol.excluded_from_bom = true;
            symbol.excluded_from_board = true;
            symbol.excluded_from_sim = true;
        }

        let refdes = find_attr(&pending.attrs, "refdes");
        let value = find_attr(&pending.attrs, "value");
        let footprint = find_attr(&pending.attrs, "footprint");

        if !is_power_sym && !refdes.is_empty() {
            crate::sch::annotate::set_ref(&mut symbol, &self.root_path, &refdes, false);
            symbol.field_mut(FieldId::Reference).set_text(&refdes);
            if let Some(attr) = find_attr_struct(&pending.attrs, "refdes") {
                let at = field_text_pos(&symbol, self.to_kicad(attr.x, attr.y));
                let size = to_kicad_dist(attr.size * 10);
                let field = symbol.field_mut(FieldId::Reference);
                field.text.pos = at;
                field.text.set_text_size(V2::new(size, size), true);
                field.text.visible = attr.visible;
            }
        }

        if !is_power_sym && !value.is_empty() {
            symbol.field_mut(FieldId::Value).set_text(&value);
            if let Some(attr) = find_attr_struct(&pending.attrs, "value") {
                let at = field_text_pos(&symbol, self.to_kicad(attr.x, attr.y));
                let size = to_kicad_dist(attr.size * 10);
                let field = symbol.field_mut(FieldId::Value);
                field.text.pos = at;
                field.text.set_text_size(V2::new(size, size), true);
                field.text.visible = attr.visible;
            }
        }

        if !footprint.is_empty() {
            symbol.field_mut(FieldId::Footprint).set_text(&footprint);
        }

        let documentation = find_attr(&pending.attrs, "documentation");
        if !documentation.is_empty() {
            symbol.field_mut(FieldId::Datasheet).set_text(&documentation);
        }

        if let Some(attr) = find_attr_struct(&pending.attrs, "description") && !attr.value.is_empty() {
            let at = field_text_pos(&symbol, self.to_kicad(attr.x, attr.y));
            let size = to_kicad_dist(attr.size * 10);
            let field = symbol.field_mut(FieldId::Description);
            field.set_text(&attr.value);
            field.text.visible = attr.visible;
            if attr.visible {
                field.text.pos = at;
                field.text.set_text_size(V2::new(size, size), true);
            }
        }

        let mut net_pairs: Vec<(String, String)> = Vec::new();
        if !is_power_sym {
            for attr in pending.attrs.iter().filter(|attr| attr.name == "net") {
                if let Some(colon) = attr.value.find(':') {
                    net_pairs.push((attr.value[..colon].to_string(), attr.value[colon + 1..].to_string()));
                }
            }
        }

        for attr in &pending.attrs {
            if matches!(
                attr.name.as_str(),
                "refdes" | "value" | "footprint" | "net" | "device" | "symversion" | "documentation" | "description" | "graphical" | "slot" | "numslots" | "slotdef"
            ) {
                continue;
            }
            let ordinal = symbol.next_field_ordinal();
            let mut field = Field::new(FieldId::User, &attr.name, ordinal);
            field.set_text(&attr.value);
            field.text.visible = attr.visible;
            field.text.pos = field_text_pos(&symbol, pos);
            symbol.fields.push(field);
        }

        let pin_positions: Vec<V2> = lib_pins(&lib_sym)
            .map(|pin| transform_coordinate(&symbol.transform, pin.position) + symbol.position)
            .collect();
        for pin_pos in pin_positions {
            self.track_endpoint(pin_pos.x / MILS_TO_IU, self.max_y - pin_pos.y / MILS_TO_IU);
        }

        let mut private_sym = lib_sym.clone();
        let slot_str = find_attr(&pending.attrs, "slot");
        if let Some(slot_num) = to_long(&slot_str).filter(|&slot| slot > 0) {
            let mut target_slot_def = String::new();
            for attr in pending.attrs.iter().filter(|attr| attr.name == "slotdef") {
                let Some(colon) = attr.value.find(':') else { continue };
                if to_long(&attr.value[..colon]) == Some(slot_num) {
                    target_slot_def = attr.value[colon + 1..].to_string();
                    break;
                }
            }
            if !target_slot_def.is_empty() {
                let mut slot_tok = Tokenizer::with_delimiters(&target_slot_def, ",");
                let mut slot_pins: Vec<String> = Vec::new();
                while slot_tok.has_more_tokens() {
                    slot_pins.push(slot_tok.next_token());
                }
                for (pin, slot_pin) in lib_pins_mut(&mut private_sym).zip(&slot_pins) {
                    pin.set_number(trim_right(slot_pin));
                }
            }
        }

        for (netname, pinnumber) in net_pairs {
            self.net_attr_records.push(NetAttrRecord {
                netname,
                pinnumber,
                lib: private_sym.clone(),
                position: symbol.position,
                transform: symbol.transform,
            });
        }

        append_symbol(&mut self.screen, symbol, private_sym);
    }

    fn import_hierarchical_sheet(&mut self, pending: &Pending, source_file: &str) {
        let source_path = Path::new(source_file);
        let full_path = if source_path.is_absolute() {
            source_path.to_path_buf()
        } else {
            let dir = self.file.parent().map(Path::to_path_buf).unwrap_or_default();
            dir.join(source_path.file_name().map(PathBuf::from).unwrap_or_default())
        };
        let exists = full_path.is_file();
        if !exists {
            self.reports.push(format!("Hierarchical source '{source_file}' not found, creating empty sheet."));
        }
        if self.import_stack.contains(&normalize(&full_path)) {
            self.reports.push(format!("Circular hierarchy detected for '{source_file}', skipping."));
            return;
        }

        let pos = self.to_kicad(pending.x, pending.y);
        let size = V2::new(mils_to_iu(2000.0), mils_to_iu(1500.0));
        let mut sheet = new_sheet(pos, size);
        let refdes = find_attr(&pending.attrs, "refdes");
        let name = if refdes.is_empty() {
            full_path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
        } else {
            refdes
        };
        set_sheet_field(&mut sheet, FieldId::SheetName, &name);
        set_sheet_field(&mut sheet, FieldId::SheetFilename, source_file);

        let ordinal = self.sheet_count();
        self.screen.items.push(SchItem::Sheet(sheet));
        if exists {
            self.deferred_sheets.push(DeferredSheet { sheet_ordinal: ordinal, source_file: full_path });
        }
    }

    fn sheet_count(&self) -> usize {
        self.screen.items.iter().filter(|item| matches!(item, SchItem::Sheet(_))).count()
    }

    pub fn post_process(&mut self) {
        self.flush_pending_component();
        self.process_net_attributes();
        self.add_bus_entries();
        self.add_junctions();
        self.load_deferred_sheets();
    }

    fn process_net_attributes(&mut self) {
        let records = std::mem::take(&mut self.net_attr_records);
        for record in &records {
            let Some(pin) = lib_pins(&record.lib).find(|pin| pin.number == record.pinnumber) else { continue };
            let pin_pos = transform_coordinate(&record.transform, pin.position) + record.position;
            let mut label = Label::new(LabelKind::Global);
            label.text.text = record.netname.clone();
            label.text.pos = pin_pos;
            if let Some(field) = label.fields.first_mut() {
                field.text.pos = pin_pos;
            }
            let text_size = to_kicad_dist(GEDA_DEFAULT_TEXT_SIZE_MILS / 2);
            label.text.set_text_size(V2::new(text_size, text_size), true);
            let pin_dir = match pin.orientation {
                PinOrientation::Right => V2::new(1, 0),
                PinOrientation::Left => V2::new(-1, 0),
                PinOrientation::Up => V2::new(0, -1),
                PinOrientation::Down => V2::new(0, 1),
            };
            let world_dir = transform_coordinate(&record.transform, pin_dir);
            let spin = if world_dir.x.abs() >= world_dir.y.abs() {
                if world_dir.x > 0 { SpinStyle::Left } else { SpinStyle::Right }
            } else if world_dir.y > 0 {
                SpinStyle::Up
            } else {
                SpinStyle::Bottom
            };
            let centers_vertically = label.centers_vertically();
            set_spin_style(&mut label.text, spin, centers_vertically);
            self.screen.items.push(SchItem::Label(label));
        }
        self.net_attr_records = records;
    }

    fn add_junctions(&mut self) {
        let wire_segs: Vec<(V2, V2)> = self
            .screen
            .items
            .iter()
            .filter_map(|item| match item {
                SchItem::Line(line) if line.layer == LineLayer::Wire => Some((line.start, line.end)),
                _ => None,
            })
            .collect();
        let mut junction_pts: BTreeSet<(i32, i32)> = BTreeSet::new();
        for (&pos, &count) in &self.net_endpoints {
            if count >= 3 {
                junction_pts.insert(pos);
            }
        }
        let endpoints: Vec<(i32, i32)> = self.net_endpoints.keys().copied().collect();
        for pos in endpoints {
            if junction_pts.contains(&pos) {
                continue;
            }
            let pt = self.to_kicad(pos.0, pos.1);
            for &(seg_start, seg_end) in &wire_segs {
                if pt == seg_start || pt == seg_end {
                    continue;
                }
                let is_horizontal = seg_start.y == seg_end.y;
                let is_vertical = seg_start.x == seg_end.x;
                if !is_horizontal && !is_vertical {
                    continue;
                }
                let mut on_seg = false;
                if is_horizontal && pt.y == seg_start.y {
                    let (min_x, max_x) = (seg_start.x.min(seg_end.x), seg_start.x.max(seg_end.x));
                    on_seg = pt.x > min_x && pt.x < max_x;
                } else if is_vertical && pt.x == seg_start.x {
                    let (min_y, max_y) = (seg_start.y.min(seg_end.y), seg_start.y.max(seg_end.y));
                    on_seg = pt.y > min_y && pt.y < max_y;
                }
                if on_seg {
                    junction_pts.insert(pos);
                    break;
                }
            }
        }
        for (gx, gy) in junction_pts {
            let position = self.to_kicad(gx, gy);
            self.screen.items.push(SchItem::Junction(Junction {
                position,
                diameter: 0,
                color: crate::sch::common::Color::UNSPECIFIED,
                uuid: Kiid::random(),
            }));
        }
    }

    fn add_bus_entries(&mut self) {
        if self.bus_segments.is_empty() {
            return;
        }
        let mut wire_endpoints: Vec<(V2, usize)> = Vec::new();
        for (index, item) in self.screen.items.iter().enumerate() {
            if let SchItem::Line(line) = item && line.layer == LineLayer::Wire {
                wire_endpoints.push((line.start, index));
                wire_endpoints.push((line.end, index));
            }
        }
        let entry_size = mils_to_iu(DEFAULT_SCH_ENTRY_SIZE);
        let buses: Vec<(V2, V2, i32)> = self.bus_segments.iter().map(|bus| (bus.start, bus.end, bus.ripper_dir)).collect();
        for (bus_start, bus_end, ripper_dir) in buses {
            let bus_is_horizontal = bus_start.y == bus_end.y;
            let bus_is_vertical = bus_start.x == bus_end.x;
            if !bus_is_horizontal && !bus_is_vertical {
                continue;
            }
            for &(pt, wire_index) in &wire_endpoints {
                let on_bus = if bus_is_horizontal {
                    let (min_x, max_x) = (bus_start.x.min(bus_end.x), bus_start.x.max(bus_end.x));
                    pt.y == bus_start.y && pt.x >= min_x && pt.x <= max_x
                } else {
                    let (min_y, max_y) = (bus_start.y.min(bus_end.y), bus_start.y.max(bus_end.y));
                    pt.x == bus_start.x && pt.y >= min_y && pt.y <= max_y
                };
                if !on_bus {
                    continue;
                }
                let SchItem::Line(wire) = &self.screen.items[wire_index] else { continue };
                let other_end = if wire.start == pt { wire.end } else { wire.start };
                let (dx, dy);
                if bus_is_horizontal {
                    dy = if other_end.y < pt.y { -entry_size } else { entry_size };
                    let mut sign = ripper_dir;
                    if sign == 0 {
                        let bus_mid_x = (bus_start.x + bus_end.x) / 2;
                        sign = if pt.x <= bus_mid_x { 1 } else { -1 };
                    }
                    dx = sign * entry_size;
                } else {
                    dx = if other_end.x < pt.x { -entry_size } else { entry_size };
                    let mut sign = ripper_dir;
                    if sign == 0 {
                        let bus_mid_y = (bus_start.y + bus_end.y) / 2;
                        sign = if pt.y <= bus_mid_y { 1 } else { -1 };
                    }
                    dy = sign * entry_size;
                }
                let mut entry = BusEntry::new();
                entry.position = pt;
                entry.size = V2::new(dx, dy);
                let entry_tip = pt + V2::new(dx, dy);
                let SchItem::Line(wire) = &mut self.screen.items[wire_index] else { continue };
                if wire.start == pt {
                    wire.start = entry_tip;
                } else {
                    wire.end = entry_tip;
                }
                self.screen.items.push(SchItem::BusEntry(entry));
            }
        }
    }

    fn sub_importer(&self, source_file: &Path, with_properties: bool, copy_attrs: bool) -> SchIoGeda {
        let properties = if with_properties { self.properties.clone() } else { Default::default() };
        let mut sub = SchIoGeda::new(crate::sch::screen::Screen::new(), &self.project_name, self.root_path.clone(), properties);
        sub.file = source_file.to_path_buf();
        for (name, entry) in &self.sym_library {
            let mut copy = SymEntry { path: entry.path.clone(), ..SymEntry::default() };
            if copy_attrs {
                copy.symversion = entry.symversion.clone();
                copy.net_attr = entry.net_attr.clone();
            }
            sub.sym_library.insert(name.clone(), copy);
        }
        sub.sym_library_initialized = self.sym_library_initialized;
        sub
    }

    fn load_deferred_sheets(&mut self) {
        let deferred = std::mem::take(&mut self.deferred_sheets);
        for item in &deferred {
            let mut sub = self.sub_importer(&item.source_file, true, false);
            sub.import_stack = self.import_stack.clone();
            sub.import_stack.insert(normalize(&self.file));
            let result = sub.load_schematic_file(&item.source_file);
            if let Err(error) = result {
                self.reports.push(format!("Failed to load sub-schematic '{}': {}", item.source_file.display(), error.0));
            }
            for (name, entry) in std::mem::take(&mut sub.sym_library) {
                self.sym_library.entry(name).or_insert(entry);
            }
            self.reports.append(&mut sub.reports);
            let node = sub.into_node(item.source_file.clone());
            self.children.push((item.sheet_ordinal, node));
        }
        self.deferred_sheets = deferred;
    }

    pub fn fit_page_to_content(&mut self) {
        let bbox = content_bbox(&self.screen);
        if bbox.width() == 0 || bbox.height() == 0 {
            return;
        }
        let size = bbox.size();
        let target = V2::new(size.x as i32 + mils_to_iu(1500.0), size.y as i32 + mils_to_iu(1500.0));
        let page_size = page_size_iu(&self.screen);
        let width = (page_size.x < target.x).then(|| iu_to_mils(target.x));
        let height = (page_size.y < target.y).then(|| iu_to_mils(target.y));
        set_page_size_mils(&mut self.screen, width, height);
        let page_size = page_size_iu(&self.screen);
        let mut translation = V2::new(page_size.x / 2, page_size.y / 2) - bbox.centre();
        let grid = mils_to_iu(100.0);
        translation.x -= translation.x % grid;
        translation.y -= translation.y % grid;
        for item in &mut self.screen.items {
            move_item(item, translation);
        }
    }

    pub fn load_additional_schematics(&mut self) {
        let Some(additional) = self.properties.get("additional_schematics").cloned() else { return };
        let mut tok = Tokenizer::with_delimiters(&additional, ";");
        let mut sheet_y = mils_to_iu(500.0);
        let sheet_spacing = mils_to_iu(2000.0);
        let mut page_num = 2;
        while tok.has_more_tokens() {
            let file_path = PathBuf::from(tok.next_token());
            let pos = V2::new(mils_to_iu(500.0), sheet_y);
            let size = V2::new(mils_to_iu(2000.0), mils_to_iu(1500.0));
            let mut sub_sheet = new_sheet(pos, size);
            let full_name = file_path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            set_sheet_field(&mut sub_sheet, FieldId::SheetName, &format!("Page {page_num}"));
            set_sheet_field(&mut sub_sheet, FieldId::SheetFilename, &full_name);
            let ordinal = self.sheet_count();
            self.screen.items.push(SchItem::Sheet(sub_sheet));

            if file_path.is_file() {
                let mut sub = self.sub_importer(&file_path, false, true);
                if let Err(error) = sub.load_schematic_file(&file_path) {
                    self.reports.push(format!("Failed to load page '{full_name}': {}", error.0));
                }
                self.reports.append(&mut sub.reports);
                let node = sub.into_node(file_path.clone());
                self.children.push((ordinal, node));
            }
            sheet_y += sheet_spacing;
            page_num += 1;
        }
    }

    pub fn into_node(self, file: PathBuf) -> ScreenNode {
        ScreenNode { screen: self.screen, file, children: self.children }
    }
}

pub fn content_bbox(screen: &Screen) -> Box2I {
    let settings = DrawingSettings::default();
    let max_error = settings.max_error;
    let field_shown = |field: &Field| field_shown_text(field, &field.text.text);
    let mut bbox = Box2I::default();
    for item in &screen.items {
        let item_box = match item {
            SchItem::Symbol(symbol) => symbol_bbox(symbol, screen.lib_symbols.get(&symbol.sch_symbol_library_name()), max_error, &field_shown),
            SchItem::Sheet(sheet) => sheet_bbox(sheet, &settings, &field_shown),
            SchItem::Label(label) => label_bbox(label, &unescape_string(&label.text.text), &settings, &field_shown),
            SchItem::Line(line) => line_bbox(line, &settings),
            SchItem::Shape(shape) => shape_bbox(shape, max_error),
            SchItem::Text(text) => text_bbox(&text.text, &unescape_string(&text.text.text)),
            SchItem::Junction(junction) => junction_bbox(junction, &settings),
            SchItem::NoConnect(no_connect) => no_connect_bbox(no_connect, &settings),
            SchItem::BusEntry(entry) => bus_entry_bbox(entry, &settings),
            SchItem::Bitmap(bitmap) => bitmap_bbox(bitmap),
            _ => continue,
        };
        bbox.merge(&item_box);
    }
    bbox
}

fn set_sheet_field(sheet: &mut Sheet, id: FieldId, text: &str) {
    if let Some(field) = sheet.fields.iter_mut().find(|field| field.id == id) {
        field.set_text(text);
    }
}

fn new_sheet(position: V2, size: V2) -> Sheet {
    let mut sheet = Sheet::new();
    sheet.position = position;
    sheet.size = size;
    sheet.set_fields(vec![Field::new(FieldId::SheetName, "Sheetname", 0), Field::new(FieldId::SheetFilename, "Sheetfile", 0)]);
    sheet_autoplace_fields(&mut sheet, &DrawingSettings::default());
    sheet
}
