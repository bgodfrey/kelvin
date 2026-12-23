use kelvin_engine::core::Call;
use kelvin_engine::core::footprint_defaults;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::field::FieldId;
use kelvin_engine::sch::lib_symbol::PowerKind;
use kelvin_engine::sch::screen::SchItem;
use serde_json::json;

use super::State;
use super::feedback::Kind;
use super::keymap::Action;

pub(super) const TITLE: &str = "Use it for new parts?";

pub(crate) fn offer_for_symbol(s: &mut State, id: Kiid, footprint: &str) {
    let Some(engine) = s.engine.as_ref() else { return };
    let design = engine.design();
    let Ok((doc @ kelvin_engine::core::DocId::Screen(_), slot)) = design.find_one(id) else { return };
    let screen = design.screen(doc);
    let SchItem::Symbol(symbol) = &screen.items[slot.index] else { return };
    let Some(lib) = screen.lib_symbols.get(&symbol.sch_symbol_library_name()) else { return };
    if plain(lib) {
        let lib_id = symbol.lib_id.format();
        offer_pair(s, lib_id, footprint.to_owned());
    }
}

fn plain(lib: &kelvin_engine::sch::LibSymbol) -> bool {
    lib.power == PowerKind::Normal && lib.field(FieldId::Footprint).is_none_or(|field| field.text.text.is_empty())
}

pub(crate) fn offer_batch(s: &mut State, pairs: Vec<(String, String)>) {
    let mut seen = std::collections::HashMap::new();
    for (lib_id, footprint) in &pairs {
        if !footprint.is_empty() {
            let choice = seen.entry(lib_id.clone()).or_insert(Some(footprint.clone()));
            if choice.as_ref() != Some(footprint) {
                *choice = None;
            }
        }
    }
    let mut queued = 0;
    for (lib_id, _) in pairs {
        let Some(Some(footprint)) = seen.remove(&lib_id) else { continue };
        let Some(engine) = s.engine.as_ref() else { break };
        let Some(schematic) = &engine.design().schematic else { break };
        if schematic.screens.iter().any(|sheet| sheet.screen.lib_symbols.get(&lib_id).is_some_and(plain))
            && offer_pair(s, lib_id, footprint)
        {
            queued += 1;
            if queued == 3 {
                break;
            }
        }
    }
}

fn offer_pair(s: &mut State, lib_id: String, footprint: String) -> bool {
    let Some(project) = s.engine.as_ref().and_then(|engine| engine.project.as_ref()) else { return false };
    if !kelvin_engine::sch::cvpcb::LibId::parse(&footprint, false).is_ok_and(|id| id.is_valid())
        || footprint_defaults::lookup(&project.file, &lib_id).is_some()
        || !s.ui.feedback.footprint_offered.insert(lib_id.clone())
    {
        return false;
    }
    if s.ui.feedback.footprint_project.as_ref() != Some(&project.path) {
        s.ui.feedback.footprint_project = Some(project.path.clone());
        s.ui.feedback.footprint_offers.clear();
        s.ui.toasts.retain(|toast| toast.title != TITLE);
    }
    s.ui.feedback.footprint_offers.push((lib_id, footprint));
    show_next(s);
    true
}

pub(super) fn show_next(s: &mut State) -> bool {
    if s.away.is_some() || s.ui.feedback.footprint_project.is_none() {
        return false;
    }
    let open = s.engine.as_ref().and_then(|engine| engine.project.as_ref());
    if open.map(|project| &project.path) != s.ui.feedback.footprint_project.as_ref() {
        s.ui.toasts.retain(|toast| toast.title != TITLE);
        s.ui.feedback.footprint_offers.clear();
    }
    if s.ui.toasts.iter().any(|toast| toast.title == TITLE) {
        return false;
    }
    if s.ui.feedback.footprint_offers.is_empty() {
        s.ui.feedback.footprint_offer = None;
        s.ui.feedback.footprint_project = None;
        return false;
    }
    let (lib_id, footprint) = s.ui.feedback.footprint_offers.remove(0);
    let name = footprint.split_once(':').map_or(footprint.as_str(), |(_, name)| name);
    s.say_with_action(TITLE, format!("New {lib_id} parts will start with {name}."), ("Use it", Action::UseFootprintDefault));
    s.ui.feedback.footprint_offer = Some((lib_id, footprint));
    true
}

pub(crate) fn scene(s: &mut State) {
    s.set_view(super::View::Schematic);
    let Some(document) = super::palette::form::sheet_of(s).0 else { return };
    let call = Call { command: "symbol.place".into(), args: json!({ "document": document, "lib_id": "Device:R", "at": [50_800_000, 50_800_000], "annotate": true }) };
    s.engine_call(call);
    let Some(&id) = s.last_added.first() else { return };
    let footprint = "Resistor_SMD:R_0402_1005Metric";
    if let Err(error) = s.write_field("Footprint", &[id], footprint) {
        s.say(Kind::Refusal { near: None }, "Footprint not set", error);
    }
}

pub(crate) fn use_default(s: &mut State) {
    let Some((lib_id, footprint)) = s.ui.feedback.footprint_offer.take() else {
        s.say(Kind::Info, "No footprint offer", "Assign a footprint to a placed part first. Kelvin then offers to start new parts of that kind with it.");
        return;
    };
    let Some(project) = s.engine.as_ref().and_then(|engine| engine.project.as_ref()) else { return };
    if Some(&project.path) != s.ui.feedback.footprint_project.as_ref() {
        return;
    }
    let mut merged = footprint_defaults::defaults(&project.file);
    if merged.contains_key(&lib_id) {
        return;
    }
    merged.insert(lib_id.clone(), footprint.clone());
    s.ui.toasts.retain(|toast| toast.title != TITLE);
    s.engine_send_checked(
        vec![Call { command: "symbol.set_footprint_defaults".into(), args: json!({ "defaults": merged }) }],
        move |s| {
            s.say(Kind::Info, "Footprint default set", format!("New {lib_id} parts will start with {footprint}."));
            show_next(s);
        },
        |s, error| {
            s.say(Kind::Refusal { near: None }, "Not done", error);
            show_next(s);
        },
    );
}
