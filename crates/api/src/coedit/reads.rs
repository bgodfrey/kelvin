// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/api/api_server.cpp (NoteRead), for each item that an answer shows.

use kelvin_engine::core::actor_for_client;
use kelvin_engine::kiid::Kiid;
use prost_types::Any;

use super::live::Doc;
use crate::kiapi::board::commands as bc;
use crate::kiapi::common::ApiResponse;
use crate::kiapi::common::commands as cmd;
use crate::proto_merge::item_id;
use crate::server::ApiServer;
use crate::utils::unpack_any;

fn done(status: Option<&cmd::ItemStatus>) -> bool {
    status.is_some_and(|status| status.code() == cmd::ItemStatusCode::IscOk)
}

type Shown = (Kiid, bool);

fn seen(item: &Any) -> Option<Shown> {
    Some((item_id(item)?, item.type_url.contains("kiapi.schematic.")))
}

fn items<'a, T: 'a>(results: &'a [T], part: impl Fn(&'a T) -> (Option<&'a cmd::ItemStatus>, Option<&'a Any>)) -> Vec<Shown> {
    results.iter().map(part).filter(|(status, _)| done(*status)).filter_map(|(_, item)| seen(item?)).collect()
}

fn only_read(answer: &Any) -> bool {
    ["GetItemsResponse", "SelectionResponse", "SavedSelectionResponse"].iter().any(|name| answer.type_url.ends_with(&format!(".{name}")))
}

fn shown(answer: &Any) -> Option<Vec<Shown>> {
    Some(match answer.type_url.rsplit('/').next()? {
        "kiapi.common.commands.GetItemsResponse" => unpack_any::<cmd::GetItemsResponse>(answer)?.items.iter().filter_map(seen).collect(),
        "kiapi.common.commands.SelectionResponse" => unpack_any::<cmd::SelectionResponse>(answer)?.items.iter().filter_map(seen).collect(),
        "kiapi.common.commands.SavedSelectionResponse" => unpack_any::<cmd::SavedSelectionResponse>(answer)?.ids.iter().filter_map(|id| Some((Kiid::parse(&id.value)?, false))).collect(),
        "kiapi.common.commands.PlaceFromLibraryResponse" => unpack_any::<cmd::PlaceFromLibraryResponse>(answer)?.item.iter().filter_map(seen).collect(),
        "kiapi.common.commands.CreateItemsResponse" => items(&unpack_any::<cmd::CreateItemsResponse>(answer)?.created_items, |made| (made.status.as_ref(), made.item.as_ref())),
        "kiapi.common.commands.UpdateItemsResponse" => items(&unpack_any::<cmd::UpdateItemsResponse>(answer)?.updated_items, |made| (made.status.as_ref(), made.item.as_ref())),
        "kiapi.board.commands.FlipItemsResponse" => items(&unpack_any::<bc::FlipItemsResponse>(answer)?.flipped_items, |made| (made.status.as_ref(), made.item.as_ref())),
        "kiapi.board.commands.KelvinMoveItemsResponse" => items(&unpack_any::<bc::KelvinMoveItemsResponse>(answer)?.moved_items, |made| (made.status.as_ref(), made.item.as_ref())),
        _ => return None,
    })
}

impl ApiServer {
    pub(crate) fn note_read(&mut self, connection: u64, client: &str, response: &ApiResponse) {
        let actor = actor_for_client(client);
        let Some(answer) = response.message.as_ref().filter(|_| !actor.is_empty()) else { return };
        let last = self.engine.coedit().log().last();
        let of_schematic = self.sch.as_ref().and_then(|sch| sch.commits.draft(connection, client)).map_or(last, |draft| draft.since());
        if let Some(saved) = unpack_any::<cmd::SavedDocumentResponse>(answer) {
            if let Some(doc) = Doc::of(saved.document.as_ref()) {
                self.engine.coedit().log().note_read_document(actor, doc.name(), if doc == Doc::Sch { of_schematic } else { last });
                self.forget_sent(client, None);
            }
        } else if let Some(mut items) = shown(answer) {
            if only_read(answer) {
                self.forget_sent(client, Some(&items.iter().map(|(id, _)| *id).collect()));
            } else {
                items.retain(|(id, drafted)| !self.behind_the_person(actor, *id, if *drafted { Doc::Sch } else { Doc::Pcb }));
            }
            self.engine.coedit().log().note_read(actor, items.into_iter().map(|(id, drafted)| (id, if drafted { of_schematic } else { self.pcb.as_ref().and_then(|pcb| pcb.commits.as_old_as(connection, client, id)).unwrap_or(last) })));
        }
    }
}
