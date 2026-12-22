// Port of KiCad 10.0.8 eeschema/dialogs/dialog_erc.cpp (UpdateData, updateDisplayedCounts, the ignored tests list,
// the sheet that OnERCItemSelected shows) and ERC_TREE_MODEL::GetValue of eeschema/erc/erc_item.cpp.

use crate::geom::V2;
use crate::jobs::{RPT_SEVERITY_ERROR, RPT_SEVERITY_EXCLUSION, RPT_SEVERITY_WARNING};
use crate::rc_tree::{ItemDetail, MarkerNode, Page, TREE_LIMIT, tab_title};
use crate::sch::netlist::Netlist;

use super::describe::{Describer, Units, current_sheet};
use super::item::{ErcCode, Marker, RPT_SEVERITY_IGNORE};
use super::label_text::LabelText;
use super::report::{item_map, mapped, marker_severity, provider, serialize};
use super::settings::ErcSettings;

#[derive(Debug, Clone, PartialEq)]
pub struct ErcLists {
    pub violations: Page,
    pub errors: usize,
    pub warnings: usize,
    pub exclusions: usize,
    pub ignored_title: String,
    pub ignored: Vec<(ErcCode, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ErcMarker {
    pub raw: usize,
    pub node: MarkerNode,
    pub code: ErcCode,
    pub position: V2,
    pub sheet: String,
    pub sheets: Vec<String>,
    pub details: Vec<ItemDetail>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ErcMarkers {
    pub markers: Vec<ErcMarker>,
    pub errors: usize,
    pub warnings: usize,
    pub exclusions: usize,
    pub ignored: Vec<(ErcCode, String)>,
}

impl ErcMarkers {
    pub fn new(netlist: &Netlist, settings: &ErcSettings, markers: &[Marker], units: Units) -> ErcMarkers {
        let (listed, [errors, warnings, exclusions]) =
            provider(netlist, settings, markers, RPT_SEVERITY_ERROR | RPT_SEVERITY_WARNING | RPT_SEVERITY_EXCLUSION);
        let hierarchy = netlist.loaded.hierarchy.clone();
        let labels = LabelText::new(&netlist.graph, &hierarchy, netlist.loaded.project.as_ref(), current_sheet(netlist.design));
        let mut describer = Describer::new(&netlist.graph, labels, units);
        let labels = LabelText::new(&netlist.graph, &hierarchy, netlist.loaded.project.as_ref(), current_sheet(netlist.design));
        let mut in_mm = Describer::new(&netlist.graph, labels, Units::Mm);
        let map = item_map(netlist);
        let design = netlist.design;
        let path = |k: usize| design.sheets[k].path.as_string();
        let listed = listed
            .iter()
            .map(|&index| {
                let marker = &markers[index];
                let item = &marker.item;
                let mut node =
                    MarkerNode::new(serialize(netlist, marker), marker_severity(settings, marker), settings.severity(item.code), &item.error_message());
                let parts = item.main.map(|main| (main, item.main_sheet)).into_iter().chain(item.main.and(item.aux).map(|aux| (aux, item.aux_sheet)));
                let mut details = Vec::new();
                for (part, sheet) in parts {
                    let part = mapped(netlist, &map, part);
                    node.add_item(super::report::item_uuid(netlist, part), &describer.describe(part, sheet));
                    details.push(ItemDetail { id: super::report::item_uuid(netlist, part), text: in_mm.describe(part, sheet), at: in_mm.position(part), sheet: sheet.map(path).unwrap_or_default() });
                }
                node.set_comment(marker.excluded, &marker.comment);
                let shows = |k: usize| item.specific_sheet.map_or(design.sheets[k].screen == marker.screen, |specific| specific == k);
                let sheets: Vec<String> = hierarchy.iter().copied().filter(|&k| shows(k)).map(path).collect();
                let sheet = item.main_sheet.filter(|&k| shows(k)).map(path).or_else(|| sheets.first().cloned()).unwrap_or_default();
                ErcMarker { raw: index, node, code: item.code, position: marker.position, sheet, sheets, details }
            })
            .collect();
        ErcMarkers { markers: listed, errors, warnings, exclusions, ignored: ignored_tests(settings) }
    }

    pub fn apply_settings(&mut self, settings: &ErcSettings) -> bool {
        let before = self.clone();
        self.markers.retain_mut(|marker| {
            let severity = settings.severity(marker.code);
            if severity == RPT_SEVERITY_IGNORE {
                return false;
            }
            marker.node.set_code_severity(severity, true);
            let excluded = settings.exclusions.contains(&marker.node.key);
            marker.node.set_excluded(excluded, settings.exclusion_comments.get(&marker.node.key).map_or("", String::as_str));
            true
        });
        self.ignored = ignored_tests(settings);
        self.recount();
        *self != before
    }

    fn recount(&mut self) {
        let total = |severity: i32| self.markers.iter().filter(|marker| marker.node.severity == severity).count();
        (self.errors, self.warnings, self.exclusions) = (total(RPT_SEVERITY_ERROR), total(RPT_SEVERITY_WARNING), total(RPT_SEVERITY_EXCLUSION));
    }

    pub fn delete(&mut self, index: usize) {
        if index < self.markers.len() {
            self.markers.remove(index);
            self.recount();
        }
    }

    pub fn delete_all(&mut self, with_exclusions: bool) {
        self.markers.retain(|marker| !with_exclusions && marker.node.severity == RPT_SEVERITY_EXCLUSION);
        self.recount();
    }

    pub fn shown(&self, severities: i32) -> impl Iterator<Item = &ErcMarker> {
        self.filtered(severities).take(TREE_LIMIT)
    }

    fn filtered(&self, severities: i32) -> impl Iterator<Item = &ErcMarker> {
        self.markers.iter().filter(move |marker| marker.node.severity & severities != 0)
    }

    pub fn count(&self, severities: i32) -> usize {
        self.filtered(severities).count()
    }

    pub fn title(&self, severities: i32) -> String {
        tab_title("Violations (%s)", Some(self.count(severities)), false)
    }

    pub fn ignored_title(&self) -> String {
        tab_title("Ignored Tests (%s)", Some(self.ignored.len()), false)
    }

    pub fn lists(&self, severities: i32) -> ErcLists {
        ErcLists {
            violations: Page { title: self.title(severities), markers: self.shown(severities).map(|marker| marker.node.clone()).collect() },
            errors: self.errors,
            warnings: self.warnings,
            exclusions: self.exclusions,
            ignored_title: self.ignored_title(),
            ignored: self.ignored.clone(),
        }
    }
}

fn ignored_tests(settings: &ErcSettings) -> Vec<(ErcCode, String)> {
    ErcCode::WITH_SEVERITIES
        .iter()
        .copied()
        .filter(|&code| settings.severity(code) == RPT_SEVERITY_IGNORE)
        .map(|code| (code, format!(" \u{2022} {}", code.title())))
        .collect()
}

pub fn erc_lists(netlist: &Netlist, settings: &ErcSettings, markers: &[Marker], severities: i32, units: Units) -> ErcLists {
    ErcMarkers::new(netlist, settings, markers, units).lists(severities)
}
