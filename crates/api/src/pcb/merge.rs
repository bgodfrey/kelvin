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
use prost_types::Any;

use super::commit::replaced;
use super::flip::item_ref;
use super::{PcbHandler, board};
use crate::board::{BoardCtx, Nets, changes_side, update_footprint};
use crate::enums::layer_from_proto;
use crate::editor::{MergedItem, Versions};
use crate::kiapi::board::types as bt;
use crate::kiapi::common::ApiResponseStatus;
use crate::proto_merge::{Merged, item_id, three_way};
use crate::utils::{UnpackError, unpack_angle, unpack_any, unpack_vector2};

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

pub(super) fn update_in_place(stored: &Footprint, msg: &bt::FootprintInstance, board: &Board, nets: &mut Nets) -> Result<Option<Footprint>, UnpackError> {
    if !changes_side(stored, msg) {
        return update_footprint(stored, msg, board, nets);
    }
    let (pos, orient, _) = frame(stored);
    let pos = msg.position.as_ref().map_or(Ok(pos), |pos| unpack_vector2(Some(pos), "position"))?;
    let orient = msg.orientation.as_ref().map_or(orient, |angle| unpack_angle(Some(angle)));
    let item = placed(stored.clone(), (pos, orient, layer_from_proto(msg.layer)), &FlipContext::new(board));
    let BoardItem::Footprint(there) = item else { return Ok(None) };
    update_footprint(&there, msg, board, nets)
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

    fn aligned(&mut self, [base, live, agent]: [Footprint; 3], context: &FlipContext) -> [BoardItem; 3] {
        let [old, now, theirs] = [&base, &live, &agent].map(frame);
        let pos = self.part("position", [old.0, now.0, theirs.0]);
        let orient = self.part("orientation", [old.1, now.1, theirs.1]);
        let layer = self.part("layer", [old.2, now.2, theirs.2]);
        [base, live, agent].map(|footprint| placed(footprint, (pos, orient, layer), context))
    }

    fn with(mut self, merged: Merged) -> Merged {
        self.from_agent.extend(merged.from_agent);
        if self.agent_wins { &mut self.from_agent } else { &mut self.kept_from_person }.extend(merged.kept_from_person);
        if self.agent_wins {
            self.from_agent.append(&mut self.kept_from_person);
        }
        Merged { item: merged.item, from_agent: self.from_agent, kept_from_person: self.kept_from_person }
    }
}

impl PcbHandler {
    pub(crate) fn merged_part(&self, engine: &Engine, [base, live, agent]: [&Any; 3], agent_wins: bool) -> Option<Merged> {
        let (_, board) = board(engine).ok()?;
        let id = item_id(live)?;
        let now = board.footprints.iter().find(|footprint| footprint.uuid == id)?;
        let mut named = board.clone();
        let mut nets = board.nets.clone();
        let mut part = |stored: &Footprint, version: &Any| update_in_place(stored, &unpack_any(version)?, board, &mut Nets(&mut nets)).ok().flatten();
        let old = part(now, base)?;
        let mine = part(&old, agent)?;
        named.nets = nets;
        if frame(&old) == frame(now) || frame(&old) == frame(&mine) {
            return None;
        }
        let mut placing = Placing { agent_wins, from_agent: Vec::new(), kept_from_person: Vec::new() };
        let ctx = BoardCtx::new(&named, self.board_uuid);
        let sides = placing.aligned([old, Footprint::clone(now), mine], &FlipContext::new(&named)).map(|item| item_ref(&item).pack(&ctx));
        let merged = three_way(&sides[0], &sides[1], &sides[2], agent_wins)?;
        Some(placing.with(merged))
    }

    pub(crate) fn follow_the_person(&mut self, engine: &Engine, connection: u64, client: &str) {
        self.commits.follow_nets(engine);
        let _ = self.merge_with_live(engine, connection, client);
    }

    pub(super) fn merge_with_live(&mut self, engine: &Engine, connection: u64, client: &str) -> Result<(), ApiResponseStatus> {
        let mut merged = Vec::new();
        let done = self.merge_each(engine, connection, client, &mut merged);
        self.commits.note_merged(merged);
        done
    }

    fn merge_each(&mut self, engine: &Engine, connection: u64, client: &str, merged: &mut Vec<MergedItem>) -> Result<(), ApiResponseStatus> {
        let (_, board) = board(engine)?;
        let design = engine.design();
        let last = engine.coedit().log().last();
        let pending = self.commits.current(connection, client);
        merged.extend(pending.drop_deleted(engine).into_iter().map(|id| MergedItem { id, versions: None }));
        let mut named: Option<Board> = None;
        for id in pending.bases.keys().copied().collect::<Vec<_>>() {
            let Some(slot) = design.locate(DocId::Board, id) else { continue };
            let Item::Board(live) = design.get(DocId::Board, slot) else { continue };
            let Some((since, base)) = pending.bases.get(&id).filter(|(_, base)| *base != live).cloned() else { continue };
            let Some(staged) = pending.staged(id).filter(|staged| *staged != live) else {
                pending.bases.insert(id, (last, live));
                continue;
            };
            let named = named.get_or_insert_with(|| {
                let mut named = board.clone();
                named.nets.clone_from(pending.nets.as_ref().unwrap_or(&board.nets));
                named
            });
            let ctx = BoardCtx::new(named, self.board_uuid);
            let agent_wins = engine.coedit().log().person_changed_after(&[id], since).is_none();
            let mut placing = Placing { agent_wins, from_agent: Vec::new(), kept_from_person: Vec::new() };
            let [base_version, agent_version] = [&base, &staged].map(|item| item_ref(item).pack(&ctx));
            let new_base = live.clone();
            let sides = match (base, live, staged) {
                (BoardItem::Footprint(base), BoardItem::Footprint(live), BoardItem::Footprint(staged)) => placing.aligned([base, live, staged], &FlipContext::new(named)),
                (base, live, staged) => [base, live, staged],
            };
            let [old, now, agent] = [&sides[0], &sides[1], &sides[2]].map(|item| item_ref(item).pack(&ctx));
            let result = three_way(&old, &now, &agent, agent_wins).unwrap_or_else(|| match agent_wins {
                true => Merged { item: agent, ..Merged::default() },
                false => Merged { item: now, from_agent: Vec::new(), kept_from_person: vec!["item".to_owned()] },
            });
            let mut nets = named.nets.clone();
            pending.restage(replaced(named, self.board_uuid, &sides[1], &result.item, &mut nets)?);
            pending.bases.insert(id, (last, new_base));
            let Merged { from_agent, kept_from_person, .. } = placing.with(result);
            merged.push(MergedItem { id, versions: Some(Versions { sheet: None, base: base_version, agent: agent_version, from_agent, kept_from_person }) });
        }
        pending.followed = last;
        Ok(())
    }
}
