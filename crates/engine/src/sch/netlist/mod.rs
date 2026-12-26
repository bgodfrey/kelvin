// Port of KiCad 10.0.8 eeschema/netlist_exporters/netlist_generator.cpp and the netlist job of
// eeschema/eeschema_jobs_handler.cpp (JobExportNetlist).

mod allegro;
pub mod base;
mod cadstar;
mod footprint_pads;
mod orcadpcb2;
mod pads;
mod pin_map;
pub mod spice;
pub mod spice_run;
pub mod xml;
pub mod xnode;

use crate::io_error::IoError;
use crate::kicad11::{Output, refusal};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use crate::jobs::SchNetlistFormat;
use crate::library::tables::{add_common_settings, configured_rows};
use crate::library::{LibraryKind, LibraryRow};
use crate::project::library_table::{LibraryTable, LibraryTableType};
use crate::sch::connectivity::design::Design;
use crate::sch::connectivity::graph::ConnectionGraph;
use crate::sch::connectivity::items::{build_items, symbol_pins};
use crate::sch::connectivity::netclass::{NetClasses, label_assignments};
use crate::sch::connectivity::rule_area::{RuleArea, screen_rule_areas};
use crate::sch::connectivity::xref::pin_nets;
use crate::project::user_settings_dir;
use crate::sch::erc::library::project_environment;
use crate::sch::eeschema_helpers::{LoadedSchematic, load_schematic};
use crate::sch::field::FieldParent;
use crate::project::env_paths::make_relative_path;
use crate::sch::plot::job::screen_load_trees;
use crate::sch::symbol::Variant;
use crate::geom::rtree::RTree;
use crate::geom::V2;
use base::SymbolRef;

use footprint_pads::FootprintPads;
use xml::{GNL_ALL, GNL_OPT_BOM, GNL_OPT_KICAD, XmlExporter};
use xnode::Syntax;

pub const EESCHEMA_TOOL: &str = "Eeschema 10.0.8";

const SPICE_PIN_MAPS: &str = "Kelvin cannot make a SPICE netlist of a schematic with pin-to-pad maps. Nothing was written. Make this netlist in KiCad 11.";

pub const DEFAULT_WIRE_WIDTH: i32 = 6 * 254;
pub const DEFAULT_BUS_WIDTH: i32 = 12 * 254;

pub struct Netlist<'a> {
    pub loaded: &'a LoadedSchematic,
    pub design: &'a Design<'a>,
    pub graph: ConnectionGraph<'a>,
    pub date: String,
    lib_table: Option<LibraryTable>,
    configured_symbols: Vec<LibraryRow>,
    footprint_pads: Option<FootprintPads>,
    net_classes: NetClasses,
    pub rule_areas: Vec<Vec<RuleArea<'a>>>,
    pub item_orders: Vec<Vec<usize>>,
    trees: Vec<RTree<usize, i32, 3>>,
    load_exclusions: Vec<String>,
    pin_maps: pin_map::PinMaps,
}

pub fn load_with_variant(file: &Path, variant_names: &[String]) -> Result<LoadedSchematic, IoError> {
    let mut loaded = load_schematic(file)?;
    if let Some(variant) = variant_names.first().filter(|name| *name != "all") {
        loaded.schematic.variants.set_current_variant(variant);
    }
    refuse_unread_netlist(&loaded)?;
    Ok(loaded)
}

pub fn export_file(file: &Path, format: SchNetlistFormat, variant_names: &[String]) -> Result<String, IoError> {
    export_loaded(&crate::threads::DropLater::new(load_with_variant(file, variant_names)?), format)
}

pub fn with_variant_netlist<T>(
    file: &Path,
    variant_names: &[String],
    use_netlist: impl FnOnce(&mut Netlist) -> Result<T, IoError>,
) -> Result<T, IoError> {
    with_loaded(&load_with_variant(file, variant_names)?, use_netlist)
}

pub fn export_python_bom(file: &Path) -> Result<String, IoError> {
    with_netlist(file, python_bom)
}

pub fn python_bom(netlist: &mut Netlist) -> Result<String, IoError> {
    Ok(XmlExporter::new(netlist).make_root(GNL_ALL | GNL_OPT_BOM, Syntax::Xml).to_xml())
}

pub fn export_loaded(loaded: &LoadedSchematic, format: SchNetlistFormat) -> Result<String, IoError> {
    with_loaded(loaded, |netlist| netlist.write(format))
}

pub fn refuse_unread_netlist(loaded: &LoadedSchematic) -> Result<(), IoError> {
    refusal(&loaded.schematic.kicad11_unseen(), Output::Netlist)
        .or_else(|| pin_map::PinMaps::read(&loaded.schematic).partial(&loaded.schematic))
        .or_else(|| crate::sch::variant_override::missing(&loaded.schematic))
        .map_or(Ok(()), |why| Err(why.into()))
}

pub fn with_netlist<T>(file: &Path, use_netlist: impl FnOnce(&mut Netlist) -> Result<T, IoError>) -> Result<T, IoError> {
    let loaded = crate::threads::DropLater::new(load_schematic(file)?);
    refuse_unread_netlist(&loaded)?;
    with_loaded(&loaded, use_netlist)
}

pub fn with_loaded<T>(loaded: &LoadedSchematic, use_netlist: impl FnOnce(&mut Netlist) -> Result<T, IoError>) -> Result<T, IoError> {
    let design = new_design(loaded);
    use_netlist(&mut Netlist::new(loaded, &design))
}

pub fn new_design(loaded: &LoadedSchematic) -> Design<'_> {
    let project = loaded.project.as_ref();
    let text_vars = project.map(|p| p.text_variables()).unwrap_or_default();
    let mut design = Design::new(&loaded.schematic, loaded.top_names.clone(), text_vars);
    if let Some(project) = project {
        let setting = |key: &str| project.get(key).and_then(|v| v.as_u64()).and_then(|v| u32::try_from(v).ok());
        if let Some(separator) = setting("schematic.subpart_id_separator") {
            design.subpart_id_separator = separator;
        }
        if let Some(first) = setting("schematic.subpart_first_id") {
            design.subpart_first_id = first;
        }
    }
    design
}

fn load_trees(loaded: &LoadedSchematic) -> (Vec<RTree<usize, i32, 3>>, Vec<String>) {
    let schematic = &loaded.schematic;
    let root_file = &schematic.screens[schematic.top_levels[0].screen].file;
    screen_load_trees(root_file, schematic, loaded.top_names.clone(), loaded.parsed_symbols.as_ref())
}

pub fn load_item_orders(loaded: &LoadedSchematic) -> Vec<Vec<usize>> {
    item_orders_of(&load_trees(loaded).0, loaded)
}

fn item_orders_of(trees: &[RTree<usize, i32, 3>], loaded: &LoadedSchematic) -> Vec<Vec<usize>> {
    trees
        .iter()
        .zip(&loaded.schematic.screens)
        .map(|(tree, screen)| {
            let mut order = tree.items();
            order.retain(|&index| index < screen.screen.items.len());
            if order.is_empty() { (0..screen.screen.items.len()).collect() } else { order }
        })
        .collect()
}

impl<'a> Netlist<'a> {
    pub fn new(loaded: &'a LoadedSchematic, design: &'a Design<'a>) -> Netlist<'a> {
        crate::trace::mark("netlist: start");
        let table = build_items(design, DEFAULT_WIRE_WIDTH, DEFAULT_BUS_WIDTH);
        crate::trace::mark("netlist: build_items");
        let (trees, load_exclusions) = load_trees(loaded);
        crate::trace::mark("netlist: load_trees");
        let orders = item_orders_of(&trees, loaded);
        let graph = ConnectionGraph::recalculate(design, table, bus_aliases(loaded), orders);
        crate::trace::mark("netlist: recalculate");
        let lib_table = LibraryTable::read(&loaded.project_dir.join("sym-lib-table"), LibraryTableType::Symbol).ok();
        let compatible = crate::backplane::compatible();
        let configured_symbols = if compatible { configured_symbol_rows(&loaded.project_dir) } else { Vec::new() };
        let footprint_pads = compatible.then(|| FootprintPads::new(&loaded.project_dir));
        let net_settings = loaded.project.as_ref().map(|p| p.net_settings()).unwrap_or_default();
        let rule_areas: Vec<Vec<RuleArea<'a>>> = loaded.schematic.screens.iter().map(|s| screen_rule_areas(&s.screen.items)).collect();
        let net_classes = NetClasses::new(&net_settings, label_assignments(&graph, &rule_areas));
        design.set_pin_nets(pin_nets(design, &graph, &net_classes));
        crate::trace::mark("netlist: pin_nets");
        Netlist { loaded, design, graph, date: iso8601_now(), lib_table, configured_symbols, footprint_pads, net_classes, rule_areas, item_orders: Vec::new(), trees, load_exclusions, pin_maps: pin_map::PinMaps::read(&loaded.schematic) }
    }

    pub fn load_trees(&self) -> Vec<RTree<usize, i32, 3>> {
        self.trees.clone()
    }

    pub fn load_exclusions(&self) -> &[String] {
        &self.load_exclusions
    }

    pub fn write(&self, format: SchNetlistFormat) -> Result<String, IoError> {
        match format {
            SchNetlistFormat::KicadSexpr => Ok(XmlExporter::new(self).make_root(GNL_ALL | GNL_OPT_KICAD, Syntax::Sexpr).to_sexpr()),
            SchNetlistFormat::KicadXml => Ok(XmlExporter::new(self).make_root(GNL_ALL, Syntax::Xml).to_xml()),
            SchNetlistFormat::OrcadPcb2 => Ok(self.write_orcadpcb2()),
            SchNetlistFormat::Cadstar => Ok(self.write_cadstar()),
            SchNetlistFormat::Pads => Ok(self.write_pads()),
            SchNetlistFormat::Allegro => Ok(self.write_allegro()),
            SchNetlistFormat::Spice | SchNetlistFormat::SpiceModel if !self.pin_maps.is_empty() => Err(SPICE_PIN_MAPS.into()),
            SchNetlistFormat::Spice | SchNetlistFormat::SpiceModel => {
                let mut exporter = spice::SpiceExporter::new(self, format == SchNetlistFormat::SpiceModel);
                let options = if format == SchNetlistFormat::Spice { spice::OPTION_SIM_COMMAND } else { 0 };
                let text = exporter.write_netlist(options);
                if exporter.reporter.has_error() { Err(exporter.reporter.text().into()) } else { Ok(text) }
            }
        }
    }

    pub fn write_spice_from_sheet(&self, format: SchNetlistFormat, page: &str) -> Result<String, IoError> {
        let sheet = self.hierarchy().find(|&sheet| self.design.sheets[sheet].page_number == page).ok_or_else(|| IoError::new(format!("The schematic has no sheet with the page number {page}.")))?;
        let model = format == SchNetlistFormat::SpiceModel;
        let mut exporter = spice::SpiceExporter::new(self, model).with_current_sheet(sheet);
        let options = spice::OPTION_CUR_SHEET_AS_ROOT | if model { 0 } else { spice::OPTION_SIM_COMMAND };
        let text = exporter.write_netlist(options);
        if exporter.reporter.has_error() { Err(exporter.reporter.text().into()) } else { Ok(text) }
    }

    pub fn hierarchy(&self) -> impl Iterator<Item = usize> + '_ {
        self.loaded.hierarchy.iter().copied()
    }

    pub fn source_file(&self) -> String {
        let top = self.loaded.schematic.top_levels[0].screen;
        self.loaded.schematic.screens[top].file.to_string_lossy().into_owned()
    }

    pub fn screen_file_name(&self, screen: usize) -> String {
        crate::sch::hierarchy::full_name(&self.loaded.schematic.screens[screen].file)
    }

    pub fn sheet_fields(&self, sheet: usize) -> Vec<(String, String)> {
        let d = self.design;
        match d.last_sheet(sheet) {
            Some(item) => item.fields.iter().map(|f| (f.canonical_name(FieldParent::Sheet).to_owned(), f.text.text.clone())).collect(),
            None => {
                let info = &d.sheets[sheet];
                let name = d.top_names.get(info.top).cloned().unwrap_or_default();
                let file = &self.loaded.schematic.screens[info.screen].file;
                let file = match self.loaded.project {
                    Some(_) => file.strip_prefix(&self.loaded.project_dir).unwrap_or(file).to_string_lossy().into_owned(),
                    None => {
                        let absolute = std::path::absolute(file).unwrap_or_else(|_| file.clone());
                        let working = std::env::current_dir().unwrap_or_default();
                        make_relative_path(&absolute.to_string_lossy(), &working.to_string_lossy())
                    }
                };
                vec![("Sheetname".to_string(), name), ("Sheetfile".to_string(), file.replace('\\', "/"))]
            }
        }
    }

    pub fn symbol_box(&self, s: SymbolRef<'a>, sheet: usize) -> (V2, V2) {
        let pins = symbol_pins(&self.graph.table, self.design, s.0, s.1, s.2, sheet);
        pins.iter().map(|&pin| self.graph.item(pin).position()).fold((s.2.position, s.2.position), |(min, max), p| {
            (V2 { x: min.x.min(p.x), y: min.y.min(p.y) }, V2 { x: max.x.max(p.x), y: max.y.max(p.y) })
        })
    }

    pub fn rule_area_flag(&self, s: SymbolRef<'a>, sheet: usize, of_area: impl Fn(&crate::sch::items::RuleArea) -> bool) -> bool {
        let (min, max) = self.symbol_box(s, sheet);
        self.rule_areas[s.0].iter().any(|area| of_area(area.area) && area.collides_box(min, max))
    }

    pub fn resolve_excluded_from_sim(&self, screen: usize, symbol: &crate::sch::symbol::Symbol, sheet: usize) -> bool {
        if symbol.excluded_from_sim {
            return true;
        }
        let design = self.design;
        let shown = |field: &crate::sch::field::Field| crate::sch::bounding_box::field_shown_text(field, &design.symbol_field_text(screen, symbol, field, sheet));
        let bbox = crate::sch::bounding_box::symbol_bbox(symbol, design.lib_symbol(screen, symbol), crate::sch::bounding_box::DrawingSettings::default().max_error, &shown);
        let (min, max) = (V2 { x: bbox.left(), y: bbox.top() }, V2 { x: bbox.right(), y: bbox.bottom() });
        self.rule_areas[screen].iter().any(|area| area.area.excluded_from_sim && area.collides_box(min, max))
    }

    pub fn resolve_excluded_from_bom(&self, s: SymbolRef<'a>, sheet: usize) -> bool {
        s.2.excluded_from_bom || self.rule_area_flag(s, sheet, |area| area.excluded_from_bom)
    }

    pub fn resolve_excluded_from_board(&self, s: SymbolRef<'a>, sheet: usize) -> bool {
        s.2.excluded_from_board || self.rule_area_flag(s, sheet, |area| area.excluded_from_board)
    }

    pub fn resolve_dnp(&self, s: SymbolRef<'a>, sheet: usize) -> bool {
        s.2.dnp || self.rule_area_flag(s, sheet, |area| area.dnp)
    }

    pub fn sheet_flag(&self, sheet: usize, variant: &str, of_variant: impl Fn(&Variant) -> bool, of_sheet: impl Fn(&crate::sch::sheet::Sheet) -> bool) -> bool {
        let d = self.design;
        let path = &d.sheets[sheet].path.0;
        d.sheets[sheet].chain.iter().enumerate().any(|(level, &(screen, index))| {
            let item = d.sheet_item(screen, index);
            let parent = crate::sch::common::KiidPath(path[..level + 1].to_vec());
            match item.instances.iter().find(|i| i.path == parent).and_then(|i| i.variants.get(variant)) {
                Some(v) => of_variant(v),
                None => of_sheet(item),
            }
        })
    }

    pub fn variant_names(&self) -> &BTreeSet<String> {
        &self.loaded.schematic.variants.names
    }

    pub fn variant_description(&self, name: &str) -> &str {
        self.loaded.schematic.variants.get_variant_description(name)
    }

    pub fn library_uri(&self, nickname: &str) -> Option<String> {
        let project = self.lib_table.as_ref().and_then(|table| table.row(nickname)).map(|row| row.uri.clone());
        project.or_else(|| self.configured_symbols.iter().find(|row| row.nickname == nickname).map(|row| row.uri.clone()))
    }

    pub fn net_class(&self, net_name: &str) -> String {
        self.net_classes.effective_name(net_name)
    }
}

fn configured_symbol_rows(project_dir: &Path) -> Vec<LibraryRow> {
    let settings_dir = user_settings_dir();
    let mut environment = project_environment(project_dir);
    add_common_settings(&mut environment, settings_dir.as_deref());
    configured_rows(LibraryKind::Symbol, settings_dir.as_deref(), Some(project_dir), &environment)
}

pub fn bus_aliases(loaded: &LoadedSchematic) -> HashMap<String, Vec<String>> {
    crate::sch::bus_aliases::bus_alias_cache(&loaded.schematic.bus_aliases)
}

fn iso8601_now() -> String {
    let seconds = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}", rest / 3600, rest / 60 % 60, rest % 60)
}
