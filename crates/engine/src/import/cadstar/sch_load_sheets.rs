// Port of KiCad 10.0.8 eeschema/sch_io/cadstar/cadstar_sch_archive_loader.cpp (loadSheets, loadHierarchicalSheetPins,
// loadSheetAndChildSheets, loadChildSheets, findOrphanSheets, getSheetNumber, getFigureExtentsKiCad).

use crate::io_error::IoError;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::common::KiidPath;
use crate::sch::field::FieldId;
use crate::sch::format::mils_to_iu;
use crate::sch::hierarchy::LoadedScreen;
use crate::sch::label::{set_spin_style, Label, LabelKind, LabelShape};
use crate::sch::screen::{SchItem, Screen};
use crate::sch::sheet::{Sheet, SheetInstance};
use crate::sch::text::Text;
use crate::sch::transform::sheet_autoplace_fields;

use super::super::common::string_utils::replace_illegal_file_name_chars_hex;
use super::archive::Result;
use super::archive_items::Figure;
use super::sch_load::{ItemRef, PinRef, SchLoad, SheetRef};
use super::sch_loader_symdef::TextKind;
use super::sch_schematic::BlockType;

const BUG_TEXT: &str = "YOU SHOULDN'T SEE THIS TEXT. THIS IS A BUG.";

impl SchLoad<'_> {
    pub(super) fn load_sheets(&mut self) -> Result<()> {
        let orphan_sheets = self.find_orphan_sheets();
        let root_path = KiidPath(vec![self.root_uuid]);
        if orphan_sheets.len() > 1 {
            let (mut x, mut y) = (1, 1);
            for sheet_id in &orphan_sheets {
                let pos = V2::new(x * mils_to_iu(1000.0), y * mils_to_iu(1000.0));
                let siz = V2::new(mils_to_iu(1000.0), mils_to_iu(1000.0));
                self.load_sheet_and_child_sheets(sheet_id, pos, siz, 0, &root_path)?;
                x += 2;
                if x > 10 {
                    x = 1;
                    y += 2;
                }
            }
        } else if let Some(root_sheet_id) = orphan_sheets.first() {
            self.sheet_map.insert(root_sheet_id.clone(), SheetRef { screen: 0, sheet_item: None });
            self.sheet_paths.insert(root_sheet_id.clone(), root_path.clone());
            self.load_child_sheets(root_sheet_id, 0, &root_path)?;
        } else if self.l.a.header.format.type_ == "SYMBOL" {
            return Err(IoError::new(
                "The selected file is a CADSTAR symbol library. It does not contain a schematic design so cannot be imported/opened in this way.",
            ));
        } else {
            return Err(IoError::new("The CADSTAR schematic might be corrupt: there is no root sheet."));
        }
        Ok(())
    }

    pub(super) fn load_hierarchical_sheet_pins(&mut self) {
        let blocks: Vec<_> = self.l.a.schematic.blocks.values().cloned().collect();
        for block in blocks {
            let sheet_id = match block.type_ {
                BlockType::Parent => &block.layer_id,
                BlockType::Child => &block.assoc_layer_id,
                _ => continue,
            };
            let Some(&sheet) = self.sheet_map.get(sheet_id) else { continue };
            for term in block.terminals.values() {
                let spin = self.l.get_spin_style(term.orient_angle, false);
                let position = self.l.get_kicad_point(term.position.v2());
                let pin_ref = match block.type_ {
                    BlockType::Parent => {
                        let mut label = Label::new(LabelKind::Hierarchical);
                        label.text.text = BUG_TEXT.to_string();
                        label.shape = LabelShape::Unspecified;
                        set_spin_style(&mut label.text, spin, true);
                        label.text.pos = position;
                        let items = &mut self.screens[sheet.screen].screen.items;
                        items.push(SchItem::Label(label));
                        PinRef::Label(ItemRef { screen: sheet.screen, item: items.len() - 1 })
                    }
                    _ => {
                        let sheet_item = sheet.sheet_item.expect("a child block's sheet is a sheet item");
                        let SchItem::Sheet(kicad_sheet) = &mut self.screens[sheet_item.screen].screen.items[sheet_item.item] else {
                            unreachable!("the sheet item is a sheet")
                        };
                        let mut pin = kicad_sheet.new_pin(BUG_TEXT);
                        pin.shape = LabelShape::Unspecified;
                        set_spin_style(&mut pin.text, spin, true);
                        kicad_sheet.constrain_on_edge(&mut pin, position);
                        kicad_sheet.pins.push(pin);
                        PinRef::SheetPin { sheet: sheet_item, pin: kicad_sheet.pins.len() - 1 }
                    }
                };
                self.sheet_pin_map.insert((block.id.clone(), term.id), pin_ref);
            }
        }
    }

    fn load_sheet_and_child_sheets(&mut self, cadstar_sheet_id: &str, position: V2, sheet_size: V2, parent_screen: usize, parent_path: &KiidPath) -> Result<()> {
        if self.sheet_map.contains_key(cadstar_sheet_id) {
            return Ok(());
        }
        let name = self.l.a.sheets.sheet_names.get(cadstar_sheet_id).cloned().ok_or_else(|| IoError::new("invalid map<K, T> key"))?;
        let sheet_num = self.get_sheet_number(cadstar_sheet_id);
        let filename = format!("{}.kicad_sch", replace_illegal_file_name_chars_hex(&format!("{}_{:02}", self.file_stem, sheet_num)));

        let mut sheet = Sheet::new();
        sheet.position = position;
        sheet.size = sheet_size;
        for field in &mut sheet.fields {
            match field.id {
                FieldId::SheetName => field.set_text(&name),
                FieldId::SheetFilename => field.set_text(&filename),
                _ => {}
            }
        }
        sheet.instances.push(SheetInstance {
            path: parent_path.clone(),
            page_number: sheet_num.to_string(),
            project_name: String::new(),
            variants: Default::default(),
        });
        sheet_autoplace_fields(&mut sheet, &self.settings);
        let mut path = parent_path.clone();
        path.0.push(sheet.uuid);

        let screen = self.screens.len();
        self.screens.push(LoadedScreen { file: self.project_dir.join(&filename), screen: Screen::new().into() });
        self.sheet_screens.push(Vec::new());
        let parent_items = &mut self.screens[parent_screen].screen.items;
        parent_items.push(SchItem::Sheet(sheet));
        let sheet_item = ItemRef { screen: parent_screen, item: parent_items.len() - 1 };
        self.sheet_screens[parent_screen].push(screen);

        self.sheet_map.insert(cadstar_sheet_id.to_string(), SheetRef { screen, sheet_item: Some(sheet_item) });
        self.sheet_paths.insert(cadstar_sheet_id.to_string(), path.clone());
        self.load_child_sheets(cadstar_sheet_id, screen, &path)
    }

    fn load_child_sheets(&mut self, cadstar_sheet_id: &str, screen: usize, sheet_path: &KiidPath) -> Result<()> {
        let blocks: Vec<_> = self.l.a.schematic.blocks.values().cloned().collect();
        for block in blocks {
            if block.layer_id != cadstar_sheet_id || block.type_ != BlockType::Child {
                continue;
            }
            if block.assoc_layer_id == "NO_LINK" {
                if !block.figures.is_empty() {
                    let sheet_name = self.l.a.sheets.sheet_names.get(cadstar_sheet_id).cloned().ok_or_else(|| IoError::new("invalid map<K, T> key"))?;
                    self.log.error(&format!(
                        "The block ID {} (Block name: '{}') is drawn on sheet '{}' but is not linked to another sheet in the design. KiCad requires all sheet symbols to be associated to a sheet, so the block was not loaded.",
                        block.id, block.name, sheet_name
                    ));
                }
                continue;
            }
            let Some(first_figure) = block.figures.values().next() else {
                return Err(IoError::new(format!(
                    "The CADSTAR schematic might be corrupt: Block {} references a child sheet but has no Figure defined.",
                    block.id
                )));
            };
            let (position, size) = self.get_figure_extents_kicad(first_figure);
            self.load_sheet_and_child_sheets(&block.assoc_layer_id, position, size, screen, sheet_path)?;

            let loaded = self.sheet_map[&block.assoc_layer_id].sheet_item.expect("a child sheet is a sheet item");
            let SchItem::Sheet(loaded_sheet) = &mut self.screens[loaded.screen].screen.items[loaded.item] else {
                unreachable!("the sheet item is a sheet")
            };
            let mut fields = loaded_sheet.fields.clone();
            for field in &mut fields {
                field.text.visible = false;
            }
            if block.has_block_label {
                let mut ki_txt = Text::new(Kiid::random());
                ki_txt.text.pos = self.l.get_kicad_point(block.block_label.position.v2());
                ki_txt.text.text = block.name.clone();
                let label = &block.block_label;
                self.l.apply_text_settings(&mut ki_txt.text, TextKind::Text, &label.text_code_id, label.alignment, label.orient_angle, label.mirror);
                self.load_item_onto_kicad_sheet(cadstar_sheet_id, SchItem::Text(ki_txt))?;
            }
            let SchItem::Sheet(loaded_sheet) = &mut self.screens[loaded.screen].screen.items[loaded.item] else {
                unreachable!("the sheet item is a sheet")
            };
            loaded_sheet.set_fields(fields);
        }
        Ok(())
    }

    fn find_orphan_sheets(&self) -> Vec<String> {
        let child_sheets: Vec<&String> =
            self.l.a.schematic.blocks.values().filter(|block| block.type_ == BlockType::Child).map(|block| &block.assoc_layer_id).collect();
        self.l.a.sheets.sheet_order.iter().filter(|sheet_id| !child_sheets.contains(sheet_id)).cloned().collect()
    }

    pub(super) fn get_sheet_number(&self, cadstar_sheet_id: &str) -> i32 {
        self.l.a.sheets.sheet_order.iter().position(|sheet_id| sheet_id == cadstar_sheet_id).map_or(-1, |index| index as i32 + 1)
    }

    fn get_figure_extents_kicad(&self, figure: &Figure) -> (V2, V2) {
        let design_limit = &self.l.a.assignments.settings.design_limit;
        let mut upper_left = V2::new(design_limit.x as i32, 0);
        let mut lower_right = V2::new(0, design_limit.y as i32);
        let passes = 1 + figure.shape.cutouts.len();
        for _ in 0..passes {
            for v in &figure.shape.vertices {
                let end = v.end.v2();
                upper_left.x = upper_left.x.min(end.x);
                upper_left.y = upper_left.y.max(end.y);
                lower_right.x = lower_right.x.max(end.x);
                lower_right.y = lower_right.y.min(end.y);
            }
        }
        let upper_left_kicad = self.l.get_kicad_point(upper_left);
        let lower_right_kicad = self.l.get_kicad_point(lower_right);
        let size = lower_right_kicad - upper_left_kicad;
        (upper_left_kicad, V2::new(size.x.abs(), size.y.abs()))
    }
}
