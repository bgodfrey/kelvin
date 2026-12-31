// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) eeschema/sch_screen.cpp (Append, Remove and Update, for the
// library symbols that a sheet keeps) and eeschema/api/api_handler_sch.cpp (handlePlaceSymbolFromLibrary).

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::json;

use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::typed_items::{Typed, APPLY_SCHEMATIC};
use super::{sch_annotate, sch_change_symbols, sch_connection, sch_create, sch_edit, sch_import, Call, CommandError, Engine};
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::properties::acc_sch_symbol::set_transform_orientation;
use crate::sch::annotate;
use crate::sch::common::LibId;
use crate::sch::connectivity::design::Design as Resolver;
use crate::sch::connectivity::graph::Priority;
use crate::sch::connectivity::items::{GraphItem, ItemType};
use crate::sch::lib_symbol::{LibSymbol, PowerKind};
use crate::sch::screen::SchItem;
use crate::sch::sheet::Sheet;
use crate::sch::symbol::{Symbol, SymbolInstance};

#[derive(Debug, Clone)]
pub enum SchEdit {
    Add { screen: usize, item: SchItem, lib: Option<LibSymbol> },
    Replace { screen: usize, item: SchItem, lib: Option<LibSymbol> },
    Remove { screen: usize, id: Kiid },
}

impl SchEdit {
    pub fn on_screen(mut self, at: usize) -> SchEdit {
        let (SchEdit::Add { screen, .. } | SchEdit::Replace { screen, .. } | SchEdit::Remove { screen, .. }) = &mut self;
        *screen = at;
        self
    }

    fn is_change_of(&self, id: Kiid) -> bool {
        match self {
            SchEdit::Add { .. } => false,
            SchEdit::Replace { item, .. } => item.uuid() == id,
            SchEdit::Remove { id: removed, .. } => *removed == id,
        }
    }
}

pub struct SchematicDraft {
    design: Design,
    edits: Vec<SchEdit>,
    since: u64,
    bases: BTreeMap<Kiid, SchItem>,
}

pub struct Placement<'a> {
    pub sheet: usize,
    pub lib_id: &'a LibId,
    pub position: V2,
    pub orientation: Option<i32>,
    pub unit: i32,
    pub reference: Option<&'a str>,
}

impl SchematicDraft {
    pub fn new(engine: &Engine) -> SchematicDraft {
        SchematicDraft { design: engine.design().schematic_snapshot(), edits: Vec::new(), since: engine.coedit().log().last(), bases: BTreeMap::new() }
    }

    pub fn design(&self) -> &Design {
        &self.design
    }

    pub fn library_symbol(&self, lib_id: &LibId) -> Result<LibSymbol, CommandError> {
        sch_create::library_symbol(&self.design, lib_id)
    }

    pub fn next_page_number(&self) -> String {
        sch_create::next_page_number(&self.design)
    }

    pub fn apply(&mut self, edit: SchEdit) -> Result<(), CommandError> {
        if let SchEdit::Replace { screen, item, .. } = &edit
            && let Some(old) = self.design.schematic().screens[*screen].screen.items.iter().find(|old| old.uuid() == item.uuid())
        {
            self.bases.entry(item.uuid()).or_insert_with(|| old.clone());
        }
        let mut commit = Commit::new(&mut self.design, None);
        if let Err(error) = apply_edit(&mut commit, &edit) {
            commit.revert();
            return Err(error);
        }
        commit.finish();
        self.edits.push(edit);
        Ok(())
    }

    pub fn autoplace(&self, screen: usize, symbol: &mut Symbol) {
        sch_edit::autoplace_placed_symbol(&self.design, DocId::Screen(screen), symbol);
    }

    pub fn place(&mut self, placement: &Placement, lib: LibSymbol) -> Result<Kiid, CommandError> {
        let sheet = &self.design.schematic().hierarchy[placement.sheet];
        let (path, screen) = (sheet.path.clone(), sheet.screen);
        let mut symbol = sch_create::new_symbol(&lib, placement.lib_id, placement.position, placement.unit, 1);
        let mut instance = SymbolInstance::new(path.clone());
        instance.reference = placement.reference.map_or_else(|| format!("{}?", symbol.prefix), str::to_string);
        instance.unit = placement.unit;
        instance.project_name = self.design.schematic().project_name.clone();
        let annotates = placement.reference.is_none() && (lib.power != PowerKind::Normal || instance.reference.starts_with('#'));
        let reference = instance.reference.clone();
        symbol.add_hierarchical_reference(instance);
        annotate::set_ref(&mut symbol, &path, &reference, true);
        if let Some(orientation) = placement.orientation {
            set_transform_orientation(&mut symbol, orientation);
        }
        if annotates {
            sch_annotate::annotate_placed(&self.design, DocId::Screen(screen), &mut symbol, &lib);
        }
        let id = symbol.uuid;
        self.apply(SchEdit::Add { screen, item: SchItem::Symbol(symbol), lib: Some(lib) })?;
        Ok(id)
    }

    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }

    pub fn stages(&self, id: Kiid) -> bool {
        self.edits.iter().any(|edit| edit.is_change_of(id))
    }

    pub fn unstage(&mut self, id: Kiid) -> bool {
        let before = self.edits.len();
        self.edits.retain(|edit| !edit.is_change_of(id));
        self.edits.len() != before
    }

    pub fn since(&self) -> u64 {
        self.since
    }

    pub fn edits(&self) -> &[SchEdit] {
        &self.edits
    }

    pub fn base(&self, id: Kiid) -> Option<&SchItem> {
        self.bases.get(&id)
    }

    pub fn into_transaction(self) -> (Vec<Call>, Typed) {
        (vec![Call { command: APPLY_SCHEMATIC.to_string(), args: json!({}) }], Typed { schematic: self.edits, ..Typed::default() })
    }
}

fn keeps_lib_symbol(commit: &mut Commit, doc: DocId, symbol: &mut Symbol, lib: LibSymbol) -> Result<(), CommandError> {
    let name = symbol.sch_symbol_library_name();
    let screen = commit.design().screen(doc);
    let shared = screen.items.iter().any(|item| matches!(item, SchItem::Symbol(other) if other.uuid != symbol.uuid && other.sch_symbol_library_name() == name));
    if shared || !screen.lib_symbols.contains_key(&name) {
        return sch_change_symbols::append_lib_symbol(commit, doc, symbol, lib).map(|_| ());
    }
    commit.set_lib_symbol(doc, &name, Some(lib))
}

fn add_sheet(commit: &mut Commit, doc: DocId, sheet: &Sheet) -> Result<(), CommandError> {
    let schematic = commit.design().schematic();
    let DocId::Screen(parent) = doc else { unreachable!("a sheet goes on a screen") };
    let folder = schematic.screens[parent].file.parent().unwrap_or(Path::new(""));
    let file = crate::sch::hierarchy::normalize(&folder.join(sheet.file_name().replace('\\', "/")));
    let held = schematic.screens.iter().any(|screen| screen.file == file);
    if !held && file.is_file() {
        sch_import::load_existing_sheet(commit, doc, &file)?;
    } else {
        sch_create::sheet_file_screen(commit, file)?;
    }
    commit.add(doc, Item::Sch(SchItem::Sheet(sheet.clone())))?;
    sch_create::add_new_symbol_instances(commit, sheet.uuid)?;
    sch_import::add_new_sheet_instances(commit, sheet.uuid)
}

fn apply_edit(commit: &mut Commit, edit: &SchEdit) -> Result<(), CommandError> {
    match edit {
        SchEdit::Remove { screen, id } => commit.remove(DocId::Screen(*screen), *id),
        SchEdit::Add { screen, item: SchItem::Sheet(sheet), .. } => add_sheet(commit, DocId::Screen(*screen), sheet),
        SchEdit::Add { screen, item, lib } | SchEdit::Replace { screen, item, lib } => {
            let doc = DocId::Screen(*screen);
            let mut item = item.clone();
            if let (SchItem::Symbol(symbol), Some(lib)) = (&mut item, lib) {
                keeps_lib_symbol(commit, doc, symbol, lib.clone())?;
            }
            if matches!(edit, SchEdit::Add { .. }) {
                return commit.add(doc, Item::Sch(item));
            }
            commit.modify(doc, item.uuid(), |slot| *slot = Item::Sch(item.clone()))
        }
    }
}

pub(super) fn apply_schematic(commit: &mut Commit) -> Result<(), CommandError> {
    let edits = commit.typed().map(|typed| typed.schematic.clone()).unwrap_or_default();
    edits.iter().try_for_each(|edit| apply_edit(commit, edit))
}

pub fn canonical_definition(name: &str, lib: LibSymbol) -> Result<LibSymbol, CommandError> {
    sch_create::read_back(name, lib)
}

pub struct NetItems {
    pub sheet: usize,
    pub items: Vec<(ItemType, Kiid)>,
}

pub fn schematic_nets(design: &Design, resolver: &Resolver) -> Vec<(String, Vec<NetItems>)> {
    let graph = sch_connection::recalculate(design, resolver);
    let id_of = |item: &GraphItem| match &design.schematic().screens[item.screen].screen.items[item.index] {
        SchItem::Symbol(symbol) => symbol.pins[item.sub].uuid,
        SchItem::Sheet(sheet) => sheet.pins[item.sub].uuid,
        other => other.uuid(),
    };
    let mut nets = Vec::new();
    for ((name, _), subgraphs) in graph.net_map.iter() {
        let Some(first) = subgraphs.first().map(|&id| &graph.subgraphs[id]) else { continue };
        if first.driver_connection.is_some_and(|connection| graph.conns.is_bus(connection)) || graph.driver_priority(first.driver) < Priority::Pin {
            continue;
        }
        let sheets = subgraphs.iter().map(|&id| {
            let subgraph = &graph.subgraphs[id];
            let items = subgraph.items.iter().map(|&item| graph.item(item)).map(|item| (item.ty, id_of(item))).collect();
            NetItems { sheet: subgraph.sheet, items }
        });
        nets.push((name.clone(), sheets.collect()));
    }
    nets
}
