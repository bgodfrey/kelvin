use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::kiid::Kiid;
use crate::sch::annotate;
use crate::sch::screen::SchItem;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_item::BoardItem;
use super::sch_annotate::all_references;
use super::{CommandError, pcb_clipboard};

pub(super) const REFERENCE_RENAME: CommandDef = CommandDef {
    name: "reference.rename",
    effects: &[],
    title: "Rename parts",
    description: "Gives parts new reference designators, on the schematic and the board together: `names` maps each old \
                  reference to its new one. All names change at once, so two parts can swap theirs. Every unit of a \
                  symbol follows, and each use of a reused sheet has its own references. A new reference that another \
                  part keeps is refused. The output lists the changed references.",
    args: &[ArgDef::new("names", ArgKind::Json, "Old reference to new reference, e.g. {\"R14\":\"R1\",\"R1\":\"R2\"}.").required()],
    kicad_actions: &[],
    run: reference_rename,
};

pub(super) const RENAME_NETS: CommandDef = CommandDef {
    name: "board.rename_nets",
    effects: &[],
    title: "Rename nets on the board",
    description: "Gives nets of the board new names; pads, tracks, vias and zones keep their net and so follow. `names` maps \
                  each old name to its new one, all at once, so two nets can swap names. A name that another net with \
                  copper or pads keeps is refused. The schematic is not touched: net.rename renames a net there.",
    args: &[ArgDef::new("names", ArgKind::Json, "Old net name to new net name, e.g. {\"/SDA\":\"/I2C_SDA\"}.").required()],
    kicad_actions: &[],
    run: rename_nets,
};

fn rename_nets(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let wrong = |cause: String| CommandError::argument("names", cause);
    let names = args.opt_json("names").and_then(Value::as_object).filter(|names| !names.is_empty()).ok_or_else(|| wrong("expected an object from old to new net name, such as {\"/SDA\":\"/I2C_SDA\"}".to_owned()))?;
    let board = commit.design().loaded_board()?;
    let mut nets = commit.design().nets().to_vec();
    let mut changes = BTreeMap::new();
    for (old, new) in names {
        let new = new.as_str().filter(|new| !new.is_empty()).ok_or_else(|| wrong(format!("the new name of {old:?} is no text")))?;
        let code = nets.iter().position(|net| net == old && !old.is_empty()).ok_or_else(|| wrong(format!("the board has no net {old:?}")))?;
        changes.insert(code, new.to_owned());
    }
    let used: BTreeSet<i32> = board
        .footprints
        .iter()
        .flat_map(|footprint| footprint.pads.iter().map(|pad| pad.net))
        .chain(board.zones.iter().map(|zone| zone.net))
        .chain(board.tracks.iter().map(|track| track.net()))
        .collect();
    let kept = nets.clone();
    for (&code, new) in &changes {
        if let Some(holder) = kept.iter().position(|net| net == new).filter(|holder| !changes.contains_key(holder)) {
            if used.contains(&(holder as i32)) {
                return Err(wrong(format!("{:?} cannot become {new:?}: another net has that name and keeps it", kept[code])));
            }
            nets[holder] = kept[code].clone();
        }
        nets[code] = new.clone();
    }
    if let Some(twice) = nets.iter().enumerate().find_map(|(at, net)| nets[..at].contains(net).then_some(net)) {
        return Err(wrong(format!("two nets would both be {twice:?}")));
    }
    super::stitch_vias::rename_nets(commit, &kept, &nets)?;
    commit.set_nets(nets);
    commit.output(json!({ "renamed": names }));
    Ok(())
}

fn wanted(names: &Value) -> Result<BTreeMap<&str, &str>, CommandError> {
    let wrong = || CommandError::argument("names", "expected an object from old to new reference, such as {\"R14\":\"R1\"}".to_owned());
    let mut wanted = BTreeMap::new();
    for (old, new) in names.as_object().filter(|names| !names.is_empty()).ok_or_else(wrong)? {
        let new = new.as_str().ok_or_else(wrong)?;
        if !new.starts_with(|first: char| first.is_ascii_alphabetic() || first == '#') || new.contains(|c: char| c.is_whitespace() || c == '.') {
            return Err(CommandError::argument("names", format!("{new:?} is no reference: it starts with a letter and has no space or dot")));
        }
        if old != new {
            wanted.insert(old.as_str(), new);
        }
    }
    Ok(wanted)
}

fn reference_rename(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let names = args.opt_json("names").cloned().unwrap_or_default();
    let wanted = wanted(&names)?;
    let design = commit.design();
    let symbols = design.schematic.as_ref().map(all_references).unwrap_or_default();
    let footprints: Vec<(Kiid, String)> = design.board.iter().flat_map(|(_, board)| &board.footprints).map(|footprint| (footprint.uuid, footprint.reference().to_owned())).collect();
    let shown = |reference: &annotate::Reference| design.schematic().screens[reference.screen].screen.items.iter().find_map(|item| match item {
        SchItem::Symbol(symbol) if symbol.uuid == reference.symbol => Some(annotate::symbol_ref(symbol, &reference.sheet_path)),
        _ => None,
    });
    let symbols: Vec<_> = symbols.into_iter().filter_map(|reference| shown(&reference).map(|name| (reference.screen, reference.symbol, reference.sheet_path, name))).collect();
    let held: BTreeSet<&str> = symbols.iter().map(|(.., name)| name.as_str()).chain(footprints.iter().map(|(_, name)| name.as_str())).collect();
    if let Some(old) = wanted.keys().find(|old| !held.contains(*old)) {
        return Err(CommandError::argument("names", format!("there is no part {old}")));
    }
    let mut taken = BTreeMap::new();
    for (&old, &new) in &wanted {
        if held.contains(new) && !wanted.contains_key(new) {
            return Err(CommandError::argument("names", format!("{old} cannot become {new}: another part has that reference and keeps it")));
        }
        if let Some(other) = taken.insert(new, old) {
            return Err(CommandError::argument("names", format!("{other} and {old} would both become {new}")));
        }
    }
    let symbols: Vec<_> = symbols.iter().filter_map(|(screen, id, path, name)| wanted.get(name.as_str()).map(|&new| (*screen, *id, path.clone(), new))).collect();
    let footprints: Vec<_> = footprints.iter().filter_map(|(id, name)| wanted.get(name.as_str()).map(|&new| (*id, new))).collect();
    for (screen, id, path, new) in symbols {
        commit.modify_changed(DocId::Screen(screen), id, |item| {
            if let Item::Sch(SchItem::Symbol(symbol)) = item {
                let current = symbol.fields.iter().any(|field| field.id == crate::sch::field::FieldId::Reference && field.text.text == annotate::symbol_ref(symbol, &path));
                annotate::set_ref(symbol, &path, new, current);
            }
        })?;
    }
    for (id, new) in footprints {
        commit.modify_changed(DocId::Board, id, |item| {
            if let Item::Board(BoardItem::Footprint(footprint)) = item {
                pcb_clipboard::set_reference(footprint, new);
            }
        })?;
    }
    commit.output(json!({ "renamed": wanted }));
    Ok(())
}
