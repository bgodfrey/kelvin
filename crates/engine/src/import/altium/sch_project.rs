// Port of KiCad 10.0.8 eeschema/sch_io/altium/sch_io_altium.cpp: LoadSchematicProject and the project import branch of
// LoadSchematicFile (the virtual root, top-level sheets, hierarchical to global labels, project variants).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::io_error::IoError;
use crate::geom::V2;
use crate::import::common::wx_log::WxLog;
use crate::kiid::Kiid;
use crate::sch::annotate::symbol_ref;
use crate::pcb::embedded::EmbeddedFiles;
use crate::sch::field::FieldId;
use crate::sch::format::mils_to_iu;
use crate::sch::hierarchy::{LoadedScreen, Schematic, TopLevel, TopLevelSheetInfo};
use crate::sch::label::{Label, LabelKind, set_spin_style, spin_style};
use crate::sch::screen::{SchItem, Screen};
use crate::sch::sheet::Sheet;

use super::project_variants::{ProjectVariant, VariantEntry, parse_altium_project_variants};
use super::sch_file::{LoadedSchematic, kicad_file_name, line_widths, update_symbol_links};
use super::sch_loader::{ItemRef, Result, SchLoader, SheetFrame};
use super::sch_post::{altium_derive_sheet_name, normalize_repeated_sheet_instances};

fn lower_stem(path: &Path) -> String {
    path.file_stem().map(|stem| stem.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn count_sheets(screens: &[LoadedScreen], targets: &HashMap<Kiid, usize>, screen: usize, file: &Path, ancestors: &mut Vec<usize>) -> usize {
    if ancestors.contains(&screen) {
        return 0;
    }
    ancestors.push(screen);
    let mut count = 0;
    for item in &screens[screen].screen.items {
        let SchItem::Sheet(sheet) = item else { continue };
        let Some(&target) = targets.get(&sheet.uuid) else { continue };
        if screens[target].file == file {
            count += 1;
        }
        count += count_sheets(screens, targets, target, file, ancestors);
    }
    ancestors.pop();
    count
}

impl SchLoader<'_> {
    fn load_schematic_project(&mut self, properties: &BTreeMap<String, String>) -> Result<(BTreeMap<PathBuf, Kiid>, HashMap<Kiid, String>)> {
        let (mut x, mut y, mut page) = (1, 1, 1);
        let mut sheets: BTreeMap<PathBuf, Kiid> = BTreeMap::new();
        let mut pages: HashMap<Kiid, String> = HashMap::new();
        let mut names: BTreeSet<String> = BTreeSet::new();
        for (key, file) in properties {
            if !key.starts_with("sch") {
                continue;
            }
            let altium_file = PathBuf::from(file);
            let stem = lower_stem(&altium_file);
            if self.screens.iter().any(|loaded| lower_stem(&loaded.file) == stem) {
                continue;
            }

            let file_name = kicad_file_name(&altium_file);
            let mut sheet = Sheet::new();
            sheet.position = V2::new(x * mils_to_iu(1000.0), y * mils_to_iu(1000.0));
            sheet.size = V2::new(mils_to_iu(500.0), mils_to_iu(150.0));
            sheet.fields.iter_mut().find(|field| field.id == FieldId::SheetFilename).expect("a sheet has a file field").set_text(&file_name);
            let sheet_uuid = sheet.uuid;

            let target = self.push_screen(self.project_dir.join(&file_name));
            let item = self.screens[0].screen.items.len();
            self.screens[0].screen.items.push(SchItem::Sheet(sheet));
            self.sheet_targets.insert(sheet_uuid, target);
            let page_number = page.to_string();
            page += 1;

            self.sheet_path.push(SheetFrame { screen: target, uuid: sheet_uuid, item: Some(ItemRef { screen: 0, item }) });
            self.parse_altium_sch(&altium_file)?;
            self.sheet_path.pop();

            if let SchItem::Sheet(sheet) = &mut self.screens[0].screen.items[item] {
                if sheet.name().trim().is_empty() {
                    let name = altium_derive_sheet_name(file, &names);
                    sheet.fields.iter_mut().find(|field| field.id == FieldId::SheetName).expect("a sheet has a name field").set_text(&name);
                }
                names.insert(sheet.name().to_string());
            }
            pages.insert(sheet_uuid, page_number);
            sheets.insert(self.project_dir.join(&file_name), sheet_uuid);

            x += 2;
            if x > 10 {
                x = 1;
                y += 2;
            }
        }

        for (file, uuid) in &sheets {
            if count_sheets(&self.screens, &self.sheet_targets, 0, file, &mut Vec::new()) > 1 {
                self.screens[0].screen.items.retain(|item| !matches!(item, SchItem::Sheet(sheet) if sheet.uuid == *uuid));
            }
        }
        Ok((sheets, pages))
    }
}

fn convert_hierarchical_labels(screen: &mut Screen) {
    let items = std::mem::take(&mut screen.items);
    let (hierarchical, others): (Vec<SchItem>, Vec<SchItem>) =
        items.into_iter().partition(|item| matches!(item, SchItem::Label(label) if label.kind == LabelKind::Hierarchical));
    screen.items = others;
    for item in hierarchical {
        let SchItem::Label(hierarchical) = item else { unreachable!("the partition keeps hierarchical labels") };
        let mut global = Label::new(LabelKind::Global);
        global.text.pos = hierarchical.text.pos;
        global.text.text = hierarchical.text.text.clone();
        for field in &mut global.fields {
            field.text.pos = hierarchical.text.pos;
        }
        global.shape = hierarchical.shape;
        set_spin_style(&mut global.text, spin_style(&hierarchical.text), true);
        screen.items.push(SchItem::Label(global));
    }
}

fn reachable_screens(screens: &[LoadedScreen], targets: &HashMap<Kiid, usize>, roots: &[usize]) -> Vec<usize> {
    let mut seen: HashSet<usize> = HashSet::new();
    let mut stack: Vec<usize> = roots.to_vec();
    while let Some(screen) = stack.pop() {
        if !seen.insert(screen) {
            continue;
        }
        for item in &screens[screen].screen.items {
            if let SchItem::Sheet(sheet) = item && let Some(&target) = targets.get(&sheet.uuid) {
                stack.push(target);
            }
        }
    }
    let mut kept: Vec<usize> = seen.into_iter().collect();
    kept.sort_unstable();
    kept
}

fn variant_entries(variants: &[ProjectVariant], by_unique_id: bool) -> BTreeMap<&str, Vec<(&str, &VariantEntry)>> {
    let mut lookup: BTreeMap<&str, Vec<(&str, &VariantEntry)>> = BTreeMap::new();
    for variant in variants {
        for entry in &variant.variations {
            if by_unique_id {
                if !entry.unique_id.is_empty() {
                    lookup.entry(entry.unique_id.as_str()).or_default().push((variant.name.as_str(), entry));
                }
            } else {
                lookup.entry(entry.designator.as_str()).or_default().push((variant.name.as_str(), entry));
            }
        }
    }
    lookup
}

fn apply_project_variants(schematic: &mut Schematic, variants: &[ProjectVariant], symbol_to_uid: &HashMap<Kiid, String>) {
    for variant in variants {
        schematic.variants.add_variant(&variant.name);
        if !variant.description.is_empty() && variant.description != variant.name {
            schematic.variants.set_variant_description(&variant.name, &variant.description);
        }
    }
    let by_unique_id = variant_entries(variants, true);
    let by_designator = variant_entries(variants, false);
    let paths = schematic.hierarchy.clone();
    for path in &paths {
        for item in &mut schematic.screens[path.screen].screen.items {
            let SchItem::Symbol(symbol) = item else { continue };
            let unique_id_entries = symbol_to_uid.get(&symbol.uuid).and_then(|unique_id| by_unique_id.get(unique_id.as_str()));
            let applicable: Vec<(&str, &VariantEntry)> = match unique_id_entries {
                Some(entries) if entries.len() == 1 => entries.clone(),
                Some(entries) => {
                    let reference = symbol_ref(symbol, &path.path);
                    entries.iter().filter(|(_, entry)| entry.designator == reference).copied().collect()
                }
                None => by_designator.get(symbol_ref(symbol, &path.path).as_str()).cloned().unwrap_or_default(),
            };
            for (variant_name, entry) in applicable {
                let mut variant = symbol.new_variant(variant_name);
                if entry.kind == 1 {
                    variant.dnp = true;
                    variant.excluded_from_bom = true;
                    variant.excluded_from_pos_files = true;
                } else if entry.kind == 0 {
                    for (key, value) in &entry.alternate_fields {
                        if key.eq_ignore_ascii_case("LibReference") {
                            variant.fields.insert("Value".to_string(), value.clone());
                        } else if key.eq_ignore_ascii_case("Description") {
                            variant.fields.insert("Description".to_string(), value.clone());
                        } else if key.eq_ignore_ascii_case("Footprint") {
                            variant.fields.insert("Footprint".to_string(), value.clone());
                        }
                    }
                }
                symbol.add_variant(&path.path, variant);
            }
        }
    }
}

pub fn load_schematic_project(properties: &BTreeMap<String, String>, project_dir: &Path, project_name: &str, log: &mut WxLog) -> std::result::Result<LoadedSchematic, IoError> {
    let mut loader = SchLoader::new(log);
    loader.project_dir = project_dir.to_path_buf();
    loader.project_name = project_name.to_string();
    loader.root_file_path = Some(PathBuf::new());
    loader.screens.push(LoadedScreen { file: PathBuf::new(), screen: Screen::new().into() });
    loader.sheet_path.push(SheetFrame { screen: 0, uuid: Kiid::NIL, item: None });
    let (sheets, pages) = loader.load_schematic_project(properties)?;
    if sheets.is_empty() {
        return Err(IoError::new("The project lists no schematic that can be loaded."));
    }

    loader.flush_messages();
    let mut screens = std::mem::take(&mut loader.screens);
    let sheet_targets = std::mem::take(&mut loader.sheet_targets);
    let mut parts = std::mem::take(&mut loader.symbol_parts);
    let symbol_to_uid = std::mem::take(&mut loader.symbol_to_uid);
    let text_vars = std::mem::take(&mut loader.text_vars);

    let top_sheets: Vec<Sheet> = screens[0].screen.items.iter().filter_map(|item| if let SchItem::Sheet(sheet) = item { Some(sheet.clone()) } else { None }).collect();
    let top_screens: Vec<usize> = top_sheets.iter().map(|sheet| sheet_targets[&sheet.uuid]).collect();
    for (sheet, &screen) in top_sheets.iter().zip(&top_screens) {
        screens[screen].screen.uuid = sheet.uuid;
        screens[screen].screen.root_page = pages.get(&sheet.uuid).cloned();
        convert_hierarchical_labels(&mut screens[screen].screen);
    }

    let kept = reachable_screens(&screens, &sheet_targets, &top_screens);
    let new_index: HashMap<usize, usize> = kept.iter().enumerate().map(|(new, &old)| (old, new)).collect();
    let targets: HashMap<Kiid, usize> = sheet_targets.iter().filter_map(|(uuid, old)| new_index.get(old).map(|&new| (*uuid, new))).collect();
    let mut targets = targets;
    let mut screens: Vec<LoadedScreen> = kept.iter().map(|&old| std::mem::replace(&mut screens[old], LoadedScreen { file: PathBuf::new(), screen: Screen::new().into() })).collect();
    let unplaced: Vec<Kiid> = screens
        .iter()
        .flat_map(|loaded| loaded.screen.items.iter())
        .filter_map(|item| match item {
            SchItem::Sheet(sheet) if !targets.contains_key(&sheet.uuid) => Some(sheet.uuid),
            _ => None,
        })
        .collect();
    for uuid in unplaced {
        screens.push(LoadedScreen { file: PathBuf::new(), screen: Screen::new().into() });
        targets.insert(uuid, screens.len() - 1);
    }
    update_symbol_links(&mut screens, &mut parts);
    let (min_wire_width, min_bus_width) = line_widths(&screens);

    let sheet_screens: Vec<Vec<usize>> = screens
        .iter()
        .map(|loaded| loaded.screen.items.iter().filter_map(|item| if let SchItem::Sheet(sheet) = item { Some(targets[&sheet.uuid]) } else { None }).collect())
        .collect();
    let top_levels: Vec<TopLevel> = top_sheets.iter().zip(&top_screens).map(|(sheet, old)| TopLevel { screen: new_index[old], uuid: sheet.uuid }).collect();
    let top_level_sheets: Vec<TopLevelSheetInfo> = top_sheets
        .iter()
        .map(|sheet| TopLevelSheetInfo { file_name: sheet.file_name().to_string(), name: sheet.name().to_string(), uuid: sheet.uuid })
        .collect();

    let mut schematic = Schematic {
        screens,
        top_levels,
        sheet_screens,
        hierarchy: Vec::new(),
        project_name: project_name.to_string(),
        embedded_fonts: false,
        embedded_files: EmbeddedFiles::default(),
        errors: Vec::new(),
        bus_aliases: Vec::new(),
        variants: Default::default(),
    };
    normalize_repeated_sheet_instances(&mut schematic);
    if let Some(project_file) = properties.get("project_file") {
        let variants = parse_altium_project_variants(Path::new(project_file));
        apply_project_variants(&mut schematic, &variants, &symbol_to_uid);
    }
    Ok(LoadedSchematic { schematic, min_wire_width, min_bus_width, top_level_sheets, text_vars })
}
