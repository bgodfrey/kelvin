use kelvin_engine::core::{DocId, Engine};
use kelvin_engine::sch::screen::SchItem;

use super::Pointer;

pub(super) fn pointer(engine: &Engine, label: &str) -> Option<Pointer> {
    part(engine, label, None)
        .or_else(|| label.rsplit_once('.').and_then(|(reference, pin)| part(engine, reference, Some(pin))))
        .or_else(|| net(engine, label))
        .or_else(|| sheet(engine, label))
}

fn item(engine: &Engine, doc: DocId, id: impl ToString, label: String) -> Pointer {
    Pointer::Item { document: engine.design().name(doc), id: id.to_string(), label }
}

fn part(engine: &Engine, reference: &str, pin: Option<&str>) -> Option<Pointer> {
    let design = engine.design();
    let label = || pin.map_or_else(|| reference.to_owned(), |pin| format!("{reference}.{pin}"));
    if let Some((_, board)) = &design.board
        && let Some(footprint) = board.footprints.iter().find(|footprint| footprint.reference() == reference)
    {
        let id = match pin {
            Some(pin) => footprint.pads.iter().find(|pad| pad.number == pin)?.uuid,
            None => footprint.uuid,
        };
        return Some(item(engine, DocId::Board, id, label()));
    }
    let schematic = design.schematic.as_ref()?;
    schematic.hierarchy.iter().find_map(|path| {
        schematic.screens[path.screen].screen.items.iter().find_map(|found| {
            let SchItem::Symbol(symbol) = found else { return None };
            if symbol.instance(&path.path)?.reference != reference {
                return None;
            }
            let id = match pin {
                Some(pin) => symbol.pins.iter().find(|found| found.number == pin)?.uuid,
                None => symbol.uuid,
            };
            Some(item(engine, DocId::Screen(path.screen), id, label()))
        })
    })
}

fn net(engine: &Engine, name: &str) -> Option<Pointer> {
    let design = engine.design();
    let rooted = format!("/{name}");
    if let Some((_, board)) = &design.board
        && let Some(found) = board.nets.iter().find(|net| !net.is_empty() && (*net == name || **net == rooted))
    {
        return Some(Pointer::Net { name: found.clone() });
    }
    let schematic = design.schematic.as_ref()?;
    let labelled = schematic.screens.iter().flat_map(|loaded| &loaded.screen.items).any(|found| matches!(found, SchItem::Label(label) if label.text.text == name));
    labelled.then(|| Pointer::Net { name: name.to_owned() })
}

fn sheet(engine: &Engine, name: &str) -> Option<Pointer> {
    let schematic = engine.design().schematic.as_ref()?;
    schematic.screens.iter().enumerate().find_map(|(screen, loaded)| {
        loaded.screen.items.iter().find_map(|found| match found {
            SchItem::Sheet(sheet) if sheet.name() == name => Some(item(engine, DocId::Screen(screen), sheet.uuid, name.to_owned())),
            _ => None,
        })
    })
}
