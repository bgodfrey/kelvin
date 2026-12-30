use serde_json::Value;

use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_item::BoardItem;
use crate::pcb::item::Drawing;
use super::CommandError;

pub const ADD_TYPED: &str = "item.add_typed";
pub const REPLACE_TYPED: &str = "item.replace_typed";
pub const APPLY_SCHEMATIC: &str = "schematic.apply_typed";
pub const SET_PLAN: &str = "board.set_plan";
pub const SET_DESIGN_RULES: &str = "board.set_design_rules";
pub const SET_NET_CLASS_ASSIGNMENTS: &str = "net_classes.set_assignments";

#[derive(Debug, Clone, Default)]
pub struct Typed {
    pub nets: Option<Vec<String>>,
    pub items: Vec<BoardItem>,
    pub schematic: Vec<super::sch_typed::SchEdit>,
    pub plan: Option<std::sync::Arc<crate::pcb::plan::BoardPlan>>,
    pub design_rules: Option<std::sync::Arc<(Value, crate::pcb::setup::DesignSettings)>>,
}

fn staged_item(commit: &mut Commit, args: &Value) -> Result<BoardItem, CommandError> {
    let index = args.get("index").and_then(Value::as_u64).ok_or_else(|| CommandError::bad_argument("index", "the index of a staged item"))?;
    let typed = commit.typed().ok_or_else(|| CommandError::Refused("the call names a staged item and the transaction has none".to_string()))?;
    let item = typed
        .items
        .get(index as usize)
        .cloned()
        .ok_or_else(|| CommandError::argument("index", format!("no staged item {index}")))?;
    if let Some(nets) = typed.nets.clone() {
        commit.set_nets(nets);
    }
    Ok(item)
}

fn add_typed(commit: &mut Commit, args: &Value) -> Result<(), CommandError> {
    let item = staged_item(commit, args)?;
    if let BoardItem::Group(group) = &item {
        for &id in &group.members {
            if commit.design().locate(DocId::Board, id).is_none() {
                return Err(CommandError::UnknownItem(id));
            }
            super::pcb_group::leave_group(commit, id)?;
        }
    }
    commit.add(DocId::Board, Item::Board(item))
}

fn replace_typed(commit: &mut Commit, args: &Value) -> Result<(), CommandError> {
    let mut item = Item::Board(staged_item(commit, args)?);
    let id = item.uuid();
    let doc = DocId::Board;
    let slot = commit.design().locate(doc, id).ok_or(CommandError::UnknownItem(id))?;
    let current = commit.design().get(doc, slot);
    let both_shapes = matches!((&item, &current), (&Item::Board(BoardItem::Drawing(Drawing::Shape(_))), &Item::Board(BoardItem::Drawing(Drawing::Shape(_)))));
    if item.kind() != current.kind() && !both_shapes {
        return Err(CommandError::argument("index", format!("the item is a {}, and {id} is a {}", item.kind(), current.kind())));
    }
    if let (Some(new), Some(old)) = (item.members_mut(), current.members()) {
        new.clone_from(old);
    }
    commit.modify(doc, id, |slot| *slot = item)
}

fn set_net_class_assignments(commit: &mut Commit, args: &Value) -> Result<(), CommandError> {
    let nets = args["nets"].as_object().filter(|nets| !nets.is_empty()).map_or(Value::Null, |nets| Value::Object(nets.clone()));
    commit.edit_project(|file| {
        file.set("net_settings.netclass_patterns", args["patterns"].clone());
        file.set("net_settings.netclass_assignments", nets);
        Ok(())
    })
}

fn set_plan(commit: &mut Commit) -> Result<(), CommandError> {
    if commit.design().board.is_none() {
        return Err(CommandError::Refused("the design has no board".to_string()));
    }
    let plan = commit.typed().and_then(|typed| typed.plan.clone()).ok_or_else(|| CommandError::Refused("the transaction has no staged plan".to_string()))?;
    commit.set_board_plan(plan);
    Ok(())
}

fn set_design_rules(commit: &mut Commit) -> Result<(), CommandError> {
    let rules = commit.typed().and_then(|typed| typed.design_rules.clone()).ok_or_else(|| CommandError::Refused("the transaction has no staged design rules".to_string()))?;
    commit.edit_board_settings(|settings| {
        settings.design = rules.1.clone();
        Ok(())
    })?;
    commit.edit_project(|file| {
        file.set("board.design_settings", rules.0.clone());
        Ok(())
    })
}

pub(super) fn run(commit: &mut Commit, command: &str, args: &Value) -> Option<Result<(), CommandError>> {
    match command {
        ADD_TYPED => Some(add_typed(commit, args)),
        REPLACE_TYPED => Some(replace_typed(commit, args)),
        APPLY_SCHEMATIC => Some(super::sch_typed::apply_schematic(commit)),
        SET_PLAN if crate::backplane::compatible() => Some(set_plan(commit)),
        SET_DESIGN_RULES if crate::backplane::compatible() => Some(set_design_rules(commit)),
        SET_NET_CLASS_ASSIGNMENTS if crate::backplane::compatible() => Some(set_net_class_assignments(commit, args)),
        _ => None,
    }
}
