// Port of KiCad 10.0.8 eeschema/dialogs/dialog_annotate.cpp.

use kelvin_engine::core::{ArgDef, ArgKind, Call};
use kelvin_engine::sch::annotate::{AnnotateAlgo, AnnotateOrder};
use kelvin_engine::settings::eeschema_settings::new_eeschema_settings;
use serde_json::{Value, json};

use super::current_sheet;
use crate::dialogs::{Button, Control, Dialog, Values, given, on, save_app_settings, text};
use crate::shell::State;
use crate::shell::palette::form::{self, Form};

static CONTROLS: [Control; 7] = [
    Control::new(ArgDef::new("scope", ArgKind::Text, "").values(&["all", "sheet", "selection"]).default("\"all\""), "Scope", "")
        .choices(&["Entire schematic", "Current sheet only", "Selection"]),
    Control::new(ArgDef::new("recursive", ArgKind::Bool, "").default("true"), "Recurse into subsheets", ""),
    Control::new(ArgDef::new("order", ArgKind::Text, "").values(&["x", "y"]).default("\"x\""), "Order", "")
        .choices(&["Sort symbols by X position", "Sort symbols by Y position"]),
    Control::new(ArgDef::new("options", ArgKind::Text, "").values(&["keep", "reset"]).default("\"keep\""), "Options", "")
        .choices(&["Keep existing annotations", "Reset existing annotations"]),
    Control::new(ArgDef::new("regroup_units", ArgKind::Bool, "").default("false"), "Regroup symbol units", ""),
    Control::new(ArgDef::new("method", ArgKind::Text, "").values(&["incremental", "sheet_x100", "sheet_x1000"]).default("\"incremental\""), "Numbering", "")
        .choices(&["Use first free number after:", "First free after sheet number X 100", "First free after sheet number X 1000"])
        .beside(0, "start_number"),
    Control::new(ArgDef::new("start_number", ArgKind::Integer, "").default("0"), "Use first free number after", ""),
];

static BUTTONS: [Button; 1] = [Button { label: "Clear Annotation", press: clear }];

pub static ANNOTATE: Dialog = Dialog {
    report: "Annotation Messages:",
    idle: "Annotate or Clear Annotation reports here.",
    title: "Annotate Schematic",
    command: "schematic.annotate",
    controls: &CONTROLS,
    args,
    renamed: &[("reset", "options"), ("document", "scope"), ("page", "scope"), ("ids", "scope")],
    shown,
    apply: "Annotate",
    buttons: &BUTTONS,
    modeless: true,
    load,
    closed,
    ..Dialog::PLAIN
};

fn scope_args(values: &Values, form: &Form) -> Values {
    let scope = text(values, "scope");
    let mut args = Values::new();
    args.insert("scope".into(), json!(scope));
    args.insert("recursive".into(), json!(on(values, "recursive")));
    if scope != "all" {
        current_sheet(&mut args, form);
    }
    if scope == "selection" {
        args.insert("ids".into(), json!(form.ids));
    }
    args
}

fn args(values: &Values, form: &Form) -> Values {
    let reset = text(values, "options") == "reset";
    let mut args = scope_args(values, form);
    args.extend(given(values, ["order", "method", "start_number"]));
    args.insert("reset".into(), json!(reset));
    args.insert("regroup_units".into(), json!(reset && on(values, "regroup_units")));
    args
}

fn shown(values: &Values, name: &str) -> bool {
    name != "regroup_units" || text(values, "options") == "reset"
}

fn clear(s: &mut State) {
    let Some(form) = s.palette.form.as_ref() else { return };
    let call = Call { command: "annotation.clear".into(), args: Value::Object(scope_args(&form.values(), form)) };
    s.engine_call(call);
    form::record_report(s, "annotation.clear", false);
    form::check(s);
}

fn sort_order(order: &str) -> i32 {
    i32::from(order == "y")
}

fn method(method: &str) -> i32 {
    match method {
        "sheet_x100" => 1,
        "sheet_x1000" => 2,
        _ => 0,
    }
}

fn load(s: &State, form: &mut Form) {
    let cfg = &s.ui.eeschema;
    form.choose(
        "scope",
        match cfg.annotation_scope {
            1 => "sheet",
            2 => "selection",
            _ => "all",
        },
    );
    form.toggle("recursive", cfg.annotation_recursive);
    form.choose("options", if cfg.annotation_options >= 1 { "reset" } else { "keep" });
    form.toggle("regroup_units", cfg.annotation_regroup_units);
    let Some(engine) = s.engine.as_ref() else { return };
    let annotation = &engine.design().annotation;
    form.choose("order", if annotation.sort_order == AnnotateOrder::YPosition { "y" } else { "x" });
    form.choose(
        "method",
        match annotation.method {
            AnnotateAlgo::IncrementalByRef => "incremental",
            AnnotateAlgo::SheetNumberX100 => "sheet_x100",
            AnnotateAlgo::SheetNumberX1000 => "sheet_x1000",
        },
    );
    form.fill("start_number", &annotation.start_number.to_string());
}

fn closed(s: &mut State, values: &Values) {
    let scope = text(values, "scope");
    let cfg = &mut s.ui.eeschema;
    cfg.annotation_options = i32::from(text(values, "options") == "reset");
    cfg.annotation_scope = match scope {
        "sheet" => 1,
        "selection" => 2,
        _ => 0,
    };
    cfg.annotation_recursive = on(values, "recursive");
    cfg.annotation_regroup_units = on(values, "regroup_units");
    save_app_settings(new_eeschema_settings, &s.ui.eeschema);
    let Some(engine) = s.engine.as_ref().filter(|e| e.project.is_some()) else { return };
    let annotation = &engine.design().annotation;
    let current = (
        i32::from(annotation.sort_order == AnnotateOrder::YPosition),
        match annotation.method {
            AnnotateAlgo::IncrementalByRef => 0,
            AnnotateAlgo::SheetNumberX100 => 1,
            AnnotateAlgo::SheetNumberX1000 => 2,
        },
        annotation.start_number,
    );
    let start = values.get("start_number").and_then(Value::as_i64).and_then(|n| i32::try_from(n).ok()).unwrap_or(0);
    let wanted = (sort_order(text(values, "order")), method(text(values, "method")), start);
    let mut args = Values::new();
    if wanted.0 != current.0 {
        args.insert("sort_order".into(), json!(wanted.0));
    }
    if wanted.1 != current.1 {
        args.insert("method".into(), json!(wanted.1));
    }
    if wanted.2 != current.2 {
        args.insert("start_number".into(), json!(wanted.2));
    }
    if !args.is_empty() {
        s.engine_call(Call { command: "schematic_annotation.set".into(), args: Value::Object(args) });
    }
}
