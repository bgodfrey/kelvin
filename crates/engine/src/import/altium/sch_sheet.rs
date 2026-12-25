// Port of KiCad 10.0.8 eeschema/sch_io/altium/sch_io_altium.cpp: ParseSheet, ParseSheetName, ParseFileName,
// ParseSheetSymbol, ParseSheetEntry, HelperGeneratePowerPortGraphics, ParsePowerPort.

use crate::drawing_sheet::{PageInfo, PageSizeType, TitleBlock};
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::annotate::set_ref;
use crate::sch::common::{HAlign, LineStyle, Stroke};
use crate::sch::field::FieldId;
use crate::sch::format::{mils_to_iu, IU_PER_MILS};
use crate::sch::label::LabelShape;
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin, PinType, PowerKind};
use crate::sch::screen::SchItem;
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::sheet::{Sheet, SheetInstance, SheetSide};
use crate::sch::symbol::{Symbol, SYM_ORIENT_0, SYM_ORIENT_180, SYM_ORIENT_270, SYM_ORIENT_90};
use crate::sch::transform::symbol_set_orientation;

use super::parser_sch::{
    entry_side, justification, orientation, port_iotype, power_port_style, sheet_size, workspace_orientation, AschFileName, AschPowerPort,
    AschSheet, AschSheetEntry, AschSheetName, AschSheetSymbol,
};
use super::props_utils::Props;
use super::sch_helpers::{color_of, get_color_from_int, set_text_positioning};
use super::sch_loader::{ItemRef, SchLoader, Sev};
use super::sch_records::sch_lib_id;
use super::parser_utils::altium_to_kicad_lib_id;

pub const CONNECTION_GRID_SIZE: i32 = 12700;

fn page_for_sheet(sheet: &AschSheet) -> PageInfo {
    let portrait = sheet.sheet_orientation == workspace_orientation::PORTRAIT;
    if sheet.use_custom_sheet {
        let to_mils = |iu: i32| {
            let mils = f64::from(iu) / IU_PER_MILS;
            f64::from((if mils < 0.0 { mils - 0.5 } else { mils + 0.5 }) as i32)
        };
        PageInfo::new(PageSizeType::User, portrait, (to_mils(sheet.custom_size.x), to_mils(sheet.custom_size.y)))
    } else {
        let kind = match sheet.sheet_size {
            sheet_size::A3 | sheet_size::TABLOID => PageSizeType::A3,
            sheet_size::A2 => PageSizeType::A2,
            sheet_size::A1 => PageSizeType::A1,
            sheet_size::A0 => PageSizeType::A0,
            sheet_size::A | sheet_size::ORCAD_A => PageSizeType::A,
            sheet_size::B | sheet_size::ORCAD_B => PageSizeType::B,
            sheet_size::C | sheet_size::ORCAD_C => PageSizeType::C,
            sheet_size::D | sheet_size::ORCAD_D => PageSizeType::D,
            sheet_size::E | sheet_size::ORCAD_E => PageSizeType::E,
            sheet_size::LETTER => PageSizeType::UsLetter,
            sheet_size::LEGAL => PageSizeType::UsLegal,
            _ => PageSizeType::A4,
        };
        PageInfo::standard(kind, portrait)
    }
}

fn line(points: &[(f64, f64)], width_mils: f64) -> LibItem {
    let mut shape = Shape::new(ShapeKind::Poly, Kiid::random());
    shape.stroke = Stroke::new(mils_to_iu(width_mils), LineStyle::Solid);
    shape.points = points.iter().map(|&(x, y)| V2::new(mils_to_iu(x), mils_to_iu(y))).collect();
    LibItem::Shape(shape)
}

fn circle(center: (f64, f64), radius: f64, width_mils: f64) -> LibItem {
    let mut shape = Shape::new(ShapeKind::Circle, Kiid::random());
    shape.stroke = Stroke::new(mils_to_iu(width_mils), LineStyle::Solid);
    shape.start = V2::new(mils_to_iu(center.0), mils_to_iu(center.1));
    shape.end = V2::new(shape.start.x + mils_to_iu(radius), shape.start.y);
    LibItem::Shape(shape)
}

fn generate_power_port_graphics(symbol: &mut LibSymbol, style: i32, messages: &mut Vec<(String, Sev)>) -> V2 {
    use power_port_style as style_of;
    let items = &mut symbol.items;
    let field = |y: f64| V2::new(0, mils_to_iu(y));
    match style {
        style_of::CIRCLE | style_of::ARROW => {
            items.push(line(&[(0.0, 0.0), (0.0, 50.0)], 10.0));
            if style == style_of::CIRCLE {
                items.push(circle((0.0, 75.0), 25.0, 5.0));
            } else {
                items.push(line(&[(-25.0, 50.0), (25.0, 50.0), (0.0, 100.0), (-25.0, 50.0)], 10.0));
            }
            field(150.0)
        }
        style_of::WAVE => {
            items.push(line(&[(0.0, 0.0), (0.0, 72.0)], 10.0));
            let mut bezier = Shape::new(ShapeKind::Bezier, Kiid::random());
            bezier.stroke = Stroke::new(mils_to_iu(5.0), LineStyle::Solid);
            bezier.start = V2::new(mils_to_iu(30.0), mils_to_iu(50.0));
            bezier.bezier_c1 = V2::new(mils_to_iu(30.0), mils_to_iu(87.0));
            bezier.bezier_c2 = V2::new(mils_to_iu(-30.0), mils_to_iu(63.0));
            bezier.end = V2::new(mils_to_iu(-30.0), mils_to_iu(100.0));
            items.push(LibItem::Shape(bezier));
            field(150.0)
        }
        style_of::POWER_GROUND | style_of::SIGNAL_GROUND | style_of::EARTH | style_of::GOST_ARROW => {
            items.push(line(&[(0.0, 0.0), (0.0, 100.0)], 10.0));
            match style {
                style_of::POWER_GROUND => {
                    items.push(line(&[(-100.0, 100.0), (100.0, 100.0)], 10.0));
                    items.push(line(&[(-70.0, 130.0), (70.0, 130.0)], 10.0));
                    items.push(line(&[(-40.0, 160.0), (40.0, 160.0)], 10.0));
                    items.push(line(&[(-10.0, 190.0), (10.0, 190.0)], 10.0));
                }
                style_of::SIGNAL_GROUND => {
                    items.push(line(&[(-100.0, 100.0), (100.0, 100.0), (0.0, 200.0), (-100.0, 100.0)], 10.0));
                }
                style_of::EARTH => {
                    items.push(line(&[(-150.0, 200.0), (-100.0, 100.0), (100.0, 100.0), (50.0, 200.0)], 10.0));
                    items.push(line(&[(0.0, 100.0), (-50.0, 200.0)], 10.0));
                }
                _ => {
                    items.push(line(&[(-25.0, 50.0), (0.0, 100.0), (25.0, 50.0)], 10.0));
                    return field(150.0);
                }
            }
            field(250.0)
        }
        style_of::GOST_POWER_GROUND | style_of::GOST_EARTH => {
            items.push(line(&[(0.0, 0.0), (0.0, 160.0)], 10.0));
            items.push(line(&[(-100.0, 160.0), (100.0, 160.0)], 10.0));
            items.push(line(&[(-60.0, 200.0), (60.0, 200.0)], 10.0));
            items.push(line(&[(-20.0, 240.0), (20.0, 240.0)], 10.0));
            if style == style_of::GOST_POWER_GROUND {
                return field(-300.0);
            }
            items.push(circle((0.0, 160.0), 120.0, 10.0));
            field(350.0)
        }
        style_of::GOST_BAR => {
            items.push(line(&[(0.0, 0.0), (0.0, 200.0)], 10.0));
            items.push(line(&[(-100.0, 200.0), (100.0, 200.0)], 10.0));
            field(250.0)
        }
        _ => {
            if style != style_of::BAR {
                messages.push(("Power Port with unknown style imported as 'Bar' type.".to_string(), Sev::Warning));
            }
            items.push(line(&[(0.0, 0.0), (0.0, 100.0)], 10.0));
            items.push(line(&[(-50.0, 100.0), (50.0, 100.0)], 10.0));
            field(150.0)
        }
    }
}

fn power_port_style_name(style: i32) -> &'static str {
    use power_port_style as style_of;
    match style {
        style_of::UNKNOWN => "UNKNOWN",
        style_of::CIRCLE => "CIRCLE",
        style_of::ARROW => "ARROW",
        style_of::BAR => "BAR",
        style_of::WAVE => "WAVE",
        style_of::POWER_GROUND => "POWER_GROUND",
        style_of::SIGNAL_GROUND => "SIGNAL_GROUND",
        style_of::EARTH => "EARTH",
        style_of::GOST_ARROW => "GOST_ARROW",
        style_of::GOST_POWER_GROUND => "GOST_POWER_GROUND",
        style_of::GOST_EARTH => "GOST_EARTH",
        style_of::GOST_BAR => "GOST_BAR",
        _ => "",
    }
}

impl SchLoader<'_> {
    pub fn title_block_mut(&mut self) -> &mut TitleBlock {
        self.title_block.get_or_insert_with(TitleBlock::default)
    }

    pub fn set_page_number(&mut self, page: &str) {
        let frame = self.current_frame();
        let Some(item) = frame.item else {
            self.screens[0].screen.root_page = Some(page.to_string());
            return;
        };
        let mut parent = self.sheet_path_kiids();
        parent.0.pop();
        let SchItem::Sheet(sheet) = &mut self.screens[item.screen].screen.items[item.item] else {
            unreachable!("a sheet frame names a sheet item")
        };
        match sheet.instances.iter_mut().find(|instance| instance.path == parent) {
            Some(instance) => instance.page_number = page.to_string(),
            None => sheet.instances.push(SheetInstance {
                path: parent,
                page_number: page.to_string(),
                project_name: String::new(),
                variants: Default::default(),
            }),
        }
    }

    fn sheet_mut(&mut self, item: ItemRef) -> &mut Sheet {
        match &mut self.screens[item.screen].screen.items[item.item] {
            SchItem::Sheet(sheet) => sheet,
            _ => unreachable!("m_sheets names a sheet item"),
        }
    }

    pub fn parse_sheet(&mut self, props: &Props) {
        let sheet = AschSheet::new(props);
        let page = page_for_sheet(&sheet);
        let page_height = (page.height_mils * IU_PER_MILS) as i32;
        let screen = self.current_screen();
        self.screens[screen].screen.page = page;
        self.sheet_offset = V2::new(0, (page_height / CONNECTION_GRID_SIZE) * CONNECTION_GRID_SIZE);
        self.altium_sheet = Some(sheet);
    }

    pub fn parse_sheet_name(&mut self, props: &Props) {
        let elem = AschSheetName::new(props);
        let Some(&item) = self.sheets.get(&elem.owner.ownerindex) else {
            self.message(format!("Sheetname's owner ({}) not found.", elem.owner.ownerindex), Sev::Debug);
            return;
        };
        let base_name = elem.text.replace('/', "_");
        let screen = self.current_screen();
        let names: Vec<String> = self.screens[screen]
            .screen
            .items
            .iter()
            .filter_map(|item| if let SchItem::Sheet(sheet) = item { Some(sheet.name().to_string()) } else { None })
            .collect();
        let mut sheet_name = base_name.clone();
        let mut counter = 1;
        while names.contains(&sheet_name) {
            sheet_name = format!("{base_name}_{counter}");
            counter += 1;
        }
        let position = elem.location + self.sheet_offset;
        let sheet = self.sheet_mut(item);
        let field = sheet.fields.iter_mut().find(|field| field.id == FieldId::SheetName).expect("a sheet has a name field");
        field.text.pos = position;
        field.set_text(&sheet_name);
        field.text.visible = !elem.is_hidden;
        set_text_positioning(&mut field.text, justification::BOTTOM_LEFT, elem.orientation);
    }

    pub fn parse_file_name(&mut self, props: &Props) {
        let elem: AschFileName = AschSheetName::new(props);
        let Some(&item) = self.sheets.get(&elem.owner.ownerindex) else {
            self.message(format!("Filename's owner ({}) not found.", elem.owner.ownerindex), Sev::Debug);
            return;
        };
        let position = elem.location + self.sheet_offset;
        let sheet = self.sheet_mut(item);
        let field = sheet.fields.iter_mut().find(|field| field.id == FieldId::SheetFilename).expect("a sheet has a file field");
        field.text.pos = position;
        field.set_text(&elem.text);
        field.text.visible = !elem.is_hidden;
        set_text_positioning(&mut field.text, justification::BOTTOM_LEFT, elem.orientation);
    }

    pub fn parse_sheet_symbol(&mut self, index: i32, props: &Props) {
        let elem = AschSheetSymbol::new(props);
        let mut sheet = Sheet::new();
        sheet.position = elem.location + self.sheet_offset;
        sheet.size = elem.size;
        sheet.border_color = color_of(get_color_from_int(elem.color));
        if elem.is_solid {
            sheet.background_color = color_of(get_color_from_int(elem.areacolor));
        }
        sheet.instances.push(SheetInstance {
            path: self.sheet_path_kiids(),
            page_number: "#".to_string(),
            project_name: String::new(),
            variants: Default::default(),
        });
        let screen = self.current_screen();
        let at = self.append(SchItem::Sheet(sheet));
        self.sheets.insert(index, ItemRef { screen, item: at });
    }

    pub fn parse_sheet_entry(&mut self, props: &Props) {
        let elem = AschSheetEntry::new(props);
        let Some(&item) = self.sheets.get(&elem.owner.ownerindex) else {
            self.message(format!("Sheet entry's owner ({}) not found.", elem.owner.ownerindex), Sev::Debug);
            return;
        };
        let mut pin_name = elem.name.clone();
        if !elem.harness_type.is_empty() {
            pin_name.push_str(&format!("{{{}}}", elem.harness_type));
        }
        let sheet = self.sheet_mut(item);
        let mut pin = sheet.new_pin(&pin_name);
        pin.shape = LabelShape::Unspecified;
        let (pos, size) = (sheet.position, sheet.size);
        let (position, side) = match elem.side {
            entry_side::RIGHT => (V2::new(pos.x + size.x, pos.y + elem.distance_from_top), SheetSide::Right),
            entry_side::TOP => (V2::new(pos.x + elem.distance_from_top, pos.y), SheetSide::Top),
            entry_side::BOTTOM => (V2::new(pos.x + elem.distance_from_top, pos.y + size.y), SheetSide::Bottom),
            _ => (V2::new(pos.x, pos.y + elem.distance_from_top), SheetSide::Left),
        };
        sheet.constrain_on_edge(&mut pin, position);
        sheet.set_side(&mut pin, side);
        pin.shape = match elem.iotype {
            port_iotype::OUTPUT => LabelShape::Output,
            port_iotype::IO_INPUT => LabelShape::Input,
            port_iotype::BIDI => LabelShape::Bidi,
            _ => LabelShape::Unspecified,
        };
        sheet.pins.push(pin);
    }

    pub fn parse_power_port(&mut self, props: &Props) {
        let elem = AschPowerPort::new(props);
        let mut sym_name = elem.text.clone();
        let style_name = power_port_style_name(elem.style);
        if !style_name.is_empty() {
            sym_name.push('_');
            sym_name.push_str(style_name);
        }
        let lib_name = self.get_lib_name();
        let lib_id = sch_lib_id(&altium_to_kicad_lib_id(&lib_name, &sym_name));

        let lib_symbol = match self.power_symbols.get(&sym_name) {
            Some(symbol) => symbol.clone(),
            None => {
                let mut symbol = LibSymbol::new("");
                symbol.power = PowerKind::Global;
                symbol.name = sym_name.clone();
                {
                    let reference = symbol.field_mut(FieldId::Reference).expect("a library symbol has a reference field");
                    reference.set_text("#PWR");
                    reference.text.visible = false;
                }
                {
                    let value = symbol.field_mut(FieldId::Value).expect("a library symbol has a value field");
                    value.set_text(&elem.text);
                    value.text.visible = true;
                }
                symbol
                    .field_mut(FieldId::Description)
                    .expect("a library symbol has a description field")
                    .set_text(&format!("Power symbol creates a global label with name '{}'", elem.text));
                symbol.keywords = "power-flag".to_string();
                symbol.lib_id = lib_id.clone();

                let mut pin = Pin::new();
                pin.set_name(&elem.text);
                pin.position = V2::ZERO;
                pin.length = 0;
                pin.kind = PinType::PowerIn;
                pin.visible = false;
                symbol.items.push(LibItem::Pin(pin));
                let mut messages = Vec::new();
                let field_pos = generate_power_port_graphics(&mut symbol, elem.style, &mut messages);
                for (text, severity) in messages {
                    self.message(text, severity);
                }
                symbol.field_mut(FieldId::Value).expect("a library symbol has a value field").text.pos = field_pos;
                self.power_symbols.insert(sym_name.clone(), symbol.clone());
                symbol
            }
        };

        let path = self.sheet_path_kiids();
        let mut symbol = Symbol::new();
        set_ref(&mut symbol, &path, "#PWR?", false);
        symbol.field_mut(FieldId::Reference).text.visible = false;
        symbol.field_mut(FieldId::Value).set_text(&elem.text);
        symbol.lib_id = lib_id;
        symbol.update_pins(Some(&lib_symbol));
        let value_pos = lib_symbol.field(FieldId::Value).map(|field| field.text.pos).unwrap_or(V2::ZERO);
        {
            let value = symbol.field_mut(FieldId::Value);
            value.text.visible = elem.show_net_name;
            value.text.pos = value_pos;
        }
        symbol.move_by(elem.location + self.sheet_offset - symbol.position);

        let (orient, angle, align) = match elem.orientation {
            orientation::RIGHTWARDS => (Some(SYM_ORIENT_90), 90.0, HAlign::Right),
            orientation::UPWARDS => (Some(SYM_ORIENT_180), 0.0, HAlign::Center),
            orientation::LEFTWARDS => (Some(SYM_ORIENT_270), 90.0, HAlign::Right),
            orientation::DOWNWARDS => (Some(SYM_ORIENT_0), 0.0, HAlign::Center),
            _ => {
                self.message("Pin has unexpected orientation.", Sev::Warning);
                (None, 0.0, HAlign::Left)
            }
        };
        if let Some(orient) = orient {
            symbol_set_orientation(&mut symbol, orient);
            let value = symbol.field_mut(FieldId::Value);
            value.text.angle = angle;
            value.text.h_align = align;
        }
        self.symbol_parts.insert(symbol.uuid, lib_symbol);
        self.append(SchItem::Symbol(symbol));
    }
}
