// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/api/api_handler_board.cpp (describeItem,
// updateReplacesObject, resolveLiveItem) and api_handler_pcb.cpp (isHeld): an item of an open document as a request sees it.

use kelvin_engine::core::{Kept, actor_for_client};
use kelvin_engine::core::design::{Held, Item};
use kelvin_engine::core::pcb_item::BoardItem;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::footprint::Footprint;
use prost_types::Any;

use crate::board::BoardCtx;
use crate::kiapi::common::types as ct;
use crate::pcb::items::{ItemRef, child_ref, resolve_item};
use crate::sch::backplane::packed_item;
use crate::server::ApiServer;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doc {
    Pcb,
    Sch,
}

impl Doc {
    pub fn of(document: Option<&ct::DocumentSpecifier>) -> Option<Doc> {
        match document?.r#type() {
            ct::DocumentType::DoctypePcb => Some(Doc::Pcb),
            ct::DocumentType::DoctypeSchematic => Some(Doc::Sch),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Doc::Pcb => "pcb",
            Doc::Sch => "sch",
        }
    }
}

pub struct Live {
    pub packed: Any,
    pub parent: Option<Kiid>,
    pub copper: bool,
    pub replaced: bool,
    pub what: String,
}

fn reference(footprint: &Footprint) -> String {
    footprint.reference().to_owned()
}

fn describe(ctx: &BoardCtx, item: ItemRef) -> String {
    let kind = |name: &str, layer: String, net: i32| {
        let net = ctx.pack_net(net).map(|net| net.name).unwrap_or_default();
        format!("{name} on {layer} ({net})")
    };
    match item {
        ItemRef::Footprint(footprint) => reference(footprint),
        ItemRef::Pad(_, footprint) => format!("{} Pad", reference(footprint)),
        ItemRef::Track(track) => {
            use kelvin_engine::pcb::track::BoardTrack;
            let (name, net) = match track {
                BoardTrack::Track(track) => (if track.mid.is_some() { "Track (arc)" } else { "Track" }, track.net),
                BoardTrack::Via(via) => ("Via", via.net),
            };
            kind(name, ctx.board.layer_name(track.layer()), net)
        }
        ItemRef::Zone(zone, None) => kind("Zone", zone.layers.seq().into_iter().next().map(|layer| ctx.board.layer_name(layer)).unwrap_or_default(), zone.net),
        ItemRef::Zone(_, Some(footprint)) => format!("{} Zone", reference(footprint)),
        ItemRef::Field(..) => "Field".to_owned(),
        ItemRef::Drawing(drawing, _) => {
            use kelvin_engine::pcb::item::Drawing;
            match drawing {
                Drawing::Text(_) => "Text",
                Drawing::TextBox(_) => "Text Box",
                Drawing::Dimension(_) => "Dimension",
                Drawing::Table(_) => "Table",
                Drawing::Shape(_) => "Shape",
                _ => "Graphic",
            }
            .to_owned()
        }
        ItemRef::Group(..) => "Group".to_owned(),
        ItemRef::Point(..) => "Point".to_owned(),
        ItemRef::Generator(_) => "Generated item".to_owned(),
        ItemRef::Board => "Board".to_owned(),
    }
}

impl ApiServer {
    pub(super) fn live(&self, doc: Doc, header: Option<&ct::ItemHeader>, id: Kiid) -> Option<Live> {
        self.packed_or(doc, header, id, None)
    }

    pub(super) fn stale(&self, client: &str, doc: Doc, header: Option<&ct::ItemHeader>, id: Kiid, live: &Live) -> Option<(Option<Any>, u64)> {
        let actor = actor_for_client(client);
        if actor.is_empty() {
            return None;
        }
        let ids: Vec<Kiid> = std::iter::once(id).chain(live.parent).collect();
        let (since, at) = {
            let log = self.engine.coedit().log();
            let since = log.last_read(actor, doc.name(), &ids);
            (since, log.person_changed_after(&ids, since)?)
        };
        let mut held = None;
        for id in &ids {
            match self.engine.copy_at(*id, since) {
                Kept::Copy(copy) => held = held.or(Some(copy)),
                Kept::Unchanged => {}
                Kept::Lost => return Some((None, at)),
            }
        }
        let held = held?;
        Some((self.packed_or(doc, header, id, Some(held)).map(|base| base.packed), at))
    }

    pub(super) fn behind_the_person(&self, actor: &str, id: Kiid, doc: Doc) -> bool {
        let parent = self.live(doc, None, id).and_then(|live| live.parent);
        let ids: Vec<Kiid> = std::iter::once(id).chain(parent).collect();
        let log = self.engine.coedit().log();
        log.person_changed_after(&ids, log.last_read(actor, doc.name(), &ids)).is_some()
    }

    fn packed_or(&self, doc: Doc, header: Option<&ct::ItemHeader>, id: Kiid, instead: Option<&Held>) -> Option<Live> {
        if doc == Doc::Sch {
            let old = match instead {
                Some(Held::Item(Item::Sch(item))) => Some(item),
                Some(_) => return None,
                None => None,
            };
            let (packed, what) = packed_item(&self.engine, header, id, old)?;
            return Some(Live { packed, parent: None, copper: false, replaced: false, what });
        }
        let board_uuid = self.board_uuid()?;
        let board = &self.engine.design().board.as_ref()?.1;
        let ctx = BoardCtx::new(board, board_uuid);
        let item = match instead {
            None => resolve_item(board, board_uuid, id)?,
            Some(Held::Footprint(footprint)) if footprint.uuid != id => child_ref(footprint, id)?,
            Some(Held::Footprint(footprint)) => ItemRef::Footprint(footprint),
            Some(Held::Item(Item::Board(item))) => match item {
                BoardItem::Footprint(footprint) if footprint.uuid != id => child_ref(footprint, id)?,
                BoardItem::Footprint(footprint) => ItemRef::Footprint(footprint),
                BoardItem::Drawing(drawing) => ItemRef::Drawing(drawing, None),
                BoardItem::Track(track) => ItemRef::Track(track),
                BoardItem::Zone(zone) => ItemRef::Zone(zone, None),
                BoardItem::Point(point) => ItemRef::Point(point, None),
                BoardItem::Group(group) => ItemRef::Group(group, None),
                BoardItem::Generator(_) => return None,
            },
            Some(Held::Item(Item::Sch(_))) => return None,
        };
        let parent = match item {
            ItemRef::Pad(_, footprint) | ItemRef::Field(_, footprint) => Some(footprint.uuid),
            ItemRef::Drawing(_, footprint) | ItemRef::Zone(_, footprint) | ItemRef::Group(_, footprint) | ItemRef::Point(_, footprint) => footprint.map(|footprint| footprint.uuid),
            _ => None,
        };
        let copper = matches!(item, ItemRef::Track(_) | ItemRef::Pad(..) | ItemRef::Footprint(_) | ItemRef::Zone(..));
        Some(Live { packed: item.pack(&ctx), parent, copper, replaced: matches!(item, ItemRef::Footprint(_) | ItemRef::Group(..)), what: describe(&ctx, item) })
    }
}
