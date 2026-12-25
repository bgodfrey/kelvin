// Port of KiCad 10.0.8 pcbnew/zone_manager/dialog_zone_manager.cpp (OnOk: the priorities of the zones of the overview) and pcbnew/zone_settings_bag.cpp (the zones of the overview).

use crate::kiid::Kiid;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_item::BoardItem;
use super::CommandError;

pub(super) const SET_ZONE_PRIORITIES: CommandDef = CommandDef {
    name: "zone.set_priorities",
    effects: &[],
    title: "Set zone priorities",
    description: "Sets the priority of copper zones in one step, as the zone manager of KiCad does when it closes with OK. \
                  Rule areas and teardrop zones are not in its list, so they are refused. A zone with the higher number is filled first \
                  where two zones of different nets overlap. A zone that is not in the object keeps its priority.",
    args: &[ArgDef::new("priorities", ArgKind::Json, "An object from the uuid of a zone to its new priority, a whole number from 0.").required()],
    kicad_actions: &["pcbnew.Control.zonesManager"],
    run: set_zone_priorities,
};

fn set_zone_priorities(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let Some(requested) = args.json("priorities").as_object() else {
        return Err(CommandError::bad_argument("priorities", "Give an object from the uuid of a zone to its priority."));
    };
    let board = commit.design().pcb();
    let mut changes: Vec<(Kiid, u32)> = Vec::new();
    for (id, value) in requested {
        let priority = value.as_u64().and_then(|value| u32::try_from(value).ok()).ok_or_else(|| CommandError::argument("priorities", format!("The priority of {id} is a whole number from 0.")))?;
        let zone = Kiid::parse(id).and_then(|id| board.zones.iter().find(|zone| zone.uuid == id));
        let Some(zone) = zone.filter(|zone| !zone.is_rule_area && zone.teardrop_type == crate::pcb::zone::TeardropType::None) else {
            return Err(CommandError::argument("priorities", format!("{id} is not a copper zone of the board.")));
        };
        changes.push((zone.uuid, priority));
    }
    for (id, priority) in changes {
        commit.modify_changed(DocId::Board, id, |slot| {
            if let Item::Board(BoardItem::Zone(zone)) = slot {
                zone.priority = priority;
            }
        })?;
    }
    Ok(())
}
