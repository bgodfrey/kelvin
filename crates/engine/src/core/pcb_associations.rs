// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_footprint_associations.cpp (TransferDataToWindow): the library association (library and footprint, each with its description) and the schematic association (the sheets and the symbol of the footprint path, which KiCad asks the schematic editor to describe). The command changes nothing; the output holds the details.

use serde_json::{Value, json};

use crate::kiid::Kiid;
use crate::library::LibraryKind;
use crate::sch::common::KiidPath;
use crate::sch::screen::SchItem;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId};
use super::CommandError;

pub(super) const FOOTPRINT_ASSOCIATIONS: CommandDef = CommandDef {
    name: "board.footprint_associations",
    effects: &[],
    title: "Footprint associations",
    description: "Shows the library and the schematic associations of a footprint as KiCad's Show Footprint Associations dialog \
                  does. The output details have a title with the reference and the value, a group Library link (the library \
                  and the footprint with the description of each from the library tables) and a group Schematic link (each \
                  sheet of the footprint path by its name and path, then the symbol by its reference and library id). A link \
                  that is missing says so. The board does not change.",
    args: &[ArgDef::new("ids", ArgKind::Ids, "The footprint; the first one counts.").required()],
    kicad_actions: &["pcbnew.InspectionTool.ShowFootprintAssociations"],
    run: footprint_associations,
};

fn row(label: &str, value: impl Into<Value>, note: impl Into<Value>) -> Value {
    json!({ "label": label, "value": value.into(), "note": note.into() })
}

fn footprint_associations(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.ids("ids")[0];
    let design = commit.design();
    let footprint = design
        .pcb()
        .footprints
        .iter()
        .find(|footprint| footprint.uuid == id)
        .ok_or_else(|| CommandError::Refused("the item is not a footprint".to_string()))?;
    let (library, name) = (footprint.fpid.library.clone(), footprint.fpid.item.clone());
    let library_description = design.library_manager.row(LibraryKind::Footprint, &library).map(|row| row.description.clone()).unwrap_or_default();
    let footprint_note = match design.library_manager.footprint(&footprint.fpid.format()) {
        Ok(loaded) => loaded.lib_description,
        Err(_) => "The library has no such footprint.".to_owned(),
    };
    let library_rows = vec![row("Library", library.clone(), library_description), row("Footprint", name, footprint_note)];
    let path = KiidPath::parse(&footprint.path).0;
    let (schematic_rows, schematic_missing) = schematic_rows(design, &path);
    let library_missing = if library.is_empty() { json!("The footprint has no library link.") } else { Value::Null };
    let title = format!("{} \u{b7} {}", footprint.reference(), footprint.value());
    commit.output(json!({ "details": { "title": title, "groups": [
        { "name": "Library link", "rows": library_rows, "missing": library_missing },
        { "name": "Schematic link", "rows": schematic_rows, "missing": schematic_missing },
    ] } }));
    Ok(())
}

fn schematic_rows(design: &Design, path: &[Kiid]) -> (Vec<Value>, Value) {
    let Some((symbol_id, sheets)) = path.split_last() else {
        return (Vec::new(), json!("The footprint has no link to a symbol."));
    };
    let Some(schematic) = design.schematic.as_ref() else {
        let mut rows: Vec<Value> = sheets.iter().map(|sheet| row("Sheet", sheet.to_string(), String::new())).collect();
        rows.push(row("Symbol", symbol_id.to_string(), "The schematic is not open."));
        return (rows, Value::Null);
    };
    let below_root = |full: &KiidPath| full.0.get(1..).unwrap_or_default().to_vec();
    let screen_at = |steps: &[Kiid]| schematic.hierarchy.iter().find(|entry| below_root(&entry.path) == steps).map(|entry| entry.screen);
    let mut rows = Vec::new();
    let mut shown_path = String::from("/");
    let mut screen = screen_at(&[]);
    if sheets.is_empty() {
        rows.push(row("Sheet", "Root sheet", "/"));
    }
    for (depth, sheet_id) in sheets.iter().enumerate() {
        let sheet = screen.and_then(|index| {
            schematic.screens[index].screen.items.iter().find_map(|item| match item {
                SchItem::Sheet(sheet) if sheet.uuid == *sheet_id => Some(sheet),
                _ => None,
            })
        });
        match sheet {
            Some(sheet) => {
                shown_path = format!("{shown_path}{}/", sheet.name());
                rows.push(row("Sheet", sheet.name().to_owned(), shown_path.clone()));
            }
            None => rows.push(row("Sheet", sheet_id.to_string(), "The schematic has no such sheet.")),
        }
        screen = screen_at(&sheets[..=depth]);
    }
    let symbol = screen.and_then(|index| {
        schematic.screens[index].screen.items.iter().find_map(|item| match item {
            SchItem::Symbol(symbol) if symbol.uuid == *symbol_id => Some((index, symbol)),
            _ => None,
        })
    });
    match symbol {
        Some((index, symbol)) => {
            let reference = super::sch_create::shown_reference(design, DocId::Screen(index), symbol);
            rows.push(row("Symbol", reference, symbol.lib_id.format()));
        }
        None => rows.push(row("Symbol", symbol_id.to_string(), "The schematic has no such symbol.")),
    }
    (rows, Value::Null)
}
