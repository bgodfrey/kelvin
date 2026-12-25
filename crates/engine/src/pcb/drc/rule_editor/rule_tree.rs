// Port of KiCad 10.0.8 pcbnew/drc/rule_editor/dialog_drc_rule_editor.cpp (GetDefaultRuleTreeItems, buildRuleTreeNode, DuplicateRule, RemoveRule, collectChildRuleNodes, validateRuleName, validateAllRules, collectModifiedRules, SaveRulesToFile) and common/dialogs/rule_editor_dialog_base.cpp (filterRuleTree): the rule tree of the dialog without the widget.

use std::collections::{BTreeMap, BTreeSet};

use super::constraint_data::{
    AbsoluteLengthTwo, AllowedOrientation, ConstraintData, ConstraintKind, MatchedLengthDiffPair, MinimumTextHeightThickness, PermittedLayers,
    RoutingDiffPair, RoutingWidth, ViaStyle, ViasUnderSmd,
};
use super::dialog_rules::{RuleNode, load_existing_rules, load_rules_kept, rules_to_save};
use super::enums::{ConstraintName, Mode};
use super::rule_loader::LoadedPanelEntry;
use super::rule_saver::DrcRuleSaver;
use super::utils::{create_numeric_constraint_data, get_constraint_code, is_numeric_input_type};
use crate::pcb::board::Board;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeNode {
    pub name: &'static str,
    pub depth: usize,
    pub panel: Option<ConstraintName>,
}

const fn category(name: &'static str, depth: usize) -> TreeNode {
    TreeNode { name, depth, panel: None }
}

const fn constraint(name: &'static str, depth: usize, panel: ConstraintName) -> TreeNode {
    TreeNode { name, depth, panel: Some(panel) }
}

pub const DEFAULT_TREE: [TreeNode; 34] = [
    category("Electrical", 0),
    category("Clearance", 1),
    constraint("Minimum clearance", 2, ConstraintName::MinimumClearance),
    constraint("Copper to edge clearance", 2, ConstraintName::CopperToEdgeClearance),
    constraint("Courtyard clearance", 2, ConstraintName::CourtyardClearance),
    constraint("Physical clearance", 2, ConstraintName::PhysicalClearance),
    constraint("Creepage distance", 2, ConstraintName::CreepageDistance),
    constraint("Minimum connection width", 1, ConstraintName::MinimumConnectionWidth),
    constraint("Copper to hole clearance", 1, ConstraintName::CopperToHoleClearance),
    constraint("Minimum thermal relief spoke count", 1, ConstraintName::MinimumThermalReliefSpokeCount),
    category("Manufacturability", 0),
    constraint("Minimum annular width", 1, ConstraintName::MinimumAnnularWidth),
    category("Hole", 1),
    constraint("Minimum drill size", 2, ConstraintName::MinimumDrillSize),
    constraint("Hole to hole distance", 2, ConstraintName::HoleToHoleDistance),
    constraint("Via style", 2, ConstraintName::ViaStyle),
    constraint("Minimum text height and thickness", 1, ConstraintName::MinimumTextHeightAndThickness),
    constraint("Silk to silk clearance", 1, ConstraintName::SilkToSilkClearance),
    constraint("Silk to soldermask clearance", 1, ConstraintName::SilkToSoldermaskClearance),
    constraint("Minimum soldermask sliver", 1, ConstraintName::MinimumSoldermaskSliver),
    constraint("Soldermask expansion", 1, ConstraintName::SoldermaskExpansion),
    constraint("Solderpaste expansion", 1, ConstraintName::SolderpasteExpansion),
    category("Highspeed design", 0),
    constraint("Routing width", 1, ConstraintName::RoutingWidth),
    constraint("Maximum via count", 1, ConstraintName::MaximumViaCount),
    constraint("Routing diff pair", 1, ConstraintName::RoutingDiffPair),
    constraint("Matched length diff pair", 1, ConstraintName::MatchedLengthDiffPair),
    constraint("Absolute length", 1, ConstraintName::AbsoluteLength),
    category("Footprints", 0),
    constraint("Permitted layers", 1, ConstraintName::PermittedLayers),
    constraint("Allowed orientation", 1, ConstraintName::AllowedOrientation),
    constraint("Vias under SMD", 1, ConstraintName::ViasUnderSmd),
    category("Custom", 0),
    constraint("Custom rule", 1, ConstraintName::CustomRule),
];

pub const READ_ONLY_NODES: [TreeNode; 2] =
    [constraint("Hole size", 2, ConstraintName::HoleSize), constraint("Minimum via diameter", 2, ConstraintName::MinimumViaDiameter)];

#[derive(Debug, Clone, PartialEq)]
pub struct TreeRow {
    pub depth: usize,
    pub label: String,
    pub target: Target,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Node(TreeNode),
    Rule(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupRow {
    pub rule_type: &'static str,
    pub rule_name: String,
    pub comment: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RuleTree {
    pub mode: Mode,
    pub rules: Vec<(usize, RuleNode)>,
    next_id: usize,
}

pub fn is_read_only(panel: ConstraintName) -> bool {
    READ_ONLY_NODES.iter().any(|node| node.panel == Some(panel))
}

fn new_constraint_data(panel: ConstraintName, name: &str) -> ConstraintData {
    let kind = match panel {
        ConstraintName::ViaStyle => ConstraintKind::ViaStyle(ViaStyle::default()),
        ConstraintName::MinimumTextHeightAndThickness => ConstraintKind::MinimumTextHeightThickness(MinimumTextHeightThickness::default()),
        ConstraintName::RoutingDiffPair => ConstraintKind::RoutingDiffPair(RoutingDiffPair::default()),
        ConstraintName::RoutingWidth => ConstraintKind::RoutingWidth(RoutingWidth::default()),
        ConstraintName::PermittedLayers => ConstraintKind::PermittedLayers(PermittedLayers::default()),
        ConstraintName::AllowedOrientation => ConstraintKind::AllowedOrientation(AllowedOrientation::default()),
        ConstraintName::CustomRule => ConstraintKind::CustomRule(String::new()),
        ConstraintName::AbsoluteLength => ConstraintKind::AbsoluteLengthTwo(AbsoluteLengthTwo::default()),
        ConstraintName::MatchedLengthDiffPair => ConstraintKind::MatchedLengthDiffPair(MatchedLengthDiffPair::default()),
        ConstraintName::ViasUnderSmd => ConstraintKind::ViasUnderSmd(ViasUnderSmd::default()),
        panel if is_numeric_input_type(panel) => ConstraintKind::NumericInput(create_numeric_constraint_data(panel)),
        _ => ConstraintKind::BoolInput(false),
    };
    let mut data = ConstraintData::new(name, kind);
    data.base.constraint_code = get_constraint_code(panel).to_string();
    data.base.is_new = true;
    data
}

impl RuleTree {
    pub fn load(entries: Vec<LoadedPanelEntry>, mode: Mode) -> RuleTree {
        let nodes = match mode {
            Mode::KiCad => load_existing_rules(entries),
            Mode::Kelvin => load_rules_kept(entries),
        };
        let next_id = nodes.len();
        RuleTree { mode, rules: nodes.into_iter().enumerate().collect(), next_id }
    }

    pub fn nodes(&self) -> Vec<TreeNode> {
        let mut nodes = DEFAULT_TREE.to_vec();
        let via_style = nodes.iter().position(|node| node.panel == Some(ConstraintName::ViaStyle)).expect("the tree has a via style node");
        let extra: Vec<TreeNode> = READ_ONLY_NODES.into_iter().filter(|node| self.rules.iter().any(|(_, rule)| Some(rule.panel_type) == node.panel)).collect();
        nodes.splice(via_style + 1..via_style + 1, extra);
        nodes
    }

    pub fn rule(&self, id: usize) -> Option<&RuleNode> {
        self.rules.iter().find(|(rule_id, _)| *rule_id == id).map(|(_, rule)| rule)
    }

    pub fn rule_mut(&mut self, id: usize) -> Option<&mut RuleNode> {
        self.rules.iter_mut().find(|(rule_id, _)| *rule_id == id).map(|(_, rule)| rule)
    }

    pub fn node_of(&self, panel: ConstraintName) -> Option<TreeNode> {
        self.nodes().into_iter().find(|node| node.panel == Some(panel))
    }

    fn rules_of(&self, panel: ConstraintName) -> impl Iterator<Item = &(usize, RuleNode)> {
        self.rules.iter().filter(move |(_, rule)| rule.panel_type == panel)
    }

    pub fn rows(&self, filter: &str) -> Vec<TreeRow> {
        let filter = filter.to_lowercase();
        let mut rows = Vec::new();
        for node in self.nodes() {
            rows.push(TreeRow { depth: node.depth, label: node.name.to_string(), target: Target::Node(node) });
            if let Some(panel) = node.panel {
                for (id, rule) in self.rules_of(panel) {
                    rows.push(TreeRow { depth: node.depth + 1, label: rule.data.base.rule_name.clone(), target: Target::Rule(*id) });
                }
            }
        }
        if filter.is_empty() {
            return rows;
        }
        let mut keep = vec![false; rows.len()];
        for index in (0..rows.len()).rev() {
            let below = rows[index + 1..].iter().zip(&keep[index + 1..]).take_while(|(row, _)| row.depth > rows[index].depth).any(|(_, &kept)| kept);
            keep[index] = below || rows[index].label.to_lowercase().contains(&filter);
        }
        rows.into_iter().zip(keep).filter_map(|(row, kept)| kept.then_some(row)).collect()
    }

    pub fn group_rows(&self, node: Option<TreeNode>) -> Vec<GroupRow> {
        let nodes = self.nodes();
        let start = node.and_then(|wanted| nodes.iter().position(|n| *n == wanted));
        let below: Vec<TreeNode> = match start {
            None => nodes,
            Some(start) => {
                let depth = nodes[start].depth;
                std::iter::once(nodes[start]).chain(nodes[start + 1..].iter().copied().take_while(|n| n.depth > depth)).collect()
            }
        };
        below
            .iter()
            .filter_map(|node| node.panel.map(|panel| (node.name, panel)))
            .flat_map(|(name, panel)| {
                self.rules_of(panel).map(move |(_, rule)| GroupRow {
                    rule_type: name,
                    rule_name: rule.data.base.rule_name.clone(),
                    comment: rule.data.base.comment.clone(),
                })
            })
            .collect()
    }

    fn name_exists(&self, name: &str) -> bool {
        DEFAULT_TREE.iter().any(|node| node.name == name) || self.rules.iter().any(|(_, rule)| rule.data.base.rule_name == name)
    }

    pub fn add_rule(&mut self, panel: ConstraintName, base_name: Option<&str>) -> usize {
        let base = base_name.map(str::to_string).or_else(|| self.node_of(panel).map(|node| node.name.to_string())).unwrap_or_default();
        let mut name = format!("{base} 1");
        let mut number = 2;
        while self.name_exists(&name) {
            name = format!("{base} {number}");
            number += 1;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.rules.push((id, RuleNode { panel_type: panel, data: new_constraint_data(panel, &name) }));
        id
    }

    pub fn duplicate(&mut self, id: usize) -> Option<usize> {
        let source = self.rule(id)?.clone();
        let mut base_name = source.data.base.rule_name.as_str();
        if let Some(last_space) = base_name.rfind(' ')
            && super::validators::wx_to_long(&base_name[last_space + 1..]).is_some()
        {
            base_name = &base_name[..last_space];
        }
        let new_id = self.add_rule(source.panel_type, Some(&base_name.to_string()));
        let rule = self.rule_mut(new_id).expect("the rule was just added");
        let (name, is_new) = (rule.data.base.rule_name.clone(), rule.data.base.is_new);
        rule.data = source.data;
        rule.data.base.rule_name = name;
        rule.data.base.is_new = is_new;
        Some(new_id)
    }

    pub fn remove(&mut self, id: usize) {
        self.rules.retain(|(rule_id, _)| *rule_id != id);
    }

    pub fn validate_rule_name(&self, id: usize, name: &str) -> bool {
        !self.rules.iter().any(|(rule_id, rule)| *rule_id != id && rule.data.base.rule_name == name)
    }

    pub fn validate_all_rules(&self) -> BTreeMap<String, String> {
        let mut errors = BTreeMap::new();
        let mut rule_conditions: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
        for (_, rule) in &self.rules {
            let base = &rule.data.base;
            if base.is_new {
                continue;
            }
            let result = rule.data.validate();
            if !result.is_valid {
                errors.insert(base.rule_name.clone(), result.errors.join("\n"));
            }
            rule_conditions.entry((base.rule_name.clone(), base.layer_source.clone())).or_default().insert(base.rule_condition.clone());
        }
        for ((name, _), conditions) in rule_conditions {
            if conditions.len() > 1 {
                errors.insert(
                    name,
                    "Multiple rules with the same name have different conditions. Rules with the same name must have identical \
                     conditions to be merged."
                        .to_string(),
                );
            }
        }
        errors
    }

    pub fn merged_names(&self) -> Vec<String> {
        let mut groups: BTreeMap<(&str, &str, &str, Option<usize>), Vec<&RuleNode>> = BTreeMap::new();
        for (_, rule) in &self.rules {
            let base = &rule.data.base;
            if !base.is_new {
                groups.entry((&base.rule_name, &base.rule_condition, &base.layer_source, base.source_rule)).or_default().push(rule);
            }
        }
        groups
            .into_iter()
            .filter(|(_, rules)| {
                let sources: BTreeSet<&str> = rules.iter().map(|rule| rule.data.base.original_rule_text.as_str()).collect();
                sources.len() > 1 || sources.contains("") && rules.len() > 1
            })
            .map(|((name, _, _, _), _)| name.to_string())
            .collect()
    }

    pub fn text(&self, board: Option<&Board>) -> String {
        let nodes: Vec<RuleNode> = self.rules.iter().map(|(_, rule)| rule.clone()).collect();
        DrcRuleSaver::new().generate_rules_text(&rules_to_save(&nodes), board)
    }
}
