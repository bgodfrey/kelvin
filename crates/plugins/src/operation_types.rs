use std::collections::{BTreeMap, BTreeSet};

use kelvin_engine::ax::{Doc, engine_docs};
use kelvin_engine::core::{ArgDef, ArgKind, FileArg, PROJECT_OPS, VCS_COMMANDS, VCS_QUERIES};
use serde_json::Value;

use crate::policy::{self, Route};
use crate::sugar;

pub const FILE_NAME: &str = "kelvin-operations.d.ts";

const WAYPOINT_KEYS: [&str; 5] = ["from", "to", "layer", "width", "net"];
const PAD_ENDS: [(&str, &str); 2] = [("board.add_track", "start"), ("board.add_track", "end")];

const PREAMBLE: &str = r#"// Argument types of every Kelvin command and query, generated from the engine registries.
// It goes beside kelvin.d.ts. To read one operation, search this file for its quoted name, such as "item.move":
//
// KelvinCommandArgs: kelvin.apply. KelvinQueryArgs: kelvin.query. KelvinPlanArgs: only a plan step of the `do` tool.
//
// With this file, a direct kelvin.apply or kelvin.query with a literal name is checked: an unknown name, a wrong
// argument or a missing one is an error. A name held in a `string` variable is not checked. TypeScript widens the
// name in a call object built before the call to `string`, so give such an object a type:
//   /** @type {KelvinCommandCall} */
//   const call = { command: "item.move", args: { ids: ["R1"], dx: "1mm" } };
//   kelvin.apply(call);
//
// A length is a whole number of nanometres or a string with its unit. A plain number between 1 and 999 is refused on a
// board. On a sheet a length is also a multiple of 100 nm. Other spellings that the host forgives (`id` for `ids`, a
// count as a string) are not declared.
//
// The reply of kelvin.query is typed for a literal name: KelvinQueryResults, at the end of this file, names the type of
// each query. A reply of kelvin.query("setup", {page}) follows the page, see KelvinSetupPages. A name held in a `string`
// variable gives any.

/// <reference path="./kelvin.d.ts" />

/** A UUID, a handle, a reference such as "U1", a pad such as "U1.3", or a "pcb:" or "sch:" name. A Git or project step takes a UUID. */
type KelvinId = string;
type KelvinUnit = "nm" | "um" | "µm" | "mm" | "cm" | "mil" | "mils" | "thou" | "in" | "inch";
/** A number is nanometres. */
type KelvinLength = number | `${number}${KelvinUnit}` | `${number} ${KelvinUnit}`;
type KelvinPoint = [KelvinLength, KelvinLength];
/** A point, or a pad as "REF.PIN" or "REF:PIN". */
type KelvinAnchor = KelvinPoint | `${string}.${string}` | `${string}:${string}`;
/** Any JSON value. The operation checks its shape; the comment of the argument describes it. */
type KelvinJson = unknown;
type KelvinFieldEdit = { reference: string; field: string; value: string };
"#;

const EPILOGUE: &str = r#"
/** One call of kelvin.apply. */
type KelvinCommandCall = KelvinCall<KelvinCommandArgs>;
/** One step of a `do` plan. */
type KelvinPlanStep = KelvinCommandCall | KelvinCall<KelvinQueryArgs> | KelvinCall<KelvinPlanArgs>;
"#;

const QUERY_RESULTS: &str = include_str!("operation_types/query_results.d.ts");

#[derive(Clone, Copy, PartialEq)]
enum Surface {
    Script,
    Plan,
    Direct,
}

struct Entry<'a> {
    name: &'a str,
    title: &'a str,
    args: &'a [ArgDef],
    surface: Surface,
    note: String,
}

pub fn declarations() -> String {
    let docs: BTreeMap<String, Doc> = engine_docs().into_iter().map(|doc| (doc.name.clone(), doc)).collect();
    let mut operations: Vec<policy::Operation> = policy::operations().collect();
    operations.sort_by_key(|op| op.name);
    let (mut commands, mut queries, mut plans) = (Vec::new(), Vec::new(), Vec::new());
    for op in &operations {
        let route = policy::route_of(op.name);
        let reads_files = op.args.iter().any(|def| def.file == Some(FileArg::Reads));
        let script = route == Route::Script;
        if script {
            let list = if op.command { &mut commands } else { &mut queries };
            list.push(Entry { name: op.name, title: op.title, args: op.args, surface: Surface::Script, note: sugar::text_for(op.name).unwrap_or_default() });
        }
        if !script || reads_files {
            let git = VCS_COMMANDS.iter().any(|def| def.name == op.name) || VCS_QUERIES.iter().any(|def| def.name == op.name);
            let level = match route {
                Route::Step { needs } => format!(" It needs level {}.", needs.name()),
                Route::Script | Route::Project | Route::Interactive => String::new(),
            };
            let surface = if git { Surface::Direct } else { Surface::Plan };
            plans.push(Entry { name: op.name, title: op.title, args: op.args, surface, note: format!("Plan step only.{level}") });
        }
    }
    plans.extend(PROJECT_OPS.iter().map(|def| Entry { name: def.name, title: def.title, args: def.args, surface: Surface::Direct, note: "Project operation, plan step only.".to_owned() }));
    plans.sort_by_key(|entry| entry.name);

    let mut out = PREAMBLE.to_owned();
    for (interface, entries) in [("KelvinCommandArgs", commands), ("KelvinQueryArgs", queries), ("KelvinPlanArgs", plans)] {
        out.push_str(&format!("\ninterface {interface} {{\n"));
        for entry in &entries {
            declare(&mut out, entry, &docs[entry.name]);
        }
        out.push_str("}\n");
    }
    out.push_str(EPILOGUE);
    out.push_str(QUERY_RESULTS);
    out
}

fn comment(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").replace("*/", "* /")
}

fn declare(out: &mut String, entry: &Entry, doc: &Doc) {
    let about = comment(&format!("{}. {} {}", entry.title, doc.about, entry.note));
    out.push_str(&format!("  /** {about} */\n  {}: ", Value::from(entry.name)));
    let waypoints = entry.surface == Surface::Script && sugar::SUGAR.iter().any(|(command, arg, _)| *command == entry.name && *arg == "waypoints");
    let mut seen = BTreeSet::new();
    let args: Vec<&ArgDef> = entry.args.iter().filter(|def| seen.insert(def.name)).collect();
    let mut properties = Vec::new();
    for def in &args {
        let unit = doc.args.iter().find(|arg| arg.name == def.name);
        let about = unit.map(|arg| comment(&arg.about)).unwrap_or_default();
        let length = unit.is_some_and(|arg| arg.kind == "nm");
        if entry.surface == Surface::Script && def.file == Some(FileArg::Reads) {
            properties.push(property(def.name, "never", false, "Names a file, which a script cannot read; use a plan step."));
            continue;
        }
        let kind = if entry.surface == Surface::Script && PAD_ENDS.contains(&(entry.name, def.name)) { "KelvinAnchor".to_owned() } else { type_of(def, length, entry.surface) };
        properties.push(property(def.name, &kind, def.required && def.default.is_none(), &about));
    }
    if entry.surface == Surface::Script {
        for (_, arg, text) in sugar::SUGAR.iter().filter(|(command, arg, _)| *command == entry.name && !args.iter().any(|def| def.name == *arg)) {
            let kind = if *arg == "waypoints" { "never" } else { "string" };
            properties.push(property(arg, kind, false, &comment(text)));
        }
    }
    if properties.is_empty() {
        out.push_str("{ [key: symbol]: never }");
    } else {
        out.push_str(&format!("{{\n{}  }}", properties.concat()));
    }
    if waypoints {
        let mut straight = vec![property("waypoints", "KelvinPoint[]", true, "Corners of straight segments between from and to. No router runs.")];
        for def in &args {
            straight.push(if WAYPOINT_KEYS.contains(&def.name) {
                let length = doc.args.iter().any(|arg| arg.name == def.name && arg.kind == "nm");
                property(def.name, &type_of(def, length, entry.surface), matches!(def.name, "from" | "to" | "layer"), "")
            } else {
                property(def.name, "never", false, "")
            });
        }
        out.push_str(&format!(" | {{\n{}  }}", straight.concat()));
    }
    out.push_str(";\n");
}

fn property(name: &str, kind: &str, required: bool, about: &str) -> String {
    let about = if about.is_empty() { String::new() } else { format!("    /** {about} */\n") };
    let optional = if required { "" } else { "?" };
    let null = if required || matches!(kind, "never" | "KelvinJson") { "" } else { " | null" };
    format!("{about}    {name}{optional}: {kind}{null};\n")
}

fn literals(values: &[&str]) -> String {
    values.iter().map(|value| Value::from(*value).to_string()).collect::<Vec<_>>().join(" | ")
}

fn type_of(def: &ArgDef, length: bool, surface: Surface) -> String {
    let direct = surface == Surface::Direct;
    let scalar = if length && !direct { "KelvinLength" } else { "number" };
    let point = if direct { "[number, number]" } else { "KelvinPoint" };
    let anchor = if direct { "([number, number] | `${string}:${string}`)" } else { "KelvinAnchor" };
    match def.kind {
        ArgKind::Id => "KelvinId".to_owned(),
        ArgKind::Ids => "KelvinId[]".to_owned(),
        ArgKind::Text if !def.values.is_empty() => literals(def.values),
        ArgKind::Text => "string".to_owned(),
        ArgKind::Texts if !def.values.is_empty() => format!("({} | (string & {{}}))[]", literals(def.values)),
        ArgKind::Texts => "string[]".to_owned(),
        ArgKind::Integer | ArgKind::Length | ArgKind::Number => scalar.to_owned(),
        ArgKind::Angle => "0 | 90 | 180 | 270".to_owned(),
        ArgKind::Bool => "boolean".to_owned(),
        ArgKind::Json if length => scalar.to_owned(),
        ArgKind::Json => "KelvinJson".to_owned(),
        ArgKind::Point => point.to_owned(),
        ArgKind::Points => format!("{point}[]"),
        ArgKind::Box => format!("[{scalar}, {scalar}, {scalar}, {scalar}]"),
        ArgKind::Anchor => anchor.to_owned(),
        ArgKind::Anchors => format!("{anchor}[]"),
        ArgKind::FieldEdits => "KelvinFieldEdit[]".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    
    
    

    use super::*;

    fn section<'a>(text: &'a str, interface: &str) -> &'a str {
        let from = &text[text.find(&format!("\ninterface {interface} {{\n")).expect("the interface is declared")..];
        &from[..from.find("\n}\n").expect("the interface is closed")]
    }

    fn entry<'a>(section: &'a str, name: &str) -> Option<&'a str> {
        let from = &section[section.find(&format!("\n  \"{name}\": "))? + 1..];
        Some(&from[..from.find("\n  /** ").unwrap_or(from.len())])
    }

    #[test]
    fn each_operation_is_declared_only_where_it_can_run() {
        let text = declarations();
        let (commands, queries, plans) = (section(&text, "KelvinCommandArgs"), section(&text, "KelvinQueryArgs"), section(&text, "KelvinPlanArgs"));
        for op in policy::operations() {
            let script = entry(if op.command { commands } else { queries }, op.name);
            assert!(entry(if op.command { queries } else { commands }, op.name).is_none(), "{}", op.name);
            if op.refusal().is_some() {
                assert!(script.is_none() && entry(plans, op.name).is_some(), "{} is refused in a script", op.name);
            } else {
                assert!(script.is_some() || entry(plans, op.name).is_some(), "{} is missing", op.name);
            }
        }
        for def in PROJECT_OPS {
            assert!(entry(plans, def.name).is_some() && entry(commands, def.name).is_none(), "{}", def.name);
        }
    }

    #[test]
    fn a_command_that_writes_files_is_a_plan_step_and_placing_a_design_block_is_not() {
        let text = declarations();
        let (commands, plans) = (section(&text, "KelvinCommandArgs"), section(&text, "KelvinPlanArgs"));
        for name in ["project.create", "design_block.delete", "design_block.save_selection", "sheet.add", "symbol_library.add"] {
            assert!(entry(commands, name).is_none() && entry(plans, name).is_some(), "{name}: a script's draft refuses the file it stages");
        }
        for name in ["design_block.place", "design_block.place_linked", "footprint.new"] {
            assert!(entry(commands, name).is_some() && entry(plans, name).is_none(), "{name}");
        }
    }

    #[test]
    fn a_move_requires_its_items_and_takes_offsets_with_units() {
        let text = declarations();
        let moved = entry(section(&text, "KelvinCommandArgs"), "item.move").expect("item.move is declared");
        assert!(moved.contains("\n    ids: KelvinId[];\n"), "{moved}");
        assert!(moved.contains("\n    dx?: KelvinLength | null;\n"), "{moved}");
    }

}
