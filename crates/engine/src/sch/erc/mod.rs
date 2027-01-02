// Port of KiCad 10.0.8 eeschema/erc/erc.cpp (ERC_TESTER::RunTests).

pub mod annotation;
mod connections;
pub mod describe;
pub mod diff_report;
mod geometry;
pub mod item;
mod label_text;

pub use label_text::is_operating_point;
mod bus11;
mod kicad11;
mod labels;
pub mod marker_list;
pub(crate) mod library;
pub mod mismatch;
mod pins;
pub mod report;
pub mod screens;
pub mod settings;
mod sim;
#[cfg(test)]
mod tests;
mod texts;
mod units;

use crate::io_error::IoError;
use crate::kicad11::incomplete_check;
use std::collections::BTreeMap;
use std::path::Path;

use crate::geom::V2;
use crate::geom::rtree::Cursor;
use crate::progress_reporter::ProgressReporter;
use crate::sch::annotate::SymbolFilter;
use crate::sch::connectivity::dangling::Dangling;
use crate::sch::eeschema_helpers::load_schematic;
use crate::sch::netlist::{Netlist, with_loaded};
use crate::sch::screen::SchItem;

use describe::Units;
use item::{ErcCode, ErcItem, Marker};
use screens::Screens;
use library::Libraries;
use settings::ErcSettings;

pub struct Erc<'n, 'a> {
    pub netlist: &'n mut Netlist<'a>,
    pub settings: &'n ErcSettings,
    pub dangling: Dangling,
    pub screens: Screens,
    pub show_all_errors: bool,
    ref_map: BTreeMap<String, Vec<units::Reference>>,
}

pub fn json_report_file(file: &Path, severities: i32, units: Units) -> Result<String, IoError> {
    report_file(file, severities, units, true, &BTreeMap::new()).map(|(report, _)| report)
}

pub fn report_file(file: &Path, severities: i32, units: Units, json: bool, overrides: &BTreeMap<String, String>) -> Result<(String, usize), IoError> {
    crate::trace::mark("erc: start");
    let mut loaded = crate::threads::DropLater::new(load_schematic(file)?);
    crate::trace::mark("erc: loaded");
    if let Some(project) = loaded.project.as_mut().filter(|_| !overrides.is_empty()) {
        let mut variables = project.text_variables();
        variables.extend(overrides.iter().map(|(name, value)| (name.clone(), value.clone())));
        project.set_text_variables(&variables);
    }
    with_loaded(&loaded, |netlist| {
        let settings = ErcSettings::for_netlist(netlist);
        let markers = run(netlist, &settings);
        crate::trace::mark("erc: run");
        let (shown, _) = report::provider(netlist, &settings, &markers, severities);
        let text = if json {
            report::json_report(netlist, &settings, &markers, severities, units)
        } else {
            report::text_report(netlist, &settings, &markers, severities, units)
        };
        Ok((text, shown.len()))
    })
}

fn annotation_of_every_run(netlist: &Netlist, settings: &ErcSettings) -> Vec<Marker> {
    // Forced by Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) eeschema/erc/erc.cpp ERC_TESTER::TestAnnotation: every run checks the annotation, power symbols left out.
    let mut markers = annotation::annotation_markers(netlist, &annotation::project_annotation_settings(netlist), SymbolFilter::NonPower);
    markers.retain(|marker| settings.is_test_enabled(marker.item.code));
    markers
}

pub fn run(netlist: &mut Netlist, settings: &ErcSettings) -> Vec<Marker> {
    let annotation = if crate::backplane::compatible() { annotation_of_every_run(netlist, settings) } else { Vec::new() };
    let mut erc = Erc::new(netlist, settings);
    for marker in annotation {
        erc.screens.add(marker);
    }
    crate::trace::mark("erc: new");
    run_tests_and_exclusions(erc, None)
}

pub fn run_dialog(netlist: &mut Netlist, settings: &ErcSettings, progress: Option<&ProgressReporter>, show_all_errors: bool) -> Vec<Marker> {
    let markers = if crate::backplane::compatible() {
        annotation_of_every_run(netlist, settings)
    } else {
        annotation::annotation_markers(netlist, &annotation::project_annotation_settings(netlist), SymbolFilter::All)
    };
    let mut erc = Erc::new(netlist, settings);
    erc.show_all_errors = show_all_errors;
    for marker in markers {
        erc.screens.add(marker);
    }
    run_tests_and_exclusions(erc, progress)
}

fn run_tests_and_exclusions(mut erc: Erc, progress: Option<&ProgressReporter>) -> Vec<Marker> {
    erc.run_tests(&|message| {
        progress.is_none_or(|progress| {
            progress.advance_phase(message);
            progress.keep_refreshing()
        })
    });
    let settings = erc.settings;
    erc.netlist.item_orders = (0..erc.netlist.loaded.schematic.screens.len()).map(|screen| erc.screens.items(screen)).collect();
    let netlist = &*erc.netlist;
    let mut markers = erc.screens.into_markers(|index| {
        let serialized = netlist.load_exclusions().get(index).filter(|serialized| settings.exclusions.contains(*serialized))?;
        report::exclusion_marker(netlist, serialized, settings)
    });
    report::resolve_exclusions(netlist, &mut markers, settings);
    if let Some(message) = incomplete_check(&netlist.loaded.schematic.kicad11_unseen()) {
        let item = ErcItem::new(ErcCode::GenericError).message(message);
        markers.push(Marker { item, position: V2::default(), screen: 0, excluded: false, comment: String::new() });
    }
    markers
}

impl<'n, 'a> Erc<'n, 'a> {
    pub fn new(netlist: &'n mut Netlist<'a>, settings: &'n ErcSettings) -> Erc<'n, 'a> {
        let mut dangling = netlist.graph.dangling();
        for (screen, areas) in netlist.rule_areas.iter().enumerate() {
            for (index, item) in netlist.design.screen(screen).items.iter().enumerate() {
                if let SchItem::Label(label) = item
                    && areas.iter().any(|area| area.directives.iter().any(|&d| std::ptr::eq(d, label)))
                    && let Some(id) = netlist.graph.table.first[screen][index]
                {
                    dangling.start[id] = false;
                }
            }
        }
        let item_counts = netlist.loaded.schematic.screens.iter().map(|s| s.screen.items.len()).collect();
        let trees = netlist.load_trees();
        let screens = Screens::new(trees, item_counts);
        let mut erc = Erc { netlist, settings, dangling, screens, show_all_errors: false, ref_map: BTreeMap::new() };
        erc.ref_map = erc.multi_unit_symbols();
        erc
    }

    fn run_graph_erc(&mut self) {
        self.netlist.graph.run_erc(self.settings, &self.dangling, &mut self.screens);
    }
}

impl Erc<'_, '_> {
    fn enabled(&self, code: ErcCode) -> bool {
        self.settings.is_test_enabled(code)
    }

    fn check_screens(&self) -> Vec<(usize, Option<usize>)> {
        let design = self.netlist.design;
        if self.netlist.loaded.schematic.kicad11_rules_note().is_some() {
            self.netlist.loaded.hierarchy.iter().map(|&sheet| (design.sheets[sheet].screen, Some(sheet))).collect()
        } else {
            (0..design.schematic.screens.len()).map(|screen| (screen, None)).collect()
        }
    }

    pub fn add_marker(&mut self, item: ErcItem, position: V2, screen: usize) {
        self.screens.add(Marker { item, position, screen, excluded: false, comment: String::new() });
    }

    pub fn for_each_of_type(&mut self, screen: usize, kind: i32, body: impl FnMut(&mut Self, usize)) {
        let cursor = self.screens.of_type(screen, kind);
        self.walk(screen, cursor, body);
    }

    pub fn for_each_item(&mut self, screen: usize, body: impl FnMut(&mut Self, usize)) {
        let cursor = self.screens.all(screen);
        self.walk(screen, cursor, body);
    }

    fn walk(&mut self, screen: usize, mut cursor: Cursor<i32, 3>, mut body: impl FnMut(&mut Self, usize)) {
        while let Some(index) = self.screens.current(screen, &cursor) {
            if let Some(index) = index {
                body(self, index);
            }
            self.screens.advance(screen, &mut cursor);
        }
    }

    pub fn sheet_screen(&self, sheet: usize) -> usize {
        self.netlist.design.sheets[sheet].screen
    }

    fn run_tests(&mut self, phase: &dyn Fn(&str) -> bool) -> Option<()> {
        let advance = |message: &str| {
            crate::trace::mark(message);
            phase(message).then_some(())
        };
        let starts = |erc: &Self, codes: &[ErcCode], message: &str| -> Option<bool> {
            if !codes.iter().any(|&code| erc.enabled(code)) {
                return Some(false);
            }
            advance(message).map(|()| true)
        };
        use ErcCode::*;
        if starts(self, &[DuplicateSheetName], "Checking sheet names...")? {
            self.test_duplicate_sheet_names();
        }
        advance("Checking conflicts...")?;
        self.run_graph_erc();
        if self.netlist.loaded.schematic.kicad11_rules_note().is_some() {
            self.test_kicad11();
            if self.enabled(ErcCode::BusToBusConflict) {
                self.bus_conflicts();
            }
        }
        advance("Checking units...")?;
        if starts(self, &[DifferentUnitFp], "Checking footprints...")? {
            self.test_multiunit_footprints();
        }
        if [MissingUnit, MissingInputPin, MissingPowerInputPin, MissingBidiPin].into_iter().any(|code| self.enabled(code)) {
            self.test_missing_units();
        }
        advance("Checking pins...")?;
        if self.enabled(DifferentUnitNet) {
            self.test_mult_unit_pin_conflicts();
        }
        if self.enabled(DuplicatePinError) {
            self.test_duplicate_pin_nets();
        }
        if self.enabled(PinToPinError) || self.enabled(PinToPinWarning) || self.enabled(PowerpinNotDriven) || self.enabled(PinNotDriven) {
            self.test_pin_to_pin();
        }
        if self.enabled(GroundPinNotGround) {
            self.test_ground_pins();
        }
        if self.enabled(StackedPinSyntax) {
            self.test_stacked_pin_notation();
        }
        if starts(self, &[SimilarLabels, SimilarPower, SimilarLabelAndPower], "Checking similar labels...")? {
            self.test_similar_labels();
        }
        if starts(self, &[SameLocalGlobalLabel, SameLocalGlobalPower], "Checking local and global labels...")? {
            self.test_same_local_global_label();
        }
        if starts(self, &[UnresolvedVariable], "Checking for unresolved variables...")? {
            self.test_text_vars();
        }
        if starts(self, &[FieldNameWhitespace], "Checking field names...")? {
            self.test_field_name_whitespace();
        }
        if starts(self, &[SimulationModel], "Checking SPICE models...")? {
            self.test_sim_model_issues();
        }
        if starts(self, &[NoconnectConnected], "Checking no connect pins for connections...")? {
            self.test_no_connect_pins();
        }
        let loaded = self.netlist.loaded;
        let mut libraries = Libraries::new(&loaded.project_dir, loaded.project.is_some());
        if starts(self, &[LibSymbolIssues, LibSymbolMismatch], "Checking for library symbol issues...")? {
            self.test_lib_symbol_issues(&mut libraries);
        }
        if starts(self, &[FootprintLinkIssues], "Checking for footprint link issues...")? {
            self.test_footprint_link_issues(&mut libraries);
        }
        if starts(self, &[FootprintFilters], "Checking footprint assignments against footprint filters...")? {
            self.test_footprint_filters();
        }
        if starts(self, &[EndpointOffGrid], "Checking for off grid pins and wires...")? {
            self.test_off_grid_endpoints();
        }
        if starts(self, &[FourWayJunction], "Checking for four way junctions...")? {
            self.test_four_way_junction();
        }
        if starts(self, &[LabelMultipleWires], "Checking for labels on more than one wire...")? {
            self.test_label_multiple_wires();
        }
        if starts(self, &[UndefinedNetclass], "Checking for undefined netclasses...")? {
            self.test_missing_netclasses();
        }
        Some(())
    }
}
