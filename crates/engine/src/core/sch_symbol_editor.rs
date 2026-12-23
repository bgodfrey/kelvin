// Port of KiCad 10.0.8 eeschema/symbol_editor/symbol_edit_frame.cpp (SYMBOL_EDIT_FRAME::LoadSymbolFromSchematic), eeschema/sch_edit_frame.cpp (SCH_EDIT_FRAME::SaveSymbolToSchematic) and eeschema/sch_symbol.cpp (SCH_SYMBOL::UpdateFields).

use serde_json::json;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::annotate::{set_ref, symbol_ref};
use crate::sch::common::{KiidPath, unescape_string};
use crate::sch::field::{Field, FieldId};
use crate::sch::lib_symbol::{LibItem, LibSymbol, SymbolLib};
use crate::sch::screen::SchItem;
use crate::sch::symbol::{Symbol, Transform};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::sch_change_symbols::append_lib_symbol;
use super::sch_create::{read_back, sheet_paths};
use super::{CommandError, Engine};

pub(super) const SYMBOL_UPDATE_FROM_EDITOR: CommandDef = CommandDef {
    name: "symbol.update_from_editor",
    effects: &[],
    title: "Save the symbol of the symbol editor into the schematic",
    description: "Writes the symbol that the symbol editor holds for a schematic symbol (`Engine::open_schematic_symbol`) back, as \
                  KiCad's Save Symbol to Schematic does: the symbol and each other unit with the same reference take the edited \
                  library symbol (a cache entry of the same name or a numbered one such as R_1 when other symbols keep the old \
                  entry), the pins follow it, and the fields take the text, the style and the position of the edited fields. \
                  The reference of the sheet path of the symbol takes the edited reference. A pin alternate that the new library \
                  symbol lacks clears. The output lists the ids of the changed symbols.",
    args: &[
        ArgDef::new("symbol", ArgKind::Id, "The schematic symbol that the symbol editor opened.").required(),
        ArgDef::new("sheet_path", ArgKind::Text, "The current sheet path of the schematic editor, such as /uuid/uuid (`GetCurrentSheet`); the first path that shows the symbol's sheet when it is absent or shows another sheet."),
    ],
    kicad_actions: &[],
    run: symbol_update_from_editor,
};

fn inverse(transform: &Transform, point: V2) -> V2 {
    V2::new(transform.x1 * point.x + transform.x2 * point.y, transform.y1 * point.x + transform.y2 * point.y)
}

impl Engine {
    pub fn open_schematic_symbol(&mut self, id: Kiid) -> Result<String, CommandError> {
        let design = &self.design;
        let found = design.documents().into_iter().filter(|doc| matches!(doc, DocId::Screen(_))).find_map(|doc| {
            let screen = design.screen(doc);
            screen.items.iter().find_map(|item| match item {
                SchItem::Symbol(symbol) if symbol.uuid == id => Some((symbol, screen.lib_symbols.get(&symbol.sch_symbol_library_name()))),
                _ => None,
            })
        });
        let Some((symbol, lib)) = found else { return Err(CommandError::UnknownItem(id)) };
        let Some(lib) = lib else { return Err(CommandError::Refused("The symbol has no library symbol in the schematic to edit.".to_string())) };
        let mut edited = lib.clone();
        edited.lib_id = symbol.lib_id.clone();
        edited.fields = symbol
            .fields
            .iter()
            .map(|field| {
                let mut lib_field = field.clone();
                lib_field.text.pos = inverse(&symbol.transform, field.text.pos - symbol.position);
                lib_field
            })
            .collect();
        let name = edited.name.clone();
        let lib = SymbolLib { version: crate::backplane::symbol_lib_file_version(), generator_version: crate::backplane::generator_version().to_string(), symbols: vec![edited], kicad11: None };
        let index = self.design.set_schematic_copy(id, lib);
        self.modified.remove(&DocId::SymbolLib(index));
        Ok(name)
    }
}

fn set_attributes(field: &mut Field, source: &Field) {
    let text = std::mem::take(&mut field.text.text);
    let hyperlink = std::mem::take(&mut field.text.hyperlink);
    field.text = source.text.clone();
    field.text.text = text;
    field.text.hyperlink = hyperlink;
}

fn update_fields(symbol: &mut Symbol, lib: &LibSymbol, current: Option<&KiidPath>) {
    let position = symbol.position;
    for lib_field in lib.ordered_fields() {
        let index = if lib_field.id.is_mandatory() { symbol.fields.iter().position(|field| field.id == lib_field.id) } else { symbol.field_by_name(&lib_field.display_name()) };
        let index = index.unwrap_or_else(|| {
            let field = Field::new(FieldId::User, &lib_field.display_name(), symbol.next_field_ordinal());
            symbol.fields.push(field);
            symbol.fields.len() - 1
        });
        let field = &mut symbol.fields[index];
        field.private = lib_field.private;
        set_attributes(field, lib_field);
        field.show_name = lib_field.show_name;
        field.can_autoplace = lib_field.can_autoplace;
        field.text.pos = position + lib_field.text.pos;
        match lib_field.id {
            FieldId::Reference => {
                if let Some(path) = current {
                    set_ref(symbol, path, &lib_field.text.text, true);
                }
            }
            FieldId::Value => symbol.fields[index].set_text(&unescape_string(&lib_field.text.text)),
            _ => symbol.fields[index].set_text(&lib_field.text.text),
        }
    }
}

fn clear_orphan_alternates(symbol: &mut Symbol, lib: &LibSymbol) {
    for pin in &mut symbol.pins {
        if pin.alt.is_empty() {
            continue;
        }
        let known = pin.lib_pin.and_then(|index| lib.items.get(index)).is_some_and(|item| matches!(item, LibItem::Pin(lib_pin) if lib_pin.alternates.contains_key(&pin.alt)));
        if !known {
            pin.alt.clear();
        }
    }
}

fn symbol_update_from_editor(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("symbol");
    let design = commit.design();
    let Some(edited) = design.libraries.iter().find(|doc| doc.schematic_symbol == Some(id)).and_then(|doc| doc.lib.symbols.first()).cloned() else {
        return Err(CommandError::Refused("The symbol editor holds no copy of this symbol.".to_string()));
    };
    let principal_doc = commit.find(id)?;
    let current = args
        .opt_text("sheet_path")
        .map(KiidPath::parse)
        .filter(|path| design.schematic().hierarchy.iter().any(|entry| entry.path == *path && DocId::Screen(entry.screen) == principal_doc));
    let principal_path = current.or_else(|| sheet_paths(design, principal_doc).first().cloned());
    let principal_ref = match (design.screen(principal_doc).items.iter().find(|item| item.uuid() == id), &principal_path) {
        (Some(SchItem::Symbol(symbol)), Some(path)) => Some(symbol_ref(symbol, path)).filter(|reference| !reference.ends_with('?')),
        _ => None,
    };
    let mut units: Vec<(DocId, Kiid)> = Vec::new();
    for doc in design.documents().into_iter().filter(|doc| matches!(doc, DocId::Screen(_))) {
        for item in &design.screen(doc).items {
            let SchItem::Symbol(symbol) = item else { continue };
            let same = symbol.uuid == id || principal_ref.as_ref().is_some_and(|reference| symbol.instances.iter().any(|instance| instance.reference == *reference));
            if same {
                units.push((doc, symbol.uuid));
            }
        }
    }
    let mut docs: Vec<DocId> = Vec::new();
    for (doc, _) in &units {
        if !docs.contains(doc) {
            docs.push(*doc);
        }
    }
    for doc in docs {
        let ids: Vec<Kiid> = units.iter().filter(|(on, _)| *on == doc).map(|(_, unit)| *unit).collect();
        let symbols: Vec<&Symbol> = commit.design().screen(doc).items.iter().filter_map(|item| if let SchItem::Symbol(symbol) = item { Some(symbol) } else { None }).collect();
        let removed: std::collections::BTreeSet<String> = symbols.iter().filter(|symbol| ids.contains(&symbol.uuid)).map(|symbol| symbol.sch_symbol_library_name()).collect();
        let kept: std::collections::BTreeSet<String> = symbols.iter().filter(|symbol| !ids.contains(&symbol.uuid)).map(|symbol| symbol.sch_symbol_library_name()).collect();
        for name in removed.difference(&kept) {
            commit.set_lib_symbol(doc, name, None);
        }
    }
    for &(doc, unit) in &units {
        let mut symbol = match commit.design().screen(doc).items.iter().find(|item| item.uuid() == unit) {
            Some(SchItem::Symbol(symbol)) => symbol.clone(),
            _ => continue,
        };
        let path = sheet_paths(commit.design(), doc).into_iter().find(|path| principal_path.as_ref() == Some(path) && symbol.instance(path).is_some());
        let mut lib = edited.clone();
        lib.lib_id = symbol.lib_id.clone();
        symbol.lib_name.clear();
        let lib = read_back(&symbol.lib_id.format(), lib)?;
        let entry = append_lib_symbol(commit, doc, &mut symbol, lib)?;
        symbol.update_pins(Some(&entry));
        update_fields(&mut symbol, &entry, path.as_ref());
        if unit == id {
            clear_orphan_alternates(&mut symbol, &entry);
        }
        commit.modify(doc, unit, |item| *item = Item::Sch(SchItem::Symbol(symbol)))?;
    }
    commit.output(json!({ "changed": units.iter().map(|(_, unit)| unit.to_string()).collect::<Vec<_>>() }));
    Ok(())
}
