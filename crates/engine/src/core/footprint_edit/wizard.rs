// Port of KiCad 10.0.8 FOOTPRINT_EDITOR_CONTROL::CreateFootprint (pcbnew/tools/footprint_editor_control.cpp): the footprint
// that a footprint wizard builds becomes a footprint of the chosen library.

use crate::core::ReadScope;
use serde_json::{Value, json};

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::footprint_wizard::{Num, Param, WIZARD_NAMES, WizardDef, wizard};
use super::super::queries::QueryDef;
use super::super::{CommandError, Engine};
use super::library::{check_name, library_dir, make_room, open_new};

pub(in super::super) const WIZARD_BUILD: CommandDef = CommandDef {
    name: "footprint.wizard",
    effects: &[],
    title: "Footprint wizard",
    description: "Builds a footprint with one of KiCad's footprint wizards and opens it as a document named \
                  Nickname:Name, as Create Footprint From Wizard does: the wizard names the footprint after its \
                  parameters. The values object names a parameter as Page/name; a parameter that it leaves out keeps \
                  the default of the wizard. A parameter with an error stops the build and the refusal lists the \
                  errors. The output report has the build messages. A save writes the file.",
    args: &[
        ArgDef::new("wizard", ArgKind::Text, "The wizard, as footprint.wizards lists it.").required().values(&WIZARD_NAMES),
        ArgDef::new("library", ArgKind::Text, "The nickname of a footprint library of the library tables.").required(),
        ArgDef::new("values", ArgKind::Json, "The parameter values: an object of Page/name to text.").default("{}"),
        ArgDef::new("overwrite", ArgKind::Bool, "Replace a footprint of the library that has the name of the built footprint.").default("false"),
    ],
    kicad_actions: &["pcbnew.ModuleEditor.createFootprint", "pcbnew.FpWizard.exportFpToEditor"],
    run: build,
};

pub(in super::super) const WIZARDS_LIST: QueryDef = QueryDef {
    name: "footprint.wizards",
    effects: &[],
    scope: ReadScope::Board,
    title: "Footprint wizards",
    description: "Lists KiCad's footprint wizards with their pages and parameters: the unit, the default, the hint and \
                  the limits of each parameter.",
    args: &[],
    run: list,
};

fn limit(limit: Option<Num>) -> Value {
    match limit {
        Some(Num::Int(value)) => json!(value),
        Some(Num::Float(value)) => json!(value),
        None => Value::Null,
    }
}

fn parameter(param: &Param) -> Value {
    json!({
        "key": format!("{}/{}", param.page, param.name),
        "page": param.page,
        "name": param.name,
        "unit": param.units.text(),
        "default": param.default,
        "hint": param.hint,
        "designator": param.designator.trim(),
        "min": limit(param.min),
        "max": limit(param.max),
    })
}

fn describe(def: &WizardDef) -> Value {
    let params = def.params();
    json!({
        "name": def.name,
        "description": def.description,
        "pages": params.pages(),
        "parameters": params.list.iter().map(parameter).collect::<Vec<_>>(),
    })
}

fn list(_engine: &Engine, _args: &Args) -> Result<Value, CommandError> {
    Ok(json!({ "wizards": super::super::footprint_wizard::WIZARDS.iter().map(|def| describe(def)).collect::<Vec<_>>() }))
}

fn build(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let def = wizard(args.text("wizard")).ok_or_else(|| CommandError::argument("wizard", format!("No footprint wizard is named '{}'.", args.text("wizard"))))?;
    let nickname = args.text("library");
    let dir = library_dir(commit.design(), nickname)?;
    let mut params = def.params();
    let Value::Object(values) = args.json("values") else {
        return Err(CommandError::bad_argument("values", "values is an object of Page/name to text"));
    };
    for (key, value) in values {
        let Some(param) = params.list.iter_mut().find(|param| format!("{}/{}", param.page, param.name) == *key) else {
            return Err(CommandError::argument("values", format!("The wizard '{}' has no parameter '{key}'.", def.name)));
        };
        let text = match value {
            Value::String(text) => text.clone(),
            Value::Bool(on) => if *on { "True" } else { "False" }.to_string(),
            other => other.to_string(),
        };
        param.set_value(&text);
    }
    let built = def.build_footprint(&mut params);
    let Some(footprint) = built.footprint else {
        return Err(CommandError::Refused(built.messages.trim_end().to_string()));
    };
    let name = footprint.fpid.item.clone();
    check_name(&name)?;
    make_room(commit, nickname, &dir, &name, args.bool("overwrite"), None)?;
    open_new(commit, nickname, &dir, &name, footprint)?;
    let rows: Vec<Value> = built.messages.lines().filter(|line| !line.trim().is_empty()).map(|line| json!({ "severity": "info", "message": line.trim_end() })).collect();
    commit.output(json!({ "report": rows, "footprint": format!("{nickname}:{name}") }));
    Ok(())
}
