use serde_json::json;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::bounding_box::{DrawingSettings, symbol_body_bbox};
use crate::sch::common::LibId;
use crate::sch::connectivity::design::Design as Resolver;
use crate::sch::connectivity::items::ItemType;
use crate::sch::lib_symbol::PinType;
use crate::sch::screen::SchItem;
use crate::sch::symbol::Symbol;
use crate::sch::wires;

use super::args::{ArgDef, ArgKind, Args, schematic_document_arg};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::DocId;
use super::sch_create::{DOCUMENT, SYMBOL_PLACE, cached_lib_symbol, new_symbol, orientation, point_iu};
use super::sch_connection::recalculate;
use super::sch_edit::ITEM_AUTOPLACE_FIELDS;
use super::{CommandError, Effect};

pub(super) const ADD_POWER_FLAG: CommandDef = CommandDef {
    name: "symbol.add_power_flag",
    effects: &[Effect::ContactsLibraryServer],
    title: "Add PWR_FLAG",
    description: "Places a PWR_FLAG (power:PWR_FLAG) on the symbol pin whose connection point is `at`, in one undo step. \
                  The flag takes the first of the angles 0, 90, 180, 270 whose bounding box does not cover the symbol \
                  that owns the pin; when every angle covers it, the flag takes 0. The pin landing on the pin is the \
                  connection; no wire is added. Refused when no pin lies at `at`, when the power library is not in \
                  the symbol library table, or when the pin's net already has a PWR_FLAG or an output power pin. \
                  The reply is {net, flag_id, angle, document}.",
    args: &[
        DOCUMENT,
        ArgDef::new("at", ArgKind::Point, "The pin connection point in nanometres, a multiple of 100.").required(),
    ],
    kicad_actions: &[],
    run: add_power_flag,
};

const ANGLES: [i64; 4] = [0, 90, 180, 270];

fn max_error() -> i32 {
    DrawingSettings::default().max_error
}

fn add_power_flag(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let (doc, _) = schematic_document_arg(commit.design(), args)?;
    let at = point_iu("at", args.point("at"))?;
    commit
        .design()
        .library_manager.row(crate::library::LibraryKind::Symbol, "power")
        .map_err(|_| CommandError::Refused("the power library is not in the symbol library table; add it in Preferences > Manage Symbol Libraries".to_string()))?;
    let flag_id = LibId::parse("power:PWR_FLAG").expect("a library:symbol name");
    let flag_lib = cached_lib_symbol(commit, &flag_id)?;
    let screen = commit.design().screen(doc);
    let host = screen.items.iter().find_map(|item| match item {
        SchItem::Symbol(symbol) if wires::symbol_pins(symbol, screen.lib_symbols.get(&symbol.sch_symbol_library_name())).iter().any(|pin| pin.position == at) => Some(symbol),
        _ => None,
    });
    let Some(host) = host else {
        return Err(CommandError::Refused("no pin at that point".to_string()));
    };
    let (net, driven) = net_of(doc, commit, at);
    if driven {
        let words = if net.is_empty() {
            "the net at that pin already has a PWR_FLAG or an output power pin".to_string()
        } else {
            format!("net {net} already has a PWR_FLAG or an output power pin")
        };
        return Err(CommandError::Refused(words));
    }
    let angle = free_angle(host, &flag_lib, &flag_id, at, screen);
    let id = Kiid::random();
    let document = commit.design().name(doc);
    let placed = json!({
        "document": document,
        "lib_id": "power:PWR_FLAG",
        "at": [i64::from(at.x) * 100, i64::from(at.y) * 100],
        "angle": angle,
        "id": id.to_string(),
        "autoplace": false,
    });
    (SYMBOL_PLACE.run)(commit, &Args::parse(SYMBOL_PLACE.args, &placed)?)?;
    let fields = json!({ "ids": [id.to_string()] });
    (ITEM_AUTOPLACE_FIELDS.run)(commit, &Args::parse(ITEM_AUTOPLACE_FIELDS.args, &fields)?)?;
    commit.output(json!({ "net": net, "flag_id": id.to_string(), "angle": angle, "document": document }));
    Ok(())
}

fn net_of(doc: DocId, commit: &Commit, at: V2) -> (String, bool) {
    let design = commit.design();
    let DocId::Screen(screen_index) = doc else { return (String::new(), false) };
    let resolver = Resolver::new(design.schematic(), Vec::new(), design.text_vars.clone());
    let graph = recalculate(design, &resolver);
    let mut net = String::new();
    for ((name, _), subgraphs) in graph.net_map.iter() {
        let mut pins = subgraphs.iter().flat_map(|&sg| &graph.subgraphs[sg].items)
            .map(|&id| graph.item(id))
            .filter(|item| item.ty == ItemType::Pin);
        if !pins.clone().any(|item| item.screen == screen_index && item.start == at) {
            continue;
        }
        if pins.any(|entry| {
            entry.pin.as_ref().is_some_and(|pin| pin.electrical == PinType::PowerOut)
                || matches!(&design.screen(DocId::Screen(entry.screen)).items[entry.index],
                    SchItem::Symbol(symbol) if symbol.lib_id.item_name.eq_ignore_ascii_case("PWR_FLAG"))
        }) {
            return (name.clone(), true);
        }
        net.clone_from(name);
    }
    (net, false)
}

fn free_angle(host: &Symbol, flag_lib: &crate::sch::LibSymbol, flag_id: &LibId, at: V2, screen: &crate::sch::screen::Screen) -> i64 {
    let host_lib = screen.lib_symbols.get(&host.sch_symbol_library_name());
    let host_box = symbol_body_bbox(host, host_lib, false, max_error());
    let mut flag = new_symbol(flag_lib, flag_id, at, 1, 1);
    for angle in ANGLES {
        flag.transform.set_orientation(orientation(angle, "none"));
        if !symbol_body_bbox(&flag, Some(flag_lib), false, max_error()).intersects(&host_box) {
            return angle;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::sch::bounding_box::symbol_body_bbox;

    use super::*;
    use super::super::sch_import_tests::{call, project};

    fn placed_flag(engine: &crate::core::Engine) -> Option<(Symbol, V2)> {
        let design = engine.design();
        let doc = design.documents().into_iter().find(|doc| matches!(doc, DocId::Screen(_)))?;
        let screen = design.screen(doc);
        screen.items.iter().find_map(|item| match item {
            SchItem::Symbol(symbol) if symbol.lib_id.item_name.eq_ignore_ascii_case("PWR_FLAG") => {
                let pin = wires::symbol_pins(symbol, screen.lib_symbols.get(&symbol.sch_symbol_library_name())).into_iter().next()?;
                Some((symbol.clone(), pin.position))
            }
            _ => None,
        })
    }

    #[test]
    fn the_power_flag_does_not_cover_its_host() {
        let (_dir, mut engine) = project("power-flag-angle");
        engine.apply_batch(&[call("symbol.place", json!({ "document": "p.kicad_sch", "lib_id": "Device:R", "at": [25_400_000, 25_400_000] }))]).unwrap();
        let design = engine.design();
        let doc = design.documents().into_iter().find(|doc| matches!(doc, DocId::Screen(_))).unwrap();
        let screen = design.screen(doc);
        let host = screen.items.iter().find_map(|item| match item {
            SchItem::Symbol(symbol) if symbol.lib_id.format() == "Device:R" => Some(symbol.clone()),
            _ => None,
        }).expect("the R is placed");
        let host_id = host.uuid;
        let pin = wires::symbol_pins(&host, screen.lib_symbols.get(&host.sch_symbol_library_name()))
            .into_iter()
            .max_by_key(|pin| pin.position.y)
            .expect("the R has pins")
            .position;
        let applied = engine
            .apply_batch(&[call("symbol.add_power_flag", json!({ "document": "p.kicad_sch", "at": [i64::from(pin.x) * 100, i64::from(pin.y) * 100] }))])
            .unwrap();
        let output = applied.output.last().expect("the reply");
        assert_eq!(output["angle"], json!(90), "{output}");
        let (flag, flag_pin) = placed_flag(&engine).expect("the flag is placed");
        assert_eq!(flag_pin, pin, "the flag pin lands on the host pin");
        let design = engine.design();
        let doc = design.documents().into_iter().find(|doc| matches!(doc, DocId::Screen(_))).unwrap();
        let screen = design.screen(doc);
        let host = crate::core::sch_item::placed_symbol(screen, host_id).unwrap();
        let host_box = symbol_body_bbox(host, screen.lib_symbols.get(&host.sch_symbol_library_name()), false, max_error());
        let flag_box = symbol_body_bbox(&flag, screen.lib_symbols.get(&flag.sch_symbol_library_name()), false, max_error());
        assert!(!flag_box.intersects(&host_box), "flag {flag_box:?} covers host {host_box:?}");
        let mut at_zero = flag.clone();
        at_zero.transform.set_orientation(orientation(0, "none"));
        assert!(symbol_body_bbox(&at_zero, screen.lib_symbols.get(&at_zero.sch_symbol_library_name()), false, max_error()).intersects(&host_box), "angle 0 would cover the host");
        engine.undo().unwrap();
        assert!(placed_flag(&engine).is_none(), "one undo removes the flag");
    }

    #[test]
    fn a_net_with_a_flag_is_refused() {
        let (_dir, mut engine) = project("power-flag-net");
        engine.apply_batch(&[call("symbol.place", json!({ "document": "p.kicad_sch", "lib_id": "Device:R", "at": [25_400_000, 25_400_000] }))]).unwrap();
        let at = [25_400_000, 21_590_000];
        let remote = [35_560_000, 21_590_000];
        engine.apply_batch(&[
            call("label.add", json!({ "document": "p.kicad_sch", "at": at, "text": "VDD" })),
            call("label.add", json!({ "document": "p.kicad_sch", "at": remote, "text": "VDD" })),
            call("symbol.place", json!({ "document": "p.kicad_sch", "lib_id": "power:PWR_FLAG", "at": remote })),
        ]).unwrap();
        let refused = engine.apply_batch(&[call("symbol.add_power_flag", json!({ "document": "p.kicad_sch", "at": at }))]).unwrap_err();
        let message = refused.to_string();
        assert!(message.contains("already has a PWR_FLAG"), "{message}");
        assert!(placed_flag(&engine).is_some());
        let design = engine.design();
        let doc = design.documents().into_iter().find(|doc| matches!(doc, DocId::Screen(_))).unwrap();
        let flags = design.screen(doc).items.iter().filter(|item| matches!(item, SchItem::Symbol(symbol) if symbol.lib_id.item_name.eq_ignore_ascii_case("PWR_FLAG"))).count();
        assert_eq!(flags, 1, "no second flag was placed");
        let refused = engine.apply_batch(&[call("symbol.add_power_flag", json!({ "document": "p.kicad_sch", "at": [1_000_100, 1_000_100] }))]).unwrap_err();
        assert!(refused.to_string().contains("no pin at that point"), "{refused}");
    }
}
