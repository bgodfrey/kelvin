// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) eeschema/api/api_handler_sch.cpp (handleCreateUpdateItemsInternal,
// deleteItemsInternal, handlePlaceSymbolFromLibrary), with ApplySheetInstance of eeschema/api/api_sch_utils.cpp.

use std::path::Path;

use kelvin_engine::core::sch_typed::{Placement, SchEdit, SchematicDraft};
use kelvin_engine::core::CommandError;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::common::KiidPath;
use kelvin_engine::sch::hierarchy::{normalize, Schematic};
use kelvin_engine::sch::screen::SchItem;
use kelvin_engine::sch::sheet::{Sheet, SheetInstance};
use prost_types::Any;

use super::backplane::{kicad_type, Sheets};
use super::unpack::Unpacked;
use super::{pack_symbol, unpack, unpack_symbol};
use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::ApiResponseStatus;
use crate::kiapi::schematic::commands as sc;
use crate::kiapi::schematic::types as st;
use crate::server::bad_request;
use crate::utils::unpack_any;
use cmd::ItemStatusCode as Code;

type Refusal = (Code, String);
type Outcome = Result<Kiid, Refusal>;

struct Target<'a> {
    names: Vec<String>,
    draft: &'a mut SchematicDraft,
    create: bool,
    sheet: usize,
    screen: usize,
    path: KiidPath,
    project_name: String,
}

fn invalid(message: impl Into<String>) -> Refusal {
    (Code::IscInvalidData, message.into())
}

fn refused(error: CommandError) -> Refusal {
    invalid(error.to_string())
}

fn schematic(draft: &SchematicDraft) -> &Schematic {
    draft.design().schematic()
}

impl Target<'_> {
    fn existing(&self, id: Kiid) -> Option<&SchItem> {
        schematic(self.draft).screens[self.screen].screen.items.iter().find(|item| item.uuid() == id)
    }

    fn check(&self, id: Kiid, same_type: impl Fn(&SchItem) -> bool) -> Result<(), Refusal> {
        match self.existing(id) {
            Some(_) if self.create => Err((Code::IscExisting, format!("an item with UUID {id} already exists"))),
            None if !self.create => Err((Code::IscNonexistent, format!("an item with UUID {id} does not exist"))),
            Some(item) if !same_type(item) => Err(invalid(format!("item {id} is not of the requested type"))),
            _ => Ok(()),
        }
    }

    fn item(&mut self, item: SchItem) -> Outcome {
        let (id, screen) = (item.uuid(), self.screen);
        self.check(id, |existing| kicad_type(existing) == kicad_type(&item))?;
        let edit = if self.create { SchEdit::Add { screen, item, lib: None } } else { SchEdit::Replace { screen, item, lib: None } };
        self.draft.apply(edit).map_err(refused)?;
        Ok(id)
    }

    fn packed(&self, id: Kiid) -> Result<Option<Any>, ApiResponseStatus> {
        let Some(item) = self.existing(id) else { return Ok(None) };
        Sheets::of(self.draft.design(), self.names.clone()).pack(item, self.sheet)
    }

    fn keeps_variants<T: prost::Name + Default>(&self, id: Kiid, same: impl Fn(&T) -> bool) -> Result<(), Refusal> {
        let stored = self.packed(id).ok().flatten().and_then(|any| unpack_any::<T>(&any)).unwrap_or_default();
        if same(&stored) { Ok(()) } else { Err(invalid("Kelvin's API does not change design variants yet")) }
    }

    fn symbol(&mut self, mut input: st::SchematicSymbolInstance) -> Outcome {
        unpack_symbol::map_mandatory_user_fields(&mut input);
        let mut from_library = None;
        if self.create
            && let Some(given) = input.definition.as_ref().filter(|definition| definition.items.is_empty())
        {
            let id = unpack::lib_id(given.id.as_ref());
            if !id.lib_nickname.is_empty() && !id.item_name.is_empty() {
                let lib = self
                    .draft
                    .library_symbol(&id)
                    .map_err(|_| invalid(format!("symbol '{}' not found in the configured symbol libraries", id.format())))?;
                unpack_symbol::library_defaults(&mut input, &lib);
                from_library = Some(unpack_symbol::library_definition(lib));
            }
        }
        let mut symbol = unpack_symbol::symbol(&input);
        let id = symbol.uuid;
        self.check(id, |existing| matches!(existing, SchItem::Symbol(_)))?;
        match &input.definition {
            Some(definition) if definition.id.as_ref().is_none_or(|id| id.entry_name.is_empty()) => return Err(invalid("symbol definition is missing an entry name")),
            None if self.create => return Err(invalid("a symbol definition is required")),
            _ => {}
        }
        if let Some(variants) = &input.variants {
            let names = |set: &st::SchematicSymbolInstance| set.variants.clone().unwrap_or_default().variants;
            self.keeps_variants(id, |stored: &st::SchematicSymbolInstance| names(stored) == variants.variants)?;
        }
        let existing = match self.existing(id) {
            Some(SchItem::Symbol(existing)) => Some(existing.clone()),
            _ => None,
        };
        let held = existing.as_ref().and_then(|existing| schematic(self.draft).screens[self.screen].screen.lib_symbols.get(&existing.sch_symbol_library_name()));
        let unplaced = match (&existing, held, &mut input.definition) {
            (Some(existing), Some(held), Some(given)) => pack_symbol::add_what_was_not_sent(given, existing, held, &self.path),
            _ => Default::default(),
        };
        let mut definition = match (from_library, &input.definition) {
            (Some(definition), _) => Some(definition),
            (None, Some(given)) => Some(unpack_symbol::definition(given, &symbol.sch_symbol_library_name()).map_err(refused)?),
            (None, None) => None,
        };
        if let Some(definition) = &mut definition {
            unpack_symbol::show_pins(definition, &input);
            symbol.pins = std::mem::take(&mut definition.pins);
            symbol.pins.retain(|pin| !unplaced.contains(&pin.uuid));
        }
        if let Some(existing) = &existing {
            symbol.instances.clone_from(&existing.instances);
            match &mut definition {
                None => {
                    symbol.lib_id = existing.lib_id.clone();
                    symbol.lib_name.clone_from(&existing.lib_name);
                    symbol.pins.clone_from(&existing.pins);
                }
                Some(definition) => {
                    unpack_symbol::keep_pin_ids(&mut symbol.pins, existing);
                    if symbol.lib_name == existing.lib_name && !existing.lib_name.is_empty() {
                        symbol.lib_id = existing.lib_id.clone();
                    }
                    if let Some(held) = held {
                        definition.lib.embedded_files = held.embedded_files.clone();
                    }
                }
            }
        }
        for pin in symbol.pins.iter_mut().filter(|pin| existing.is_none() || pin.uuid == Kiid::NIL) {
            pin.uuid = Kiid::random();
        }
        unpack_symbol::apply_instance(&mut symbol, &input, &self.path, &self.project_name);
        let (screen, lib) = (self.screen, definition.map(|definition| definition.lib));
        let item = SchItem::Symbol(symbol);
        let edit = if self.create { SchEdit::Add { screen, item, lib } } else { SchEdit::Replace { screen, item, lib } };
        self.draft.apply(edit).map_err(refused)?;
        if self.create && input.fields_autoplaced {
            self.autoplace(id)?;
        }
        Ok(id)
    }

    fn autoplace(&mut self, id: Kiid) -> Result<(), Refusal> {
        let Some(SchItem::Symbol(symbol)) = self.existing(id) else { return Ok(()) };
        let mut symbol = symbol.clone();
        self.draft.autoplace(self.screen, &mut symbol);
        self.draft.apply(SchEdit::Replace { screen: self.screen, item: SchItem::Symbol(symbol), lib: None }).map_err(refused)
    }

    fn sheet(&mut self, input: &st::SheetSymbol) -> Outcome {
        let mut sheet = unpack::sheet(input);
        let id = sheet.uuid;
        self.check(id, |existing| matches!(existing, SchItem::Sheet(_)))?;
        if let Some(variants) = &input.variants {
            let names = |set: &st::SheetSymbol| set.variants.clone().unwrap_or_default().variants;
            self.keeps_variants(id, |stored: &st::SheetSymbol| names(stored) == variants.variants)?;
        }
        if let Some(SchItem::Sheet(existing)) = self.existing(id) {
            if sheet.file_name() != existing.file_name() {
                return Err(invalid("Kelvin's API does not change the file of an existing sheet"));
            }
            sheet.instances.clone_from(&existing.instances);
        } else {
            if sheet.file_name().trim().is_empty() {
                return Err(invalid("a new sheet needs a file name"));
            }
            for pin in &mut sheet.pins {
                pin.uuid = Kiid::random();
            }
            self.check_recursion(&sheet)?;
        }
        let page = if input.page_number.is_empty() && self.create { self.draft.next_page_number() } else { input.page_number.clone() };
        match sheet.instances.iter_mut().find(|instance| instance.path == self.path) {
            Some(instance) if !page.is_empty() => instance.page_number = page,
            Some(_) => {}
            None => sheet.instances.push(SheetInstance {
                path: self.path.clone(),
                page_number: page,
                project_name: self.project_name.clone(),
                variants: Default::default(),
            }),
        }
        let (screen, item) = (self.screen, SchItem::Sheet(sheet));
        let edit = if self.create { SchEdit::Add { screen, item, lib: None } } else { SchEdit::Replace { screen, item, lib: None } };
        self.draft.apply(edit).map_err(refused)?;
        Ok(id)
    }

    fn check_recursion(&self, sheet: &Sheet) -> Result<(), Refusal> {
        let schematic = schematic(self.draft);
        let parent = &schematic.screens[self.screen].file;
        let file = normalize(&parent.parent().unwrap_or(Path::new("")).join(sheet.file_name().replace('\\', "/")));
        let above = |path: &KiidPath| {
            (1..=path.0.len()).any(|depth| schematic.hierarchy.iter().any(|entry| entry.path.0 == path.0[..depth] && schematic.screens[entry.screen].file == file))
        };
        if schematic.hierarchy.iter().any(|entry| entry.screen == self.screen && above(&entry.path)) {
            return Err(invalid("sheet update would create recursive hierarchy"));
        }
        Ok(())
    }
}

fn target<'a>(draft: &'a mut SchematicDraft, names: Vec<String>, create: bool, sheet: usize) -> Target<'a> {
    let entry = &schematic(draft).hierarchy[sheet];
    let (screen, path) = (entry.screen, entry.path.clone());
    let project_name = schematic(draft).project_name.clone();
    Target { names, draft, create, sheet, screen, path, project_name }
}

pub(super) fn create_or_update(
    draft: &mut SchematicDraft,
    names: Vec<String>,
    create: bool,
    sheet: usize,
    items: &[Any],
) -> Result<Vec<(cmd::ItemStatus, Any)>, ApiResponseStatus> {
    let unpacked: Vec<Option<Unpacked>> = items
        .iter()
        .map(|any| unpack::item(any).transpose().map_err(|class| bad_request(format!("could not unpack {class} from request"))))
        .collect::<Result<_, _>>()?;
    let mut target = target(draft, names, create, sheet);
    let mut results = Vec::new();
    for (any, unpacked) in items.iter().zip(unpacked) {
        let outcome = match unpacked {
            None => Err((Code::IscInvalidType, format!("Could not decode a valid type from {}", any.type_url))),
            Some(Unpacked::Item(item)) => target.item(item),
            Some(Unpacked::Symbol(input)) => target.symbol(*input),
            Some(Unpacked::Sheet(input)) => target.sheet(&input),
        };
        results.push(match outcome {
            Ok(id) => (cmd::ItemStatus { code: Code::IscOk as i32, error_message: String::new() }, target.packed(id)?.unwrap_or_default()),
            Err((code, error_message)) => (cmd::ItemStatus { code: code as i32, error_message }, any.clone()),
        });
    }
    Ok(results)
}

fn is_child(item: &SchItem, id: Kiid) -> bool {
    match item {
        SchItem::Symbol(symbol) => symbol.pins.iter().any(|pin| pin.uuid == id),
        SchItem::Sheet(sheet) => sheet.pins.iter().any(|pin| pin.uuid == id),
        _ => false,
    }
}

pub(super) fn delete(draft: &mut SchematicDraft, id: Kiid) -> Result<cmd::ItemDeletionStatus, ApiResponseStatus> {
    let mut immutable = false;
    let mut found = None;
    for entry in &schematic(draft).hierarchy {
        let items = &schematic(draft).screens[entry.screen].screen.items;
        if items.iter().any(|item| item.uuid() == id) {
            found = Some(entry.screen);
            break;
        }
        immutable |= items.iter().any(|item| is_child(item, id));
    }
    let Some(screen) = found else {
        return Ok(if immutable { cmd::ItemDeletionStatus::IdsImmutable } else { cmd::ItemDeletionStatus::IdsNonexistent });
    };
    draft.apply(SchEdit::Remove { screen, id }).map_err(|error| bad_request(error.to_string()))?;
    Ok(cmd::ItemDeletionStatus::IdsOk)
}

pub(super) fn place(draft: &mut SchematicDraft, names: Vec<String>, sheet: usize, request: &sc::PlaceSymbolFromLibrary) -> Result<Option<Any>, ApiResponseStatus> {
    let lib_id = unpack::lib_id(request.lib_id.as_ref());
    if lib_id.lib_nickname.is_empty() || lib_id.item_name.is_empty() {
        return Err(bad_request("lib_id must specify both a library nickname and an entry name"));
    }
    let lib = draft.library_symbol(&lib_id).map_err(|error| match error {
        CommandError::Refused(_) => bad_request(format!("symbol '{}' not found", lib_id.format())),
        error => bad_request(format!("error loading symbol '{}' from library: {error}", lib_id.format())),
    })?;
    let unit = request.unit.as_ref().map_or(1, |unit| unit.unit);
    if unit < 1 || unit > lib.unit_count.max(1) {
        return Err(bad_request(format!("unit {unit} is out of range for symbol '{}' ({} units)", lib_id.format(), lib.unit_count)));
    }
    let placement = Placement {
        sheet,
        lib_id: &lib_id,
        position: unpack::vector(request.position.as_ref()),
        orientation: request.orientation.map(|_| unpack_symbol::orientation(request.orientation())),
        unit,
        reference: Some(request.reference()).filter(|reference| !reference.is_empty()),
    };
    let id = draft.place(&placement, lib).map_err(|error| bad_request(error.to_string()))?;
    target(draft, names, true, sheet).packed(id)
}

pub(super) fn sheet_or_first(draft: &SchematicDraft, asked: Option<&KiidPath>) -> usize {
    asked.and_then(|path| schematic(draft).hierarchy.iter().position(|entry| &entry.path == path)).unwrap_or(0)
}

pub(super) fn ids(sent: &[ct::Kiid]) -> Vec<Kiid> {
    let mut ids: Vec<Kiid> = sent.iter().filter(|id| !id.value.is_empty()).map(|id| Kiid::parse(&id.value).unwrap_or_else(Kiid::random)).collect();
    ids.sort();
    ids.dedup();
    ids
}
