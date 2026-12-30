// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/api/api_handler_editor.cpp (rebaseStale) for an open commit:
// there the commit changes the live items, here its copies are merged with them when it ends.

use kelvin_engine::core::Engine;
use kelvin_engine::core::design::{DocId, Item};
use kelvin_engine::core::pcb_item::{BoardItem, move_item};
use kelvin_engine::core::pcb_transform::{FlipContext, flip_item, set_footprint_orientation};
use kelvin_engine::geom::V2;
use kelvin_engine::geom::shape::FlipDirection;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::layer::PcbLayerId;
use kelvin_engine::pcb::trigo::EdaAngle;

use super::commit::replaced;
use super::flip::item_ref;
use super::{PcbHandler, board};
use crate::board::BoardCtx;
use crate::editor::{MergedItem, Versions};
use crate::kiapi::common::ApiResponseStatus;
use crate::proto_merge::three_way;

type Frame = (V2, EdaAngle, PcbLayerId);

fn frame(footprint: &Footprint) -> Frame {
    (footprint.pos, footprint.orient, footprint.layer)
}

fn placed(footprint: Footprint, (pos, orient, layer): Frame, context: &FlipContext) -> BoardItem {
    let (from, centre) = (footprint.layer, footprint.pos);
    let mut item = BoardItem::Footprint(footprint);
    if from != layer {
        flip_item(&mut item, centre, FlipDirection::LeftRight, context);
    }
    if let BoardItem::Footprint(footprint) = &mut item
        && footprint.orient != orient
    {
        set_footprint_orientation(footprint, orient, context.max_error);
    }
    move_item(&mut item, pos - centre);
    item
}

struct Placing {
    agent_wins: bool,
    from_agent: Vec<String>,
    kept_from_person: Vec<String>,
}

impl Placing {
    fn part<T: PartialEq>(&mut self, name: &str, [base, live, agent]: [T; 3]) -> T {
        if agent == base || agent == live {
            return live;
        }
        let conflict = live != base;
        if conflict { &mut self.kept_from_person } else { &mut self.from_agent }.push(name.to_owned());
        if conflict && !self.agent_wins { live } else { agent }
    }
}

impl PcbHandler {
    pub(super) fn merge_with_live(&mut self, engine: &Engine, connection: u64, client: &str) -> Result<Vec<MergedItem>, ApiResponseStatus> {
        let (_, board) = board(engine)?;
        let design = engine.design();
        let pending = self.commits.current(connection, client);
        let mut merged: Vec<MergedItem> = pending.drop_deleted(engine).into_iter().map(|id| MergedItem { id, versions: None }).collect();
        let mut named: Option<Board> = None;
        for id in pending.bases.keys().copied().collect::<Vec<_>>() {
            let Some(slot) = design.locate(DocId::Board, id) else { continue };
            let Item::Board(live) = design.get(DocId::Board, slot) else { continue };
            let Some((since, base)) = pending.bases.get(&id).filter(|(_, base)| *base != live).cloned() else { continue };
            pending.bases.insert(id, (engine.coedit().log().last(), live.clone()));
            let Some(staged) = pending.staged(id).filter(|staged| *staged != live) else { continue };
            let named = named.get_or_insert_with(|| {
                let mut named = board.clone();
                named.nets.clone_from(pending.nets.as_ref().unwrap_or(&board.nets));
                named
            });
            let ctx = BoardCtx::new(named, self.board_uuid);
            let agent_wins = engine.coedit().log().person_changed_after(&[id], since).is_none();
            let mut placing = Placing { agent_wins, from_agent: Vec::new(), kept_from_person: Vec::new() };
            let versions = [&base, &staged].map(|item| item_ref(item).pack(&ctx));
            let sides = match (base, live, staged) {
                (BoardItem::Footprint(base), BoardItem::Footprint(live), BoardItem::Footprint(staged)) => {
                    let [old, now, agent] = [&base, &live, &staged].map(frame);
                    let pos = placing.part("position", [old.0, now.0, agent.0]);
                    let orient = placing.part("orientation", [old.1, now.1, agent.1]);
                    let layer = placing.part("layer", [old.2, now.2, agent.2]);
                    let context = FlipContext::new(named);
                    [base, live, staged].map(|footprint| placed(footprint, (pos, orient, layer), &context))
                }
                (base, live, staged) => [base, live, staged],
            };
            let [old, now, agent] = [&sides[0], &sides[1], &sides[2]].map(|item| item_ref(item).pack(&ctx));
            let Some(result) = three_way(&old, &now, &agent, agent_wins) else { continue };
            let mut nets = named.nets.clone();
            pending.restage(replaced(named, self.board_uuid, &sides[1], &result.item, &mut nets)?);
            let Placing { mut from_agent, mut kept_from_person, .. } = placing;
            from_agent.extend(result.from_agent);
            if agent_wins { &mut from_agent } else { &mut kept_from_person }.extend(result.kept_from_person);
            if agent_wins {
                from_agent.append(&mut kept_from_person);
            }
            let [base, agent] = versions;
            merged.push(MergedItem { id, versions: Some(Versions { base, agent, from_agent, kept_from_person }) });
        }
        Ok(merged)
    }
}
