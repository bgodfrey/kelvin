// Port of KiCad 10.0.8 eeschema/erc/erc.cpp (TestTextVars, TestFieldNameWhitespace).

use std::collections::HashMap;

use crate::drawing_sheet::{
    DrawItem, PageInfo, SheetContext, build_draw_items,
};
use crate::geom::V2;
use crate::project::drawing_sheet::DrawingSheet;
use crate::project::env_vars::Environment;
use crate::sch::bounding_box::{DrawingSettings, text_bbox, text_box_bbox, transform_box};
use crate::sch::common::unescape_string;
use crate::sch::field::{Field, FieldId, strip_whitespace};
use crate::sch::lib_symbol::LibItem;
use crate::sch::symbol::Symbol;
use crate::sch::screen::SchItem;

use super::Erc;
use super::describe::{current_sheet, item_position, shown_text};
use super::label_text::LabelText;
use super::library::project_environment;
use super::item::{ErcCode, ErcItem, ItemRef, Part};
use super::screens::{SCH_SHEET_T, SCH_SYMBOL_T};

fn next_assertion(text: &str, token: &str) -> Option<(usize, String)> {
    let opening = format!("${{{token}");
    let mut from = 0;
    while let Some(found) = text[from..].find(&opening) {
        let at = from + found;
        let escaped = text[..at].ends_with('\\');
        let rest = &text[at + opening.len()..];
        if !escaped && let Some(close) = rest.find('}') {
            let message = rest[..close].trim_start_matches(|c: char| c.is_whitespace()).to_string();
            return Some((at + opening.len() + close + 1, message));
        }
        from = at + 1;
    }
    None
}

fn has_variable(text: &str) -> bool {
    text.find("${").is_some_and(|at| text[at + 2..].contains('}'))
}

fn has_variable_after_expansion(environment: &Environment, text: &str) -> bool {
    text.contains(['$', '%']) && has_variable(&environment.expand(text, true))
}

impl Erc<'_, '_> {
    fn test_assertion(&mut self, item: Option<ItemRef>, sheet: usize, text: &str, position: V2) -> bool {
        if !text.contains("${ERC_") {
            return false;
        }
        let mut found = false;
        for (token, code) in [("ERC_WARNING", ErcCode::GenericWarning), ("ERC_ERROR", ErcCode::GenericError)] {
            let mut remaining = text;
            while let Some((end, mut message)) = next_assertion(remaining, token) {
                found = true;
                if item.is_none() {
                    message.push_str(" (in drawing sheet)");
                }
                let erc = ErcItem::new(code).items(item, None).sheet_specific(sheet).message(message);
                self.add_marker(erc, position, self.sheet_screen(sheet));
                remaining = &remaining[end..];
            }
        }
        found
    }

    fn unresolved_marker(&mut self, item: ItemRef, sheet: usize, position: V2) {
        let erc = ErcItem::new(ErcCode::UnresolvedVariable).item(item).sheet_specific(sheet);
        self.add_marker(erc, position, self.sheet_screen(sheet));
    }

    fn test_field_vars(&mut self, screen: usize, index: usize, field_index: usize, field: &Field, shown: String, sheet: usize, environment: &Environment) {
        let field_ref = ItemRef { screen, index, part: Part::Field(field_index) };
        if !self.test_assertion(Some(field_ref), sheet, &field.text.text, field.text.pos) && has_variable_after_expansion(environment, &shown) {
            self.unresolved_marker(ItemRef::whole(screen, index), sheet, field.text.pos);
        }
    }

    fn test_lib_symbol_texts(&mut self, screen: usize, index: usize, symbol: &Symbol, sheet: usize, environment: &Environment) {
        let design = self.netlist.design;
        let Some(lib) = design.lib_symbol(screen, symbol) else { return };
        let whole = ItemRef::whole(screen, index);
        for item in &lib.items {
            let (text, position, bbox) = match item {
                LibItem::Text(text) => (&text.text.text, text.text.pos, text_bbox(&text.text, &unescape_string(&text.text.text))),
                LibItem::TextBox(text_box) => (&text_box.text.text, text_box.start, text_box_bbox(text_box, DrawingSettings::default().max_error)),
                _ => continue,
            };
            if self.test_assertion(Some(whole), sheet, text, position) {
                continue;
            }
            if has_variable_after_expansion(environment, &design.lib_text_shown(lib, text, sheet)) {
                let centre = transform_box(&symbol.transform, bbox).centre() + symbol.position;
                self.unresolved_marker(whole, sheet, centre);
            }
        }
    }

    fn drawing_sheet_texts(&self) -> Vec<(String, V2)> {
        let loaded = self.netlist.loaded;
        let root = self.netlist.design.screen(self.sheet_screen(loaded.hierarchy[0]));
        let page_info = PageInfo::from_stored(&root.page);
        let mut context = SheetContext::schematic();
        context.file_name = "dummyFilename".into();
        context.sheet_name = "dummySheet".into();
        context.sheet_layer = "dummyLayer".into();
        context.kicad_version = Some("10.0.8".into());
        context.flags.for_erc_drc = true;
        context.project.text_vars = self.netlist.design.text_vars.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        build_draw_items(&DrawingSheet::default_sheet(), &page_info, &root.title_block, &context)
            .into_iter()
            .filter_map(|item| match item {
                DrawItem::Text(text) => Some((text.text, text.position)),
                _ => None,
            })
            .collect()
    }

    pub(super) fn test_text_vars(&mut self) {
        let design = self.netlist.design;
        let hierarchy = self.netlist.loaded.hierarchy.clone();
        let drawing_sheet = self.drawing_sheet_texts();
        let environment = project_environment(&self.netlist.loaded.project_dir);
        let mut label_fields: HashMap<(usize, usize, usize), String> = HashMap::new();
        {
            let labels = LabelText::new(&self.netlist.graph, &hierarchy, self.netlist.loaded.project.as_ref(), current_sheet(design));
            for &sheet in &hierarchy {
                let screen = design.sheets[sheet].screen;
                for (index, item) in design.screen(screen).items.iter().enumerate() {
                    if let SchItem::Label(label) = item {
                        for (i, field) in label.fields.iter().enumerate() {
                            label_fields.insert((sheet, index, i), labels.shown_text(screen, index, &field.text.text, sheet, 0));
                        }
                    }
                }
            }
        }
        for &sheet in &hierarchy {
            let screen = design.sheets[sheet].screen;
            for index in self.screens.items(screen) {
                let item = &design.screen(screen).items[index];
                let whole = ItemRef::whole(screen, index);
                match item {
                    SchItem::Symbol(symbol) => {
                        for (i, field) in symbol.fields.iter().enumerate() {
                            let shown = design.symbol_field_text(screen, symbol, field, sheet);
                            self.test_field_vars(screen, index, i, field, shown, sheet, &environment);
                        }
                        self.test_lib_symbol_texts(screen, index, symbol, sheet, &environment);
                    }
                    SchItem::Label(label) => {
                        for (i, field) in label.fields.iter().enumerate() {
                            let shown = label_fields.remove(&(sheet, index, i)).expect("every label field was resolved");
                            self.test_field_vars(screen, index, i, field, shown, sheet, &environment);
                        }
                    }
                    SchItem::Sheet(sheet_item) => {
                        for (i, field) in sheet_item.fields.iter().enumerate() {
                            self.test_field_vars(screen, index, i, field, shown_text(design, &field.text.text, sheet), sheet, &environment);
                        }
                        let child = design.child_sheet(sheet, (screen, index)).unwrap_or(sheet);
                        for (pin, sheet_pin) in sheet_item.pins.iter().enumerate() {
                            if has_variable(&shown_text(design, &sheet_pin.text.text, child)) {
                                let pin_ref = ItemRef { screen, index, part: Part::SheetPin(pin) };
                                self.unresolved_marker(pin_ref, sheet, item_position(&self.netlist.graph, pin_ref));
                            }
                        }
                    }
                    SchItem::Text(text) => {
                        if !self.test_assertion(Some(whole), sheet, &text.text.text, text.text.pos)
                            && has_variable(&shown_text(design, &text.text.text, sheet))
                        {
                            self.unresolved_marker(whole, sheet, text.text.pos);
                        }
                    }
                    SchItem::TextBox(text) => {
                        if !self.test_assertion(Some(whole), sheet, &text.text.text, text.start)
                            && has_variable(&shown_text(design, &text.text.text, sheet))
                        {
                            self.unresolved_marker(whole, sheet, text.start);
                        }
                    }
                    _ => {}
                }
            }
            for (text, position) in &drawing_sheet {
                if !self.test_assertion(None, sheet, text, *position) && has_variable(text) {
                    let message = "Unresolved text variable in drawing sheet".to_string();
                    let erc = ErcItem::new(ErcCode::UnresolvedVariable).message(message).sheet_specific(sheet);
                    self.add_marker(erc, *position, screen);
                }
            }
        }
    }

    pub(super) fn test_duplicate_sheet_names(&mut self) {
        let design = self.netlist.design;
        let mut markers = Vec::new();
        for screen in 0..design.schematic.screens.len() {
            let Some(text_sheet) = (0..design.sheets.len()).find(|&s| design.sheets[s].screen == screen) else { continue };
            let sheets: Vec<(usize, String)> = self
                .screens
                .items_of_type(screen, SCH_SHEET_T)
                .into_iter()
                .map(|i| {
                    let sheet = design.sheet_item(screen, i);
                    let name = sheet.field(FieldId::SheetName).map_or(String::new(), |f| shown_text(design, &f.text.text, text_sheet));
                    (i, name.to_lowercase())
                })
                .collect();
            for (i, (index, name)) in sheets.iter().enumerate() {
                for (other, other_name) in &sheets[i + 1..] {
                    if name == other_name {
                        let erc = ErcItem::new(ErcCode::DuplicateSheetName)
                            .items(Some(ItemRef::whole(screen, *index)), Some(ItemRef::whole(screen, *other)));
                        markers.push((erc, design.sheet_item(screen, *index).position, screen));
                    }
                }
            }
        }
        for (item, position, screen) in markers {
            self.add_marker(item, position, screen);
        }
    }

    pub(super) fn test_field_name_whitespace(&mut self) {
        let design = self.netlist.design;
        for &sheet in &self.netlist.loaded.hierarchy {
            let screen = design.sheets[sheet].screen;
            for kind in [SCH_SYMBOL_T, SCH_SHEET_T] {
                self.for_each_of_type(screen, kind, |erc, index| {
                    let fields = match &design.screen(screen).items[index] {
                        SchItem::Symbol(symbol) => &symbol.fields,
                        SchItem::Sheet(sheet_item) => &sheet_item.fields,
                        _ => return,
                    };
                    for (i, field) in fields.iter().enumerate() {
                        let name = field.display_name();
                        if strip_whitespace(&name) != name {
                            let item = ErcItem::new(ErcCode::FieldNameWhitespace)
                                .items(Some(ItemRef::whole(screen, index)), Some(ItemRef { screen, index, part: Part::Field(i) }))
                                .sheets(sheet, Some(sheet))
                                .sheet_specific(sheet)
                                .message(format!("Field name has leading or trailing whitespace: '{name}'"));
                            erc.add_marker(item, field.text.pos, screen);
                        }
                    }
                });
            }
        }
    }
}
