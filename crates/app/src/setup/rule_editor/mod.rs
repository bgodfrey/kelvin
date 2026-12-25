// Port of KiCad 10.0.8 pcbnew/drc/rule_editor/dialog_drc_rule_editor.cpp and common/dialogs/rule_editor_dialog_base.cpp: the DRC rule editor dialog, its tree buttons, Save, Close, and the rule file written through the engine.

use crate::shell::feedback::Kind;

mod bitmaps;
mod draft;
pub mod scenes;
#[cfg(test)]
mod tests;
mod view;

use std::collections::{BTreeMap, HashSet};

use kelvin_engine::core::{Author, Call, Transaction};
use kelvin_engine::libeval::units::EdaUnits;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::drc::rule_editor::constraint_data::ConstraintData;
use kelvin_engine::pcb::drc::rule_editor::enums::{ConstraintName, Mode};
use kelvin_engine::pcb::drc::rule_editor::rule_loader::DrcRuleLoader;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::drc::rule_editor::dialog_rules::rules_to_save;
use kelvin_engine::pcb::drc::rule_editor::rule_saver::DrcRuleSaver;
use kelvin_engine::pcb::drc::rule_editor::rule_tree::{RuleTree, Target, TreeRow, is_read_only};
use rune::{ImageCache, TextEdit};
use rune_kit::Kit;
use serde_json::json;

pub use draft::{Draft, Fields, RowDraft, switch_time_domain};
pub use view::view;

use crate::shell::State;
use crate::shell::model::Units;
use crate::theme::kit;

pub const TITLE: &str = "Design Rule Editor";
const LABEL: &str = "Edit design rules";

pub enum Prompt {
    Delete(usize),
    Unsaved(Vec<String>),
}

pub enum Matches {
    Count(usize),
    Failed,
}

#[derive(Default)]
pub struct Choices {
    pub nets: Vec<String>,
    pub netclasses: Vec<String>,
    pub areas: Vec<String>,
}

pub struct RuleEditor {
    pub choices: Choices,
    pub tree: RuleTree,
    pub rows: Vec<TreeRow>,
    pub selected: Option<Target>,
    pub drafts: BTreeMap<usize, Draft>,
    pub filter: TextEdit,
    pub fault: Option<String>,
    pub note: Option<String>,
    pub prompt: Option<Prompt>,
    pub help: bool,
    pub menu: Option<String>,
    pub merged: Vec<String>,
    pub matches: Option<Matches>,
    pub file: String,
    pub units: EdaUnits,
    pub kit: Kit,
    pub images: ImageCache,
}

pub fn editor(s: &mut State) -> &mut RuleEditor {
    s.rule_editor.as_mut().expect("the rule editor is open")
}

pub fn draft_mut(s: &mut State) -> &mut Draft {
    let e = editor(s);
    let Some(Target::Rule(id)) = e.selected else { panic!("a rule is selected") };
    e.drafts.get_mut(&id).expect("the selected rule has a draft")
}

pub fn edited(s: &mut State) {
    let e = editor(s);
    e.fault = None;
    e.note = None;
    e.matches = None;
    if let Some(Target::Rule(id)) = e.selected
        && let Some(draft) = e.drafts.get_mut(&id)
    {
        draft.edited = true;
    }
}

fn board(s: &State) -> Option<&Board> {
    s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).map(|(_, board)| &**board)
}

fn board_choices(engine: &kelvin_engine::core::Engine) -> Choices {
    let Some((_, board)) = engine.design().board.as_ref() else { return Choices::default() };
    let project = engine.project.as_ref().map(|project| &project.file);
    let settings = kelvin_engine::pcb::net_settings::NetSettings::load(project, &board.legacy);
    let mut nets: Vec<String> = (1..board.net_count() as i32).map(|code| board.net_name(code).to_owned()).filter(|name| !name.is_empty()).collect();
    nets.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
    let mut netclasses = vec![kelvin_engine::pcb::netclass::DEFAULT.to_owned()];
    netclasses.extend(settings.net_classes.keys().cloned());
    let mut areas: Vec<String> = board.zones.iter().filter(|zone| zone.is_rule_area && !zone.name.is_empty()).map(|zone| zone.name.clone()).collect();
    areas.sort();
    areas.dedup();
    Choices { nets, netclasses, areas }
}

impl RuleEditor {
    pub fn refresh_rows(&mut self) {
        self.rows = self.tree.rows(&self.filter.text);
        self.merged = self.tree.merged_names();
    }

    pub fn draft(&self) -> Option<&Draft> {
        match self.selected {
            Some(Target::Rule(id)) => self.drafts.get(&id),
            _ => None,
        }
    }

    fn unsaved(&self) -> Vec<String> {
        self.tree
            .rules
            .iter()
            .filter(|(id, rule)| rule.data.base.is_new || self.drafts.get(id).is_some_and(|draft| draft.edited))
            .map(|(id, rule)| self.drafts.get(id).map_or_else(|| rule.data.base.rule_name.clone(), |draft| draft.name.text.clone()))
            .collect()
    }
}

pub fn node_title(tree: &RuleTree, panel: ConstraintName) -> &'static str {
    tree.node_of(panel).map_or("", |node| node.name)
}

impl State {
    pub fn open_rule_editor(&mut self) {
        let Some(engine) = &self.engine else {
            self.say(Kind::Refusal { near: None }, TITLE, "Open a project first.");
            return;
        };
        let rules = match engine.query("drc_rules", &json!({})) {
            Ok(rules) => rules,
            Err(error) => {
                self.say(Kind::Refusal { near: None }, TITLE, self.refusal_words(&error));
                return;
            }
        };
        let text = rules["text"].as_str().unwrap_or_default();
        let tree = RuleTree::load(DrcRuleLoader::new().load_with(text, Mode::Kelvin), Mode::Kelvin);
        let units = match self.doc.cursor.units {
            Units::Mm => EdaUnits::Mm,
            Units::Mil => EdaUnits::Mils,
            Units::Inch => EdaUnits::Inch,
        };
        let choices = board_choices(engine);
        let mut editor = RuleEditor {
            choices,
            tree,
            rows: Vec::new(),
            selected: None,
            drafts: BTreeMap::new(),
            filter: TextEdit::new(""),
            fault: None,
            note: None,
            prompt: None,
            help: false,
            menu: None,
            merged: Vec::new(),
            matches: None,
            file: rules["file"].as_str().unwrap_or_default().to_string(),
            units,
            kit: kit(&self.theme.c),
            images: ImageCache::new(self.waker.clone().unwrap_or_else(|| std::sync::Arc::new(|| {}))),
        };
        editor.refresh_rows();
        self.ui.palette_open = false;
        self.rule_editor = Some(Box::new(editor));
    }

    pub fn select_rule_target(&mut self, target: Option<Target>) {
        let Some(board) = board(self).cloned() else { return };
        let e = editor(self);
        e.selected = target;
        e.fault = None;
        e.matches = None;
        e.menu = None;
        if let Some(Target::Rule(id)) = target
            && !e.drafts.contains_key(&id)
            && let Some(rule) = e.tree.rule(id)
        {
            let title = node_title(&e.tree, rule.panel_type);
            let draft = Draft::load(id, rule.panel_type, title, &rule.data, &board, e.units, is_read_only(rule.panel_type));
            e.drafts.insert(id, draft);
        }
    }

    pub fn add_rule(&mut self) {
        let e = editor(self);
        let panel = match e.selected {
            Some(Target::Node(node)) => node.panel,
            Some(Target::Rule(id)) => e.tree.rule(id).map(|rule| rule.panel_type),
            None => None,
        };
        let Some(panel) = panel.filter(|&panel| !is_read_only(panel)) else { return };
        let id = e.tree.add_rule(panel, None);
        e.refresh_rows();
        self.select_rule_target(Some(Target::Rule(id)));
    }

    pub fn duplicate_rule(&mut self) {
        let e = editor(self);
        let Some(Target::Rule(id)) = e.selected else { return };
        if e.tree.rule(id).is_some_and(|rule| is_read_only(rule.panel_type)) {
            return;
        }
        let Some(new_id) = e.tree.duplicate(id) else { return };
        e.refresh_rows();
        self.select_rule_target(Some(Target::Rule(new_id)));
    }

    pub fn remove_rule(&mut self) {
        let e = editor(self);
        let Some(Target::Rule(id)) = e.selected else { return };
        if e.tree.rule(id).is_some_and(|rule| !rule.data.base.is_new) {
            e.prompt = Some(Prompt::Delete(id));
        } else {
            self.delete_rule(id);
        }
    }

    pub fn delete_rule(&mut self, id: usize) {
        let e = editor(self);
        e.prompt = None;
        e.tree.remove(id);
        e.drafts.remove(&id);
        if e.selected == Some(Target::Rule(id)) {
            e.selected = None;
        }
        e.refresh_rows();
        self.write_rules();
    }

    pub fn save_rule(&mut self) {
        let Some(board) = board(self).cloned() else { return };
        let e = editor(self);
        let Some(Target::Rule(id)) = e.selected else { return };
        let (Some(draft), Some(rule)) = (e.drafts.get(&id), e.tree.rule(id)) else { return };
        if draft.read_only {
            return;
        }
        let unique = e.tree.validate_rule_name(id, &draft.name.text);
        if let Some(message) = draft.validate(unique, &rule.data, &board, e.units) {
            e.fault = Some(message);
            return;
        }
        let draft = e.drafts.remove(&id).expect("the draft is there");
        let units = e.units;
        let rule = e.tree.rule_mut(id).expect("the rule is there");
        apply_draft(&draft, &mut rule.data, &board, units);
        let title = draft.title;
        let fresh = Draft::load(id, rule.panel_type, &title, &rule.data, &board, units, false);
        e.drafts.insert(id, fresh);
        e.refresh_rows();
        self.write_rules();
    }

    fn write_rules(&mut self) {
        let text = {
            let Some(board) = board(self) else { return };
            self.rule_editor.as_ref().expect("the rule editor is open").tree.text(Some(board))
        };
        let Some(engine) = self.engine.as_mut() else { return };
        let call = Call { command: "drc_rules.set".into(), args: json!({ "text": text }) };
        match engine.apply(Transaction { label: LABEL.into(), author: Author::Human, calls: vec![call] }) {
            Ok(applied) if applied.diff.is_empty() => {}
            Ok(_) => {
                self.refresh(crate::shell::BoardChange::None);
                let e = editor(self);
                e.note = Some(format!("Rules saved. {} changes when you save the board.", e.file));
            }
            Err(error) => editor(self).fault = Some(error.error.to_string()),
        }
    }

    pub fn show_matches(&mut self) {
        let Some(board) = board(self).cloned() else { return };
        let e = editor(self);
        let Some(Target::Rule(id)) = e.selected else { return };
        let (Some(draft), Some(rule)) = (e.drafts.get(&id), e.tree.rule(id)) else { return };
        let mut node = rule.clone();
        apply_draft(draft, &mut node.data, &board, e.units);
        let rule_text = DrcRuleSaver::new().generate_rules_text(&rules_to_save(&[node]), Some(&board));
        let rule_text_is_empty = rule_text.is_empty();
        let ids = if rule_text_is_empty {
            Some(HashSet::new())
        } else {
            let args = json!({ "index": 0, "text": format!("(version 1)
{rule_text}"), "units": "mm" });
            self.engine.as_ref().and_then(|engine| engine.query("drc_rules.matches", &args).ok()).map(|found| {
                found["items"].as_array().into_iter().flatten().filter_map(|item| item["id"].as_str().and_then(Kiid::parse)).collect::<HashSet<_>>()
            })
        };
        let Some(ids) = ids else {
            editor(self).matches = Some(Matches::Failed);
            return;
        };
        editor(self).matches = Some(Matches::Count(ids.len()));
        if rule_text_is_empty {
            self.focus_on_items(Vec::new());
            return;
        }
        let any = !ids.is_empty();
        self.set_selection(ids.clone());
        if any {
            self.zoom_to_selection(false);
        }
        self.focus_on_items(ids.into_iter().collect());
    }

    pub fn close_rule_editor(&mut self) {
        let e = editor(self);
        if let Some(Target::Rule(id)) = e.selected
            && e.tree.rule(id).is_some_and(|rule| rule.data.base.is_new)
        {
            e.tree.remove(id);
            e.drafts.remove(&id);
            e.selected = None;
            e.refresh_rows();
            return;
        }
        let unsaved = e.unsaved();
        if unsaved.is_empty() {
            self.rule_editor = None;
        } else {
            e.prompt = Some(Prompt::Unsaved(unsaved));
        }
    }

    pub fn answer_unsaved(&mut self, save: bool) {
        if !save {
            self.rule_editor = None;
            return;
        }
        let Some(board) = board(self).cloned() else { return };
        let e = editor(self);
        e.prompt = None;
        let mut tree = e.tree.clone();
        for (id, draft) in e.drafts.iter().filter(|(_, draft)| draft.edited && !draft.read_only) {
            if let Some(rule) = tree.rule_mut(*id) {
                apply_draft(draft, &mut rule.data, &board, e.units);
            }
        }
        let errors = tree.validate_all_rules();
        let failed = tree.rules.iter().find(|(_, rule)| errors.contains_key(&rule.data.base.rule_name)).map(|(id, rule)| (*id, rule.data.base.rule_name.clone()));
        if let Some((id, name)) = failed {
            let message = format!("Cannot save due to validation errors in rule '{name}':\n\n{}", errors[&name]);
            self.select_rule_target(Some(Target::Rule(id)));
            editor(self).fault = Some(message);
            return;
        }
        e.tree = tree;
        self.write_rules();
        if let Some(note) = self.rule_editor.take().and_then(|e| e.note) {
            self.say(Kind::Info, LABEL, note);
        }
    }
}

fn apply_draft(draft: &Draft, data: &mut ConstraintData, board: &Board, units: EdaUnits) {
    draft.apply(data, board, units);
    data.base.is_new = false;
    data.base.was_edited = true;
}
