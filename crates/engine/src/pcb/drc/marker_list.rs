// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_drc.cpp: the lists of the dialog after a run (UpdateData,
// updateDisplayedCounts, the ignored tests list).

use std::collections::{BTreeMap, BTreeSet};

use crate::geom::V2;
use crate::libeval::drc_rule::Severity;
use crate::jobs::{RPT_SEVERITY_ERROR, RPT_SEVERITY_EXCLUSION, RPT_SEVERITY_WARNING};
use crate::rc_tree::{ItemDetail, MarkerNode, Page, TREE_LIMIT, tab_title};

use super::super::design_settings::BoardDesignSettings;
use super::code::DrcCode;
use super::engine::DrcEngine;
use super::report::{MarkerType, Providers, ReportContext, SEVERITY_ERROR, SEVERITY_EXCLUSION, SEVERITY_WARNING, Violation, matching_exclusion};

#[derive(Debug, Clone, PartialEq)]
pub struct DrcLists {
    pub violations: Page,
    pub unconnected: Page,
    pub parity: Page,
    pub errors: usize,
    pub errors_overflowed: bool,
    pub warnings: usize,
    pub warnings_overflowed: bool,
    pub exclusions: usize,
    pub ignored_title: String,
    pub ignored: Vec<(DrcCode, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DrcPage {
    Violations,
    Unconnected,
    Parity,
}

impl DrcPage {
    pub const ALL: [DrcPage; 3] = [DrcPage::Violations, DrcPage::Unconnected, DrcPage::Parity];

    fn template(self) -> &'static str {
        match self {
            DrcPage::Violations => "Violations (%s)",
            DrcPage::Unconnected => "Unconnected Items (%s)",
            DrcPage::Parity => "Schematic Parity (%s)",
        }
    }

    fn of_limit(code: DrcCode) -> DrcPage {
        use DrcCode::*;
        match code {
            UnconnectedItems => DrcPage::Unconnected,
            MissingFootprint | DuplicateFootprint | ExtraFootprint | NetConflict | SchematicParity | FootprintFilters | SchematicFieldsParity => {
                DrcPage::Parity
            }
            _ => DrcPage::Violations,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DrcMarker {
    pub node: MarkerNode,
    pub code: DrcCode,
    pub position: V2,
    pub path: Option<(V2, V2)>,
    pub page: DrcPage,
    pub rule: Option<String>,
    pub layer: String,
    pub details: Vec<ItemDetail>,
    follows_test: bool,
    violation: Violation,
    listed: usize,
}

impl DrcMarker {
    pub fn provider(&self) -> u8 {
        self.violation.provider
    }

    pub fn drawn(&self) -> bool {
        self.page != DrcPage::Unconnected
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DrcMarkers {
    pub markers: Vec<DrcMarker>,
    limits: Vec<(DrcPage, i32)>,
    pub footprint_tests_run: bool,
    pub errors: usize,
    pub errors_overflowed: bool,
    pub warnings: usize,
    pub warnings_overflowed: bool,
    pub exclusions: usize,
    pub ignored: Vec<(DrcCode, String)>,
}

pub fn marker_node(context: &ReportContext, violation: &Violation) -> MarkerNode {
    let design = context.board.design;
    let mut node = MarkerNode::new(
        violation.serialize(),
        violation.severity(design) as i32,
        design.severity(violation.code) as i32,
        violation.error_message(),
    );
    for (slot, &uuid) in violation.items.iter().take(4).enumerate() {
        let text = if slot == 0 && violation.marker_type() == MarkerType::DrawingSheet { "Drawing Sheet".to_string() } else { context.item_text(uuid) };
        node.add_item(uuid, &text);
    }
    node.set_comment(violation.excluded, &violation.comment);
    node
}

impl DrcMarkers {
    pub fn new(context: &ReportContext, engine: &DrcEngine, violations: &[Violation], footprint_tests_run: bool) -> DrcMarkers {
        let design = context.board.design;
        let providers = Providers::new(violations, design, SEVERITY_ERROR | SEVERITY_WARNING | SEVERITY_EXCLUSION);
        let markers = [(DrcPage::Violations, &providers.markers), (DrcPage::Unconnected, &providers.ratsnest), (DrcPage::Parity, &providers.parity)]
            .into_iter()
            .flat_map(|(page, list)| list.iter().map(move |&i| (page, i, &violations[i])))
            .map(|(page, listed, violation)| DrcMarker {
                layer: context.marker_layer_name(violation),
                details: context.json_items(violation),
                violation: violation.clone(),
                listed,
                node: marker_node(context, violation),
                code: violation.code,
                position: violation.position,
                path: violation.path,
                page,
                rule: violation.rule.as_ref().filter(|rule| !rule.implicit).map(|rule| rule.name.clone()),
                follows_test: !matches!(violation.code, DrcCode::GenericWarning | DrcCode::GenericError)
                    && violation.rule.as_ref().is_none_or(|rule| rule.severity == Severity::Undefined),
            })
            .collect::<Vec<_>>();
        let counted = |marker: &&DrcMarker| footprint_tests_run || marker.page != DrcPage::Parity;
        let total = |severity: i32| markers.iter().filter(counted).filter(|marker| marker.node.severity & severity > 0).count();
        let limits: Vec<(DrcPage, i32)> = DrcCode::all()
            .iter().copied()
            .filter(|&code| engine.is_error_limit_exceeded(code))
            .map(|code| (DrcPage::of_limit(code), design.severity(code) as i32))
            .collect();
        DrcMarkers {
            errors: total(RPT_SEVERITY_ERROR),
            errors_overflowed: limits.iter().any(|&(_, severity)| severity == RPT_SEVERITY_ERROR),
            warnings: total(RPT_SEVERITY_WARNING),
            warnings_overflowed: limits.iter().any(|&(_, severity)| severity == RPT_SEVERITY_WARNING),
            exclusions: total(SEVERITY_EXCLUSION),
            markers,
            limits,
            footprint_tests_run,
            ignored: ignored_tests(design),
        }
    }

    pub fn empty() -> DrcMarkers {
        DrcMarkers {
            markers: Vec::new(),
            limits: Vec::new(),
            footprint_tests_run: false,
            errors: 0,
            errors_overflowed: false,
            warnings: 0,
            warnings_overflowed: false,
            exclusions: 0,
            ignored: Vec::new(),
        }
    }

    pub fn inject(&mut self, violation: &Violation, item_texts: &[String]) {
        let severity = if violation.code == DrcCode::GenericWarning { RPT_SEVERITY_WARNING } else { RPT_SEVERITY_ERROR };
        let mut node = MarkerNode::new(violation.serialize(), severity, severity, violation.error_message());
        for (&uuid, text) in violation.items.iter().zip(item_texts).take(4) {
            node.add_item(uuid, text);
        }
        node.set_comment(false, "");
        let listed = self.markers.iter().map(|marker| marker.listed + 1).max().unwrap_or(0);
        self.markers.push(DrcMarker { node, code: violation.code, position: violation.position, path: None, page: DrcPage::Violations, rule: None, layer: String::new(), details: Vec::new(), follows_test: false, violation: violation.clone(), listed });
        self.recount();
    }

    pub fn apply_settings(&mut self, exclusions: &BTreeMap<String, String>, severities: &BTreeMap<DrcCode, Severity>) -> bool {
        let before = self.clone();
        let exclusions: BTreeMap<String, String> = exclusions
            .iter()
            .map(|(key, comment)| (Violation::deserialize(key).map_or_else(|| key.clone(), |violation| violation.serialize()), comment.clone()))
            .collect();
        let mut unconnected: BTreeSet<&String> = exclusions.keys().collect();
        self.markers.retain_mut(|marker| {
            let severity = severities.get(&marker.code).copied().unwrap_or(Severity::Error);
            if marker.follows_test && severity == Severity::Ignore {
                return false;
            }
            marker.node.set_code_severity(severity as i32, marker.follows_test);
            let found = matching_exclusion(&marker.node.key, &exclusions, &mut unconnected);
            marker.violation.excluded = found.is_some();
            marker.violation.comment = found.map_or("", |key| &exclusions[key]).to_owned();
            marker.node.set_excluded(marker.violation.excluded, &marker.violation.comment);
            true
        });
        self.ignored = DrcCode::with_severities()
            .iter().copied()
            .filter(|code| severities.get(code) == Some(&Severity::Ignore))
            .map(|code| (code, format!(" \u{2022} {}", code.title())))
            .collect();
        self.recount();
        *self != before
    }

    fn recount(&mut self) {
        let counted = |marker: &&DrcMarker| self.footprint_tests_run || marker.page != DrcPage::Parity;
        let total = |severity: i32| self.markers.iter().filter(counted).filter(|marker| marker.node.severity & severity > 0).count();
        (self.errors, self.warnings, self.exclusions) = (total(RPT_SEVERITY_ERROR), total(RPT_SEVERITY_WARNING), total(SEVERITY_EXCLUSION));
    }

    pub fn violations(&self) -> Vec<Violation> {
        let mut markers: Vec<&DrcMarker> = self.markers.iter().collect();
        markers.sort_by_key(|marker| marker.listed);
        markers.into_iter().map(|marker| marker.violation.clone()).collect()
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

    pub fn shown(&self, page: DrcPage, severities: i32) -> impl Iterator<Item = &DrcMarker> {
        self.filtered(page, severities).take(TREE_LIMIT)
    }

    fn filtered(&self, page: DrcPage, severities: i32) -> impl Iterator<Item = &DrcMarker> {
        self.markers.iter().filter(move |marker| marker.page == page && marker.node.severity & severities > 0)
    }

    pub fn count(&self, page: DrcPage, severities: i32) -> String {
        if page == DrcPage::Parity && !self.footprint_tests_run {
            return "not run".to_string();
        }
        let overflowed = self.limits.iter().any(|&(limited, severity)| {
            limited == page
                && ((severities & RPT_SEVERITY_WARNING != 0 && severity == RPT_SEVERITY_WARNING)
                    || (severities & RPT_SEVERITY_ERROR != 0 && severity == RPT_SEVERITY_ERROR))
        });
        format!("{}{}", self.filtered(page, severities).count(), if overflowed { "+" } else { "" })
    }

    pub fn title(&self, page: DrcPage, severities: i32) -> String {
        page.template().replace("%s", &self.count(page, severities))
    }

    pub fn ignored_title(&self) -> String {
        tab_title("Ignored Tests (%s)", Some(self.ignored.len()), false)
    }

    pub fn lists(&self, severities: i32) -> DrcLists {
        let page = |page: DrcPage| Page { title: self.title(page, severities), markers: self.shown(page, severities).map(|marker| marker.node.clone()).collect() };
        DrcLists {
            violations: page(DrcPage::Violations),
            unconnected: page(DrcPage::Unconnected),
            parity: page(DrcPage::Parity),
            errors: self.errors,
            errors_overflowed: self.errors_overflowed,
            warnings: self.warnings,
            warnings_overflowed: self.warnings_overflowed,
            exclusions: self.exclusions,
            ignored_title: self.ignored_title(),
            ignored: self.ignored.clone(),
        }
    }
}

pub fn drc_lists(context: &ReportContext, engine: &DrcEngine, violations: &[Violation], severities: i32, footprint_tests_run: bool) -> DrcLists {
    DrcMarkers::new(context, engine, violations, footprint_tests_run).lists(severities)
}

pub fn ignored_tests(design: &BoardDesignSettings) -> Vec<(DrcCode, String)> {
    DrcCode::with_severities().iter().copied().filter(|&code| design.ignore(code)).map(|code| (code, format!(" \u{2022} {}", code.title()))).collect()
}
