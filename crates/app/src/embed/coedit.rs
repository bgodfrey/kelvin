// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/backplane_embed.cpp (the change and notice
// listeners): what the person and the agents changed, told to the host.

use kelvin_api::embed::Embed;
use kelvin_api::kiapi::backplane::embed::EventType;
use kelvin_engine::core::{CoEdit, Heard};
use serde_json::json;

use crate::shell::State;

pub fn report(s: &mut State, log: &CoEdit, link: &Embed) {
    if let Some(engine) = s.engine.as_mut() {
        engine.join_coedit(log);
    }
    let heard = log.log().take_heard();
    for item in heard {
        let (kind, detail) = match item {
            Heard::Change(change) => {
                let detail = json!({
                    "seq": change.seq, "doc": change.doc, "actor": change.actor, "description": change.description, "created": change.created,
                    "modified": change.modified, "deleted": change.deleted, "rebased": change.rebased, "undo": change.undo,
                });
                (EventType::EtDocumentEdited, detail)
            }
            Heard::Notice(notice) => (EventType::EtAgentNotice, json!({ "kind": notice.kind, "actor": notice.actor, "doc": notice.doc, "details": notice.details })),
        };
        link.post(kind, None, detail.to_string());
    }
}
