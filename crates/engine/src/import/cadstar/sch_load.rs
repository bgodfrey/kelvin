// Port of KiCad 10.0.8 eeschema/sch_io/cadstar/cadstar_sch_archive_loader.cpp (CreateLibName, Load,
// checkDesignLimits, loadTextVariables) and eeschema/sch_io/cadstar/sch_io_cadstar_archive.cpp (LoadSchematicFile).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::core::sch_item::move_item;
use crate::geom::box2::Box2I;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::bounding_box::{
    bus_entry_bbox, field_shown_text, junction_bbox, label_bbox, line_bbox, shape_bbox, sheet_bbox, symbol_body_bbox,
    symbol_field_bbox, text_bbox, DrawingSettings,
};
use crate::sch::common::{unescape_string, KiidPath};
use crate::sch::embedded::EmbeddedFiles;
use crate::sch::field::Field;
use crate::sch::format::IU_PER_MILS;
use crate::sch::hierarchy::{LoadedScreen, Schematic, TopLevel};
use crate::sch::lib_symbol::LibSymbol;
use crate::sch::screen::{SchItem, Screen};
use crate::sch::{parse_symbol_lib, write_symbol_lib, SymbolLib};

use super::super::common::sch_screen::{fixup_junctions_after_import, set_page_size};
use super::super::common::string_utils::fix_illegal_library_name_chars;
use super::super::common::wx_log::WxLog;
use super::archive::{wx_log_lines, IoError, Result};
use super::archive_parser::{cadstar_to_kicad_field, GridType, TextFieldName};
use super::sch_loader::CadstarSchArchiveLoader;
use super::sch_parser::CadstarSchArchive;

pub struct LoadedSchematic {
    pub schematic: Schematic,
    pub library_name: String,
    pub library: SymbolLib,
    pub text_vars: BTreeMap<String, String>,
    pub bus_aliases: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct SheetRef {
    pub screen: usize,
    pub sheet_item: Option<ItemRef>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ItemRef {
    pub screen: usize,
    pub item: usize,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum PinRef {
    SheetPin { sheet: ItemRef, pin: usize },
    Label(ItemRef),
}

pub(super) struct SchLoad<'a> {
    pub l: CadstarSchArchiveLoader,
    pub file_stem: String,
    pub project_dir: PathBuf,
    pub screens: Vec<LoadedScreen>,
    pub sheet_screens: Vec<Vec<usize>>,
    pub root_uuid: Kiid,
    pub sheet_map: BTreeMap<String, SheetRef>,
    pub sheet_paths: BTreeMap<String, KiidPath>,
    pub sheet_pin_map: BTreeMap<(String, i64), PinRef>,
    pub part_map: BTreeMap<String, LibSymbol>,
    pub part_symbols_map: BTreeMap<(String, String), String>,
    pub pin_nums_map: BTreeMap<String, BTreeMap<i64, String>>,
    pub power_sym_map: BTreeMap<String, ItemRef>,
    pub power_sym_lib_map: BTreeMap<String, LibSymbol>,
    pub global_labels_map: BTreeMap<String, ItemRef>,
    pub bus_aliases: BTreeSet<String>,
    pub loaded_buses: BTreeSet<String>,
    pub loaded_symbols: Vec<LibSymbol>,
    pub text_vars: BTreeMap<String, String>,
    pub settings: DrawingSettings,
    pub log: &'a mut WxLog,
}

pub fn load_schematic_file(path: &Path, project_dir: &Path, project_name: &str, log: &mut WxLog) -> Result<LoadedSchematic> {
    let bytes = std::fs::read(path).map_err(|_| IoError(format!("Unable to open file '{}'", path.display())))?;
    let archive = CadstarSchArchive::parse(&bytes)?;
    wx_log_lines(&archive.context.log, log);
    let file_stem = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let footprint_lib_name = file_stem.clone();
    let mut root = Screen::new();
    root.root_page = Some("1".to_string());
    let root_uuid = root.uuid;
    let root_file = project_dir.join(format!("{project_name}.kicad_sch"));
    let mut load = SchLoad {
        l: CadstarSchArchiveLoader { a: archive, footprint_lib_name },
        file_stem,
        project_dir: project_dir.to_path_buf(),
        screens: vec![LoadedScreen { file: root_file, screen: root.into() }],
        sheet_screens: vec![Vec::new()],
        root_uuid,
        sheet_map: BTreeMap::new(),
        sheet_paths: BTreeMap::new(),
        sheet_pin_map: BTreeMap::new(),
        part_map: BTreeMap::new(),
        part_symbols_map: BTreeMap::new(),
        pin_nums_map: BTreeMap::new(),
        power_sym_map: BTreeMap::new(),
        power_sym_lib_map: BTreeMap::new(),
        global_labels_map: BTreeMap::new(),
        bus_aliases: BTreeSet::new(),
        loaded_buses: BTreeSet::new(),
        loaded_symbols: Vec::new(),
        text_vars: BTreeMap::new(),
        settings: DrawingSettings::default(),
        log,
    };
    load.load()?;

    let library_name = create_lib_name(project_name);
    let mut saved: BTreeMap<String, LibSymbol> = BTreeMap::new();
    for symbol in &load.loaded_symbols {
        saved.insert(symbol.name.clone(), symbol.clone());
    }
    let text = write_symbol_lib(&SymbolLib {
        kicad11: None,
        version: crate::backplane::symbol_lib_file_version(),
        generator_version: crate::backplane::generator_version().to_string(),
        symbols: saved.into_values().collect(),
    });
    let library = parse_symbol_lib(&text).map_err(|error| IoError(error.to_string()))?;
    for loaded in &mut load.screens {
        for item in &mut loaded.screen.items {
            if let SchItem::Symbol(symbol) = item {
                if symbol.lib_id.lib_nickname.is_empty() {
                    symbol.lib_id.lib_nickname = library_name.clone();
                }
            }
        }
        fixup_junctions_after_import(&mut loaded.screen);
    }
    let mut schematic = Schematic {
        screens: load.screens,
        top_levels: vec![TopLevel { screen: 0, uuid: root_uuid }],
        sheet_screens: load.sheet_screens,
        hierarchy: Vec::new(),
        project_name: project_name.to_string(),
        embedded_fonts: false,
        embedded_files: EmbeddedFiles::default(),
        errors: Vec::new(),
        bus_aliases: Vec::new(),
        variants: Default::default(),
    };
    schematic.refresh_hierarchy();
    Ok(LoadedSchematic {
        schematic,
        library_name,
        library,
        text_vars: load.text_vars,
        bus_aliases: load.bus_aliases.into_iter().map(|name| (name, Vec::new())).collect(),
    })
}

pub(super) fn create_lib_name(file_name: &str) -> String {
    let lib_name = Path::new(file_name).file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    fix_illegal_library_name_chars(if lib_name.is_empty() { "noname" } else { &lib_name })
}

impl SchLoad<'_> {
    fn load(&mut self) -> Result<()> {
        self.check_design_limits()?;
        self.load_text_variables();
        self.load_sheets()?;
        self.load_hierarchical_sheet_pins();
        self.load_parts_library()?;
        self.load_schematic_symbol_instances()?;
        self.load_busses()?;
        self.load_nets()?;
        self.load_figures()?;
        self.load_texts()?;
        self.load_documentation_symbols()?;

        let a = &self.l.a;
        if !a.schematic.variant_hierarchy.variants.is_empty() {
            let master = a.schematic.variant_hierarchy.variants.get("V0").map(|variant| variant.name.clone()).ok_or_else(|| IoError("invalid map<K, T> key".to_string()))?;
            self.log.warning(&format!(
                "The CADSTAR design contains variants which has no KiCad equivalent. Only the master variant ('{master}') was loaded."
            ));
        }
        if !self.l.a.schematic.groups.is_empty() {
            self.log.warning("The CADSTAR design contains grouped items which has no KiCad equivalent. Any grouped items have been ungrouped.");
        }
        if !self.l.a.schematic.reuse_blocks.is_empty() {
            self.log.warning(
                "The CADSTAR design contains re-use blocks which has no KiCad equivalent. The re-use block information has been discarded during the import.",
            );
        }

        let sheets: Vec<usize> = self.sheet_map.values().map(|sheet| sheet.screen).collect();
        for screen in sheets {
            self.center_sheet(screen)?;
        }

        self.log.warning(
            "CADSTAR fonts are different to the ones in KiCad. This will likely result in alignment issues. Please review the imported text elements carefully and correct manually if required.",
        );
        self.log.message("The CADSTAR design has been imported successfully.\nPlease review the import errors and warnings (if any).");
        Ok(())
    }

    fn center_sheet(&mut self, screen_index: usize) -> Result<()> {
        let screen = &self.screens[screen_index].screen;
        let mut sheet_bounding_box = Box2I::default();
        for item in &screen.items {
            let bbox = match item {
                SchItem::Symbol(symbol) => {
                    let lib = screen.lib_symbols.get(&symbol.sch_symbol_library_name());
                    let mut bbox = symbol_body_bbox(symbol, lib, true, self.settings.max_error);
                    for field in symbol.fields.iter().filter(|field| field.text.visible) {
                        bbox.merge(&symbol_field_bbox(symbol, field, &field_shown(field)));
                    }
                    bbox
                }
                SchItem::Text(text) => {
                    if text.text.text.contains("${") {
                        continue;
                    }
                    text_bbox(&text.text, &unescape_string(&text.text.text))
                }
                SchItem::Label(label) => label_bbox(label, &unescape_string(&label.text.text), &self.settings, &field_shown),
                SchItem::Line(line) => line_bbox(line, &self.settings),
                SchItem::Shape(shape) => shape_bbox(shape, self.settings.max_error),
                SchItem::Junction(junction) => junction_bbox(junction, &self.settings),
                SchItem::BusEntry(entry) => bus_entry_bbox(entry, &self.settings),
                SchItem::Sheet(sheet) => sheet_bbox(sheet, &self.settings, &field_shown),
                _ => unreachable!("the CADSTAR loader makes no other item"),
            };
            sheet_bounding_box.merge(&bbox);
        }

        let grids = &self.l.a.assignments.grids;
        let mut grid = grids.screen_grid.param1 as i32;
        if grids.screen_grid.type_ == GridType::FractionalGrid {
            grid = (grid as i64 / grids.screen_grid.param2) as i32;
        } else if grids.screen_grid.param2 > grid as i64 {
            grid = grids.screen_grid.param2 as i32;
        }
        let grid = self.l.get_kicad_length(grid as i64);
        if grid == 0 {
            return Err(IoError("Integer division by zero".to_string()));
        }
        let round_to_nearest_grid = |number: i32| {
            let error = number % grid;
            if error.abs() > grid / 2 { number + error.signum() * grid - error } else { number - error }
        };

        let size = sheet_bounding_box.size();
        let mut target_sheet_size = V2::new(size.x as i32, size.y as i32);
        let longest_side = target_sheet_size.x.max(target_sheet_size.y);
        let margin = round_to_nearest_grid((longest_side as f64 * 0.03) as i32);
        target_sheet_size = target_sheet_size + V2::new(margin * 2, margin * 2);

        let screen = &mut self.screens[screen_index].screen;
        let (width_mils, height_mils) = set_page_size(screen, i64::from(target_sheet_size.x), i64::from(target_sheet_size.y));
        let page_size_iu = V2::new(ki_round(width_mils * IU_PER_MILS), ki_round(height_mils * IU_PER_MILS));
        let sheet_centre = V2::new(page_size_iu.x / 2, page_size_iu.y / 2);
        let items_centre = sheet_bounding_box.centre();
        let translation = sheet_centre - items_centre;
        let translation = V2::new(round_to_nearest_grid(translation.x), round_to_nearest_grid(translation.y));
        for item in &mut screen.items {
            move_item(item, translation);
        }
        Ok(())
    }

    fn check_design_limits(&self) -> Result<()> {
        let design_limit = self.l.a.assignments.settings.design_limit;
        let divider = i64::from(self.l.a.kicad_unit_divider);
        let design_size_x_kicad = design_limit.x / divider;
        let design_size_y_kicad = design_limit.y / divider;
        let max_design_size_kicad = i64::from(i32::MAX);
        if design_size_x_kicad > max_design_size_kicad || design_size_y_kicad > max_design_size_kicad {
            let iu_per_mm = crate::sch::format::IU_PER_MM;
            return Err(IoError(format!(
                "The design is too large and cannot be imported into KiCad. \nPlease reduce the maximum design size in CADSTAR by navigating to: \nDesign Tab -> Properties -> Design Options -> Maximum Design Size. \nCurrent Design size: {:.2}, {:.2} millimeters. \nMaximum permitted design size: {:.2}, {:.2} millimeters.\n",
                design_size_x_kicad as f64 / iu_per_mm,
                design_size_y_kicad as f64 / iu_per_mm,
                max_design_size_kicad as f64 / iu_per_mm,
                max_design_size_kicad as f64 / iu_per_mm
            )));
        }
        Ok(())
    }

    fn load_text_variables(&mut self) {
        let a = &mut self.l.a;
        let context = &mut a.context;
        let mut find_and_replace_text_field = |field: TextFieldName, value: &str| match context.text_field_to_values_map.get_mut(&field) {
            Some(existing) => {
                if existing != value {
                    *existing = value.to_string();
                    context.inconsistent_text_fields.insert(field);
                }
            }
            None => {
                context.text_field_to_values_map.insert(field, value.to_string());
            }
        };
        if let Some(loaded_var) = a.schematic.variant_hierarchy.variants.values().next() {
            find_and_replace_text_field(TextFieldName::VariantName, &loaded_var.name);
            find_and_replace_text_field(TextFieldName::VariantDescription, &loaded_var.description);
        }
        find_and_replace_text_field(TextFieldName::DesignTitle, &a.header.job_title);
        for (field, value) in &context.text_field_to_values_map {
            let var_name = cadstar_to_kicad_field(*field).expect("the value map holds only fields with a KiCad name");
            self.text_vars.entry(var_name.to_string()).or_insert_with(|| value.clone());
        }
        for (var_name, value) in &context.filenames_to_text_map {
            self.text_vars.entry(var_name.clone()).or_insert_with(|| value.clone());
        }
    }

    pub(super) fn load_item_onto_kicad_sheet(&mut self, cadstar_sheet_id: &str, item: SchItem) -> Result<()> {
        match cadstar_sheet_id {
            "ALL_SHEETS" => {
                let sheet_ids: Vec<String> = self.l.a.sheets.sheet_names.keys().cloned().collect();
                for sheet_id in sheet_ids {
                    let screen = self.sheet_map.get(&sheet_id).ok_or_else(|| IoError("invalid map<K, T> key".to_string()))?.screen;
                    self.screens[screen].screen.items.push(duplicate(&item));
                }
            }
            "NO_SHEET" => {}
            _ => {
                if let Some(sheet) = self.sheet_map.get(cadstar_sheet_id) {
                    self.screens[sheet.screen].screen.items.push(item);
                }
            }
        }
        Ok(())
    }
}

fn duplicate(item: &SchItem) -> SchItem {
    let mut copy = item.clone();
    match &mut copy {
        SchItem::Text(text) => text.uuid = Kiid::random(),
        SchItem::Line(line) => line.uuid = Kiid::random(),
        SchItem::Shape(shape) => shape.uuid = Kiid::random(),
        _ => unreachable!("the loader places only texts, lines and arcs on all sheets"),
    }
    copy
}

fn field_shown(field: &Field) -> String {
    field_shown_text(field, &field.text.text)
}

fn ki_round(value: f64) -> i32 {
    crate::geom::util::ki_round(value)
}
