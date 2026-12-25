// Port of KiCad 10.0.8 eeschema/sch_io/altium/sch_io_altium.cpp: ParseComponent, ParseTemplate, ParsePin, ParseLabel,
// ParseTextFrame, ParseNote, AddTextBox, AddLibTextBox, ParseDesignator, ParseLibDesignator, ParseParameter,
// ParseLibParameter, ParseImplementation.

use std::collections::BTreeMap;

use crate::font::text::pen_size_for_bold;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::annotate::set_ref;
use crate::sch::common::{Color, EdaText, FillType, HAlign, LibId, LineStyle, Stroke};
use crate::sch::field::{Field, FieldId};
use crate::sch::format::mils_to_iu;
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin, PinOrientation, PinShape, PinType};
use crate::sch::screen::SchItem;
use crate::sch::symbol::{Symbol, SYM_MIRROR_Y, SYM_ORIENT_0, SYM_ORIENT_180, SYM_ORIENT_270, SYM_ORIENT_90};
use crate::sch::text::{Text, TextBox, TextBoxLayer};
use crate::sch::transform::symbol_set_orientation;

use super::parser_sch::{
    frame_alignment, orientation, pin_electrical, pin_symbol, AschDesignator, AschImplementation, AschLabel, AschNote, AschParameter,
    AschPin, AschSymbol, AschTemplate, AschTextFrame, AschSheetFont,
};
use super::pcb_board::win_file_name;
use super::props_utils::Props;
use super::parser_utils::{
    altium_pin_designator_to_kicad, altium_pin_names_to_kicad, altium_sch_special_strings_to_kicad_variables, altium_to_kicad_lib_id,
};
use super::sch_helpers::{
    adjust_field_for_symbol_orientation, adjust_text_for_symbol_orientation, color_of, get_color_from_int, set_text_positioning,
    DEFAULT_PINNAME_SIZE, DEFAULT_PINNUM_SIZE,
};
use super::sch_loader::{ItemRef, SchLoader, Sev, Slot};

pub const DEFAULT_TEXT_SIZE: f64 = 50.0;

pub fn set_bold(text: &mut EdaText, bold: bool) {
    if text.bold != bold && bold {
        text.thickness = pen_size_for_bold(text.size.x.min(text.size.y));
    }
    text.bold = bold;
}

pub fn before_last(text: &str, separator: char) -> String {
    text.rfind(separator).map(|at| text[..at].to_string()).unwrap_or_default()
}

pub fn sch_lib_id(id: &crate::pcb::footprint::LibId) -> LibId {
    LibId { lib_nickname: id.library.clone(), item_name: id.item.clone() }
}

pub fn set_lib_description(symbol: &mut LibSymbol, text: &str) {
    symbol.field_mut(FieldId::Description).expect("a library symbol has a description field").set_text(text);
}

fn square(size: i32) -> V2 {
    V2::new(size, size)
}

impl SchLoader<'_> {
    pub fn sheet_font(&self, font_id: i32) -> Option<AschSheetFont> {
        let sheet = self.altium_sheet.as_ref()?;
        let index = usize::try_from(font_id).ok().filter(|&id| id > 0 && id <= sheet.fonts.len())?;
        Some(sheet.fonts[index - 1].clone())
    }

    pub fn apply_sheet_font(text: &mut EdaText, font: &AschSheetFont) {
        text.set_text_size(square(font.size / 2), true);
        set_bold(text, font.bold);
        text.italic = font.italic;
    }

    pub fn sheet_name_or_root(&self) -> String {
        let name = self.current_sheet_name();
        if name.is_empty() { "root".to_string() } else { name }
    }

    pub fn get_lib_name(&mut self) -> String {
        if self.lib_name.is_empty() {
            let mut name = self.project_name.clone();
            if name.is_empty() {
                name = self
                    .root_file_path
                    .as_ref()
                    .and_then(|path| path.file_stem())
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_default();
            }
            if name.is_empty() {
                name = "noname".to_string();
            }
            name.push_str("-altium-import");
            self.lib_name = crate::import::common::string_utils::fix_illegal_library_name_chars(&name);
        }
        self.lib_name.clone()
    }

    pub fn parse_component(&mut self, index: i32, props: &Props) {
        let sheet_name = self.sheet_name_or_root();
        let elem = AschSymbol::new(props);
        if let Some(current) = self.components.get(&index) {
            let message = format!(
                "Symbol '{}' in sheet '{}' at index {} replaced with symbol \"{}\".",
                current.libreference, sheet_name, index, elem.libreference
            );
            self.message(message, Sev::Error);
        }
        self.components.insert(index, elem.clone());

        let (name, lib_id) = if !elem.sourcelibraryname.is_empty() && !elem.libreference.is_empty() {
            let name = elem.libreference.clone();
            let lib_id = altium_to_kicad_lib_id(&win_file_name(&elem.sourcelibraryname).1, &name);
            (name, lib_id)
        } else {
            let mut name = format!(
                "{}_{}{}_{}_{}",
                sheet_name,
                elem.orientation,
                if elem.is_mirrored { "_mirrored" } else { "" },
                elem.libreference,
                elem.sourcelibraryname
            );
            if elem.displaymodecount > 1 {
                name.push_str(&format!("_{}", elem.displaymode));
            }
            let lib_name = self.get_lib_name();
            let lib_id = altium_to_kicad_lib_id(&lib_name, &name);
            (name, lib_id)
        };
        let lib_id = sch_lib_id(&lib_id);

        let mut ksymbol = LibSymbol::new("");
        ksymbol.name = name;
        ksymbol.lib_id.item_name = ksymbol.name.clone();
        set_lib_description(&mut ksymbol, &elem.componentdescription);
        ksymbol.lib_id = lib_id.clone();
        ksymbol.set_unit_count((elem.partcount - 1).max(1), true);
        let unit_count = ksymbol.unit_count;
        self.lib_symbols.insert(index, ksymbol);

        let mut symbol = Symbol::new();
        symbol.move_by(elem.location + self.sheet_offset - symbol.position);
        for field in &mut symbol.fields {
            field.text.visible = false;
        }
        let mut orient = SYM_ORIENT_0;
        match elem.orientation {
            0 => orient = SYM_ORIENT_0,
            1 => orient = SYM_ORIENT_90,
            2 => orient = SYM_ORIENT_180,
            3 => orient = SYM_ORIENT_270,
            _ => {}
        }
        if elem.is_mirrored {
            orient += SYM_MIRROR_Y;
        }
        symbol_set_orientation(&mut symbol, orient);
        symbol.lib_id = lib_id;
        symbol.unit = if unit_count > 1 { elem.currentpartid.max(1) } else { 1 };
        symbol.field_mut(FieldId::Description).set_text(&elem.componentdescription);

        let uuid = symbol.uuid;
        let screen = self.current_screen();
        let at = self.append(SchItem::Symbol(symbol));
        self.symbols.insert(index, ItemRef { screen, item: at });
        if !elem.uniqueid.is_empty() {
            self.symbol_to_uid.insert(uuid, elem.uniqueid.clone());
        }
    }

    pub fn parse_template(&mut self, index: i32, props: &Props) {
        let template = AschTemplate::new(props);
        self.templates.entry(index).or_insert(template);
    }

    pub fn parse_pin(&mut self, props: &Props, symbols: &mut Vec<LibSymbol>) {
        let elem = AschPin::new(props);
        let Some(target) = self.resolve_lib_target(symbols, &elem.owner, "Pin") else { return };
        if matches!(target.slot, Slot::Component(_)) && !self.is_component_part_visible(&elem.owner) {
            return;
        }

        let mut pin = Pin::new();
        pin.name_text_size = mils_to_iu(DEFAULT_PINNAME_SIZE);
        pin.number_text_size = mils_to_iu(DEFAULT_PINNUM_SIZE);
        pin.unit = elem.owner.ownerpartid.max(0);
        pin.set_name(&altium_pin_names_to_kicad(&elem.name));
        pin.set_number(&altium_pin_designator_to_kicad(&elem.designator));
        pin.length = elem.pinlength;
        if elem.hidden {
            pin.visible = false;
        }
        if !elem.show_designator {
            pin.number_text_size = 0;
        }
        if !elem.show_pin_name {
            pin.name_text_size = 0;
        }

        let mut body_end = elem.location;
        let mut pin_location = elem.kicad_location;
        match elem.orientation {
            orientation::RIGHTWARDS => pin.orientation = PinOrientation::Left,
            orientation::UPWARDS => pin.orientation = PinOrientation::Down,
            orientation::LEFTWARDS => pin.orientation = PinOrientation::Right,
            orientation::DOWNWARDS => pin.orientation = PinOrientation::Up,
            _ => self.message("Pin has unexpected orientation.", Sev::Warning),
        }
        if let Some(owner) = target.owner {
            pin_location = self.relative_position(pin_location + self.sheet_offset, owner);
            body_end = self.relative_position(body_end + self.sheet_offset, owner);
            let dir = body_end - pin_location;
            pin.orientation = if dir.x.abs() >= dir.y.abs() {
                if dir.x > 0 { PinOrientation::Right } else { PinOrientation::Left }
            } else if dir.y > 0 {
                PinOrientation::Down
            } else {
                PinOrientation::Up
            };
        }
        pin.position = pin_location;

        pin.kind = match elem.electrical {
            pin_electrical::PIN_INPUT => PinType::Input,
            pin_electrical::BIDI => PinType::Bidi,
            pin_electrical::OUTPUT => PinType::Output,
            pin_electrical::OPEN_COLLECTOR => PinType::OpenCollector,
            pin_electrical::PASSIVE => PinType::Passive,
            pin_electrical::TRISTATE => PinType::TriState,
            pin_electrical::OPEN_EMITTER => PinType::OpenEmitter,
            pin_electrical::POWER => PinType::PowerIn,
            _ => {
                self.message("Pin has unexpected electrical type.", Sev::Warning);
                PinType::Unspecified
            }
        };
        if elem.symbol_outer_edge == pin_symbol::UNKNOWN {
            self.message("Pin has unexpected outer edge type.", Sev::Warning);
        }
        if elem.symbol_inner_edge == pin_symbol::UNKNOWN {
            self.message("Pin has unexpected inner edge type.", Sev::Warning);
        }
        let clock = elem.symbol_inner_edge == pin_symbol::CLOCK;
        pin.shape = if elem.symbol_outer_edge == pin_symbol::NEGATED {
            if clock { PinShape::InvertedClock } else { PinShape::Inverted }
        } else if elem.symbol_outer_edge == pin_symbol::LOW_INPUT {
            if clock { PinShape::ClockLow } else { PinShape::InputLow }
        } else if elem.symbol_outer_edge == pin_symbol::LOW_OUTPUT {
            PinShape::OutputLow
        } else if clock {
            PinShape::Clock
        } else {
            PinShape::Line
        };

        self.lib_mut(symbols, &target).items.push(LibItem::Pin(pin));
    }

    pub fn parse_label(&mut self, props: &Props, symbols: &mut Vec<LibSymbol>, font_sizes: &[i32]) {
        let elem = AschLabel::new(props);
        if symbols.is_empty() && self.should_put_item_on_sheet(elem.owner.ownerindex) {
            let overrides: BTreeMap<String, String> = [
                ("APPLICATION_BUILDNUMBER", "KICAD_VERSION"),
                ("SHEETNUMBER", "#"),
                ("SHEETTOTAL", "##"),
                ("TITLE", "TITLE"),
                ("REVISION", "REVISION"),
                ("DATE", "ISSUE_DATE"),
                ("CURRENTDATE", "CURRENT_DATE"),
                ("COMPANYNAME", "COMPANY"),
                ("DOCUMENTNAME", "FILENAME"),
                ("DOCUMENTFULLPATHANDNAME", "FILEPATH"),
                ("PROJECTNAME", "PROJECTNAME"),
            ]
            .into_iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
            let mut item = Text::new(Kiid::random());
            item.text.text = altium_sch_special_strings_to_kicad_variables(&elem.text, &overrides);
            item.text.pos = elem.location + self.sheet_offset;
            set_text_positioning(&mut item.text, elem.justification, elem.orientation);
            if let Some(font) = self.sheet_font(elem.font_id) {
                Self::apply_sheet_font(&mut item.text, &font);
            }
            self.append(SchItem::Text(item));
            return;
        }

        let Some(target) = self.resolve_lib_target(symbols, &elem.owner, "Label") else { return };
        let mut item = Text::new(Kiid::random());
        item.text.text = elem.text.clone();
        item.text.pos = self.lib_position(&target, elem.location);
        item.unit = elem.owner.ownerpartid.max(0);
        set_text_positioning(&mut item.text, elem.justification, elem.orientation);
        if target.owner.is_some() && let Some(component) = self.components.get(&elem.owner.ownerindex) {
            adjust_text_for_symbol_orientation(&mut item.text, component.orientation, component.is_mirrored);
        }
        if let Some(font) = self.sheet_font(elem.font_id) {
            Self::apply_sheet_font(&mut item.text, &font);
        } else if let Some(&size) = usize::try_from(elem.font_id).ok().filter(|&id| id > 0).and_then(|id| font_sizes.get(id - 1)) {
            item.text.set_text_size(square(size), true);
        }
        self.lib_mut(symbols, &target).items.push(LibItem::Text(item));
    }

    pub fn parse_text_frame(&mut self, props: &Props, symbols: &mut Vec<LibSymbol>, font_sizes: &[i32]) {
        let elem = AschTextFrame::new(props);
        if symbols.is_empty() && self.should_put_item_on_sheet(elem.owner.ownerindex) {
            self.add_text_box(&elem);
        } else {
            self.add_lib_text_box(&elem, symbols, font_sizes);
        }
    }

    pub fn parse_note(&mut self, props: &Props) {
        let elem = AschNote::new(props);
        self.add_text_box(&elem.frame);
    }

    fn frame_alignment(alignment: i32) -> HAlign {
        match alignment {
            frame_alignment::CENTER => HAlign::Center,
            frame_alignment::RIGHT => HAlign::Right,
            _ => HAlign::Left,
        }
    }

    pub fn add_text_box(&mut self, elem: &AschTextFrame) {
        let mut text_box = TextBox::new(TextBoxLayer::Notes, Kiid::random());
        text_box.start = elem.top_right + self.sheet_offset;
        text_box.end = elem.bottom_left + self.sheet_offset;
        text_box.text.text = elem.text.clone();
        text_box.fill.color = color_of(get_color_from_int(elem.area_color));
        text_box.fill.kind = if elem.is_solid { FillType::Color } else { FillType::None };
        let mut stroke = Stroke::new(if elem.show_border { 0 } else { -1 }, LineStyle::Default);
        stroke.color = color_of(get_color_from_int(elem.border_color));
        text_box.stroke = stroke;
        text_box.text.h_align = Self::frame_alignment(elem.alignment);
        if let Some(font) = self.sheet_font(elem.font_id) {
            Self::apply_sheet_font(&mut text_box.text, &font);
        }
        self.append(SchItem::TextBox(text_box));
    }

    pub fn add_lib_text_box(&mut self, elem: &AschTextFrame, symbols: &mut Vec<LibSymbol>, font_sizes: &[i32]) {
        let Some(target) = self.resolve_lib_target(symbols, &elem.owner, "Label") else { return };
        let mut text_box = TextBox::new(TextBoxLayer::Device, Kiid::random());
        text_box.unit = elem.owner.ownerpartid.max(0);
        match target.owner {
            None => {
                text_box.start = elem.top_right;
                text_box.end = elem.bottom_left;
            }
            Some(owner) => {
                text_box.start = self.relative_position(elem.top_right + self.sheet_offset, owner);
                text_box.end = self.relative_position(elem.bottom_left + self.sheet_offset, owner);
            }
        }
        text_box.text.text = elem.text.clone();
        text_box.fill.color = color_of(get_color_from_int(elem.area_color));
        text_box.fill.kind = if elem.is_solid { FillType::Color } else { FillType::None };
        text_box.stroke = if elem.show_border {
            let mut stroke = Stroke::new(0, LineStyle::Default);
            stroke.color = color_of(get_color_from_int(elem.border_color));
            stroke
        } else {
            Stroke { width: -1, style: LineStyle::Default, color: Color::UNSPECIFIED }
        };
        text_box.text.h_align = Self::frame_alignment(elem.alignment);
        if let Some(&size) = usize::try_from(elem.font_id).ok().filter(|&id| id > 0).and_then(|id| font_sizes.get(id - 1)) {
            text_box.text.set_text_size(square(size), true);
        }
        self.lib_mut(symbols, &target).items.push(LibItem::TextBox(text_box));
    }

    pub fn parse_designator(&mut self, props: &Props) {
        let elem = AschDesignator::new(props);
        let owner = elem.owner.ownerindex;
        if !self.lib_symbols.contains_key(&owner) {
            self.message(format!("Designator's owner ({owner}) not found."), Sev::Debug);
            return;
        }
        let path = self.sheet_path_kiids();
        let component = self.components.get(&owner).cloned();
        let position = elem.location + self.sheet_offset;
        let symbol = self.symbol_mut(owner);
        let empty_ref = elem.text.is_empty();
        set_ref(symbol, &path, if empty_ref { "#GRAPHIC" } else { &elem.text }, false);
        let visible = !empty_ref;
        symbol.field_mut(FieldId::Value).text.visible = visible;
        let field = symbol.field_mut(FieldId::Reference);
        field.text.visible = visible;
        field.text.pos = position;
        set_text_positioning(&mut field.text, elem.justification, elem.orientation);
        if let Some(component) = component {
            adjust_field_for_symbol_orientation(&mut field.text, component.orientation, component.is_mirrored);
        }
    }

    pub fn parse_lib_designator(&mut self, props: &Props, symbols: &mut [LibSymbol], font_sizes: &[i32]) {
        let elem = AschDesignator::new(props);
        for symbol in symbols {
            let reference = if elem.text.is_empty() { "X".to_string() } else { before_last(&elem.text, '?') };
            let field = symbol.field_mut(FieldId::Reference).expect("a library symbol has a reference field");
            field.set_text(&reference);
            field.text.pos = elem.location;
            set_text_positioning(&mut field.text, elem.justification, elem.orientation);
            if let Some(&size) = usize::try_from(elem.font_id).ok().filter(|&id| id > 0).and_then(|id| font_sizes.get(id - 1)) {
                field.text.set_text_size(square(size), true);
            }
        }
    }

    pub fn parse_parameter(&mut self, props: &Props) {
        let elem = AschParameter::new(props);
        let overrides: BTreeMap<String, String> =
            [("COMMENT", "VALUE"), ("VALUE", "ALTIUM_VALUE")].into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();

        if elem.owner.ownerindex <= 0 {
            if elem.text == "*" {
                return;
            }
            let name = elem.name.to_uppercase();
            match name.as_str() {
                "SHEETNUMBER" => self.set_page_number(&elem.text),
                "TITLE" => self.title_block_mut().title = elem.text.clone(),
                "REVISION" => self.title_block_mut().revision = elem.text.clone(),
                "DATE" => self.title_block_mut().date = elem.text.clone(),
                "COMPANYNAME" => self.title_block_mut().company = elem.text.clone(),
                _ => {
                    self.text_vars.insert(name, elem.text.clone());
                }
            }
            return;
        }

        let owner = elem.owner.ownerindex;
        if !self.lib_symbols.contains_key(&owner) {
            return;
        }
        let component = self.components.get(&owner).cloned();
        let position = elem.location + self.sheet_offset;
        let upper = elem.name.to_uppercase();
        let text = altium_sch_special_strings_to_kicad_variables(&elem.text, &overrides);
        let symbol = self.symbol_mut(owner);
        let index = if upper == "COMMENT" {
            symbol.fields.iter().position(|field| field.id == FieldId::Value).expect("a symbol has a value field")
        } else {
            let mut name = upper.clone();
            if name.is_empty() {
                let mut disambiguate = 1;
                loop {
                    name = format!("ALTIUM_UNNAMED_{disambiguate}");
                    disambiguate += 1;
                    if symbol.field_by_name(&name).is_none() {
                        break;
                    }
                }
            } else if name == "VALUE" {
                name = "ALTIUM_VALUE".to_string();
            }
            let ordinal = symbol.next_field_ordinal();
            symbol.fields.push(Field::new(FieldId::User, &name, ordinal));
            symbol.fields.len() - 1
        };
        let field = &mut symbol.fields[index];
        field.set_text(&text);
        field.text.pos = position;
        field.text.visible = !elem.is_hidden;
        field.show_name = elem.is_show_name;
        set_text_positioning(&mut field.text, elem.justification, elem.orientation);
        if let Some(component) = component {
            adjust_field_for_symbol_orientation(&mut field.text, component.orientation, component.is_mirrored);
        }
    }

    pub fn parse_lib_parameter(&mut self, props: &Props, symbols: &mut [LibSymbol], font_sizes: &[i32]) {
        let elem = AschParameter::new(props);
        if elem.owner.ownerpartid != 1 && elem.owner.ownerpartid != -1 {
            return;
        }
        if elem.owner.ownerindex != -1 {
            return;
        }
        let overrides: BTreeMap<String, String> = [("COMMENT".to_string(), "VALUE".to_string())].into_iter().collect();
        for symbol in symbols {
            let upper = elem.name.to_uppercase();
            let index = if upper == "COMMENT" {
                symbol.fields.iter().position(|field| field.id == FieldId::Value).expect("a library symbol has a value field")
            } else {
                let mut stem = elem.name.clone();
                let mut name = stem.clone();
                let mut disambiguate = 1;
                if name.is_empty() {
                    stem = "ALTIUM_UNNAMED".to_string();
                    name = "ALTIUM_UNNAMED_1".to_string();
                    disambiguate = 2;
                } else if upper == "VALUE" {
                    stem = "ALTIUM_VALUE".to_string();
                    name = "ALTIUM_VALUE".to_string();
                }
                while symbol.field_by_name(&name).is_some() {
                    name = format!("{stem}_{disambiguate}");
                    disambiguate += 1;
                }
                let ordinal = symbol.next_field_ordinal();
                symbol.fields.push(Field::new(FieldId::User, &name, ordinal));
                symbol.fields.len() - 1
            };
            let field = &mut symbol.fields[index];
            field.set_text(&altium_sch_special_strings_to_kicad_variables(&elem.text, &overrides));
            field.text.pos = elem.location;
            set_text_positioning(&mut field.text, elem.justification, elem.orientation);
            field.text.visible = !elem.is_hidden;
            let size = usize::try_from(elem.font_id)
                .ok()
                .filter(|&id| id > 0)
                .and_then(|id| font_sizes.get(id - 1).copied())
                .unwrap_or_else(|| mils_to_iu(DEFAULT_TEXT_SIZE));
            field.text.set_text_size(square(size), true);
        }
    }

    pub fn parse_implementation(&mut self, props: &Props, symbols: &mut [LibSymbol]) {
        let elem = AschImplementation::new(props);
        if elem.model_type != "PCBLIB" {
            return;
        }
        if symbols.is_empty() && !elem.is_current {
            return;
        }
        let lib_name = if self.is_int_lib { self.lib_name.clone() } else { win_file_name(&elem.libname).1 };
        let filters = vec![format!("*{}*", elem.name)];
        let footprint = altium_to_kicad_lib_id(&lib_name, &elem.name).format();

        if !symbols.is_empty() {
            for symbol in symbols {
                symbol.fp_filters = filters.clone();
                symbol.field_mut(FieldId::Footprint).expect("a library symbol has a footprint field").set_text(&footprint);
            }
            return;
        }

        let Some(&list_owner) = self.implementation_list.get(&elem.owner.ownerindex) else {
            self.message(format!("Implementation's owner ({}) not found.", elem.owner.ownerindex), Sev::Debug);
            return;
        };
        if !self.lib_symbols.contains_key(&list_owner) {
            self.message(format!("Footprint's owner ({list_owner}) not found."), Sev::Debug);
            return;
        }
        self.lib_symbols.get_mut(&list_owner).expect("checked").fp_filters = filters;
        self.symbol_mut(list_owner).field_mut(FieldId::Footprint).set_text(&footprint);
    }
}
