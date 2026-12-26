// Port of KiCad 10.0.8 eeschema/symbol_editor/symbol_editor.cpp (SYMBOL_EDIT_FRAME::saveSymbolCopyAs with the checks
// of its dialog, GetParentChain, CheckSavingIntoOwnInheritance, CheckForParentalChainConflicts and
// SYMBOL_SAVE_AS_HANDLER).

use crate::sch::common::{LibId, unescape_string};
use crate::sch::field::FieldId;
use crate::sch::lib_symbol::{LibSymbol, SymbolLib};
use crate::sch::symbol_editor::{dialog_symbol_name, renew_ids, symbol_name_in_use};

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::CommandError;
use super::{LIBRARY, SYMBOL, symbol_in};

pub(in crate::core) const LIB_SYMBOL_SAVE_AS: CommandDef = CommandDef {
    name: "lib_symbol.save_as",
    effects: &[],
    title: "Save symbol as",
    description: "Saves a copy of a symbol under a name, in its own library or another one, as Save As and Save Copy \
                  As do. In its own library a derived copy keeps its parent; in another library copies of its parents \
                  come along, unless flatten removes the inheritance. When the symbol's value is its name, the value of \
                  each copy is the copy's name. A copy may not replace a symbol that it descends from or that descends \
                  from it. A name in use, ignoring case, needs the answer of KiCad's confirmation in conflicts: \
                  overwrite the symbols, or, when a parent's name is in use too, rename every copy to the first free \
                  <name>_<n>.",
    args: &[
        LIBRARY,
        SYMBOL,
        ArgDef::new("new_library", ArgKind::Text, "The library to save into; without it, the symbol's own."),
        ArgDef::new("new_name", ArgKind::Text, "The name of the copy; without it, the symbol's name. A space becomes an underscore."),
        ArgDef::new("flatten", ArgKind::Bool, "The copy of a derived symbol has its inheritance removed.").default("false"),
        ArgDef::new("conflicts", ArgKind::Text, "Needed when a name is in use: overwrite replaces the symbols; rename numbers every copy <name>_<n> and is accepted only when the name of a parent collides. Omitted: a collision refuses the command.").values(&["overwrite", "rename"]),
    ],
    kicad_actions: &["eeschema.SymbolLibraryControl.saveSymbolAs", "eeschema.SymbolLibraryControl.saveSymbolCopyAs"],
    run: lib_symbol_save_as,
};

fn get_parent_chain<'a>(lib: &'a SymbolLib, symbol: &'a LibSymbol) -> Vec<&'a LibSymbol> {
    let mut chain = vec![symbol];
    let mut sym = symbol;
    while sym.is_derived {
        let Some(parent) = lib.symbol(&sym.parent_name).filter(|parent| chain.iter().all(|seen| seen.name != parent.name)) else {
            break;
        };
        chain.push(parent);
        sym = parent;
    }
    chain
}

fn check_saving_into_own_inheritance(lib: &SymbolLib, chain: &[&LibSymbol], new_symbol_name: &str) -> (bool, bool) {
    if !symbol_name_in_use(lib, new_symbol_name) {
        return (false, false);
    }
    let in_ancestry = chain[1..].iter().any(|parent| parent.name == new_symbol_name);
    let in_descendents = lib
        .symbol(new_symbol_name)
        .is_some_and(|target_symbol| get_parent_chain(lib, target_symbol)[1..].iter().any(|parent| parent.name == chain[0].name));
    (in_ancestry, in_descendents)
}

fn check_for_parental_chain_conflicts(target: &SymbolLib, chain: &[&LibSymbol], whole_chain: bool, new_symbol_name: &str) -> Vec<String> {
    let names = std::iter::once(new_symbol_name).chain(chain[1..].iter().map(|parent| parent.name.as_str()).filter(|_| whole_chain));
    names.filter(|name| symbol_name_in_use(target, name)).map(str::to_string).collect()
}

fn resolve_conflict(target: &SymbolLib, rename: bool, proposed: &str) -> String {
    if !rename {
        return proposed.to_string();
    }
    (1..).map(|suffix| format!("{proposed}_{suffix}")).find(|name| !symbol_name_in_use(target, name)).expect("a free name")
}

fn lib_symbol_save_as(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = commit.open_library(args.text("library"))?;
    let symbol = symbol_in(commit.design().lib(doc), args.text("symbol"))?.clone();
    let symbol_name = symbol.name.clone();
    let value_follows_name = symbol.field(FieldId::Value).is_some_and(|value| value.text.text == symbol_name);
    let new_lib = args.opt_text("new_library").unwrap_or(args.text("library")).to_string();
    let shown_name = args.opt_text("new_name").map(str::to_string).unwrap_or_else(|| unescape_string(&symbol_name));
    let new_name = dialog_symbol_name(shown_name.trim_matches(|c: char| c.is_ascii_whitespace() || c == '\u{b}'));
    if new_lib.is_empty() {
        return Err(CommandError::bad_argument("new_library", "A library must be specified."));
    }
    if new_name.is_empty() {
        return Err(CommandError::bad_argument("new_name", "Symbol must have a name."));
    }
    let target_doc = commit.open_library(&new_lib)?;
    let same_lib = target_doc == doc;
    let flatten_symbol = args.bool("flatten");
    let design = commit.design();
    let (source, target) = (design.lib(doc), design.lib(target_doc));
    let chain = get_parent_chain(source, &symbol);
    if same_lib {
        let (in_ancestry, in_descendents) = check_saving_into_own_inheritance(source, &chain, &new_name);
        if in_ancestry {
            return Err(CommandError::Refused(format!(
                "Symbol '{symbol_name}' cannot replace another symbol '{}' that it descends from",
                unescape_string(&new_name)
            )));
        }
        if in_descendents {
            return Err(CommandError::Refused(format!(
                "Symbol '{symbol_name}' cannot replace another symbol '{}' that is a descendant of it.",
                unescape_string(&new_name)
            )));
        }
    }
    let conflicts = check_for_parental_chain_conflicts(target, &chain, !same_lib, &new_name);
    let answer = args.opt_text("conflicts");
    let rename = match conflicts.as_slice() {
        [] => false,
        [only] if *only == new_name => match answer {
            Some("overwrite") => false,
            _ => {
                return Err(CommandError::Refused(format!(
                    "Symbol '{}' already exists in library '{new_lib}'. Do you want to overwrite it? (conflicts \"overwrite\")",
                    unescape_string(&new_name)
                )));
            }
        },
        _ => match answer {
            Some("overwrite") => false,
            Some("rename") => true,
            _ => {
                let listed: String = conflicts.iter().map(|conflict| format!("  {conflict}\n")).collect();
                return Err(CommandError::Refused(format!(
                    "The following symbols in the inheritance chain of '{}' already exist in library '{new_lib}':\n{listed}\nDo you \
                     want to overwrite all of them, or rename the new symbols? (conflicts \"overwrite\" or \"rename\")",
                    unescape_string(&symbol_name)
                )));
            }
        },
    };
    let parent_chain: Vec<LibSymbol> = if flatten_symbol {
        vec![source.flatten(&symbol)]
    } else if same_lib {
        vec![symbol.clone()]
    } else {
        chain.into_iter().cloned().collect()
    };
    let mut new_names: Vec<String> = Vec::new();
    for (i, old_symbol) in parent_chain.iter().enumerate().rev() {
        let mut new_symbol = old_symbol.clone();
        let proposed = if i == 0 { new_name.as_str() } else { old_symbol.name.as_str() };
        let name = resolve_conflict(commit.design().lib(target_doc), rename, proposed);
        new_symbol.name = name.clone();
        new_symbol.lib_id = LibId { lib_nickname: new_lib.clone(), item_name: name.clone() };
        if value_follows_name && let Some(value) = new_symbol.field_mut(FieldId::Value) {
            value.set_text(&name);
        }
        if let Some(new_parent) = new_names.last() {
            new_symbol.parent_name = new_parent.clone();
        }
        renew_ids(&mut new_symbol);
        super::files::fits_library(commit.design().lib(target_doc), &new_symbol)?;
        commit.set_library_symbol(target_doc, &name, Some(new_symbol));
        new_names.push(name);
    }
    Ok(())
}
