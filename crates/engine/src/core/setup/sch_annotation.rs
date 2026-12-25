// Port of KiCad 10.0.8 eeschema/dialogs/panel_eeschema_annotation_options.cpp with the parameters of
// eeschema/schematic_settings.cpp that the page shows.

use serde_json::{Value, json};

use crate::project::project_file::ProjectFile;
use crate::settings::params::{Param, Spec};

use super::super::CommandError;
use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::sch_formatting::loaded;

const SCHEMATIC: &str = "schematic";
pub const UNIT_NOTATIONS: [(&str, u8, u8); 7] =
    [("A", b'A', 0), (".A", b'A', b'.'), ("-A", b'A', b'-'), ("_A", b'A', b'_'), (".1", b'1', b'.'), ("-1", b'1', b'-'), ("_1", b'1', b'_')];

fn separator() -> Param<i32> {
    Param::new("subpart_id_separator", 0).limits(0, 126)
}

fn first_id() -> Param<i32> {
    Param::new("subpart_first_id", i32::from(b'A')).limits(i32::from(b'1'), i32::from(b'z'))
}

fn start_number() -> Param<i32> {
    Param::new("annotate_start_num", 0)
}

fn sort_order() -> Param<i32> {
    Param::new("annotation.sort_order", 0).limits(0, 1)
}

fn method() -> Param<i32> {
    Param::new("annotation.method", 0).limits(0, 2)
}

fn reuse() -> Param<bool> {
    Param::new("reuse_designators", true)
}

fn unit_notation(first_id: i32, separator: i32) -> usize {
    let first = if first_id == i32::from(b'A') { b'A' } else { b'1' };
    UNIT_NOTATIONS
        .iter()
        .position(|&(_, id, sep)| id == first && i32::from(sep) == separator)
        .unwrap_or(if first == b'A' { 0 } else { 4 })
}

pub fn read_schematic_annotation(file: &ProjectFile) -> Value {
    let schematic = file.get(SCHEMATIC).cloned().unwrap_or(Value::Null);
    json!({
        "unit_notation": unit_notation(loaded(&first_id(), &schematic), loaded(&separator(), &schematic)),
        "sort_order": loaded(&sort_order(), &schematic),
        "method": loaded(&method(), &schematic),
        "start_number": loaded(&start_number(), &schematic),
        "reuse_designators": loaded(&reuse(), &schematic),
    })
}

pub const SCHEMATIC_ANNOTATION: CommandDef = CommandDef {
    name: "schematic_annotation.set",
    effects: &[],
    title: "Set schematic annotation options",
    description: "Sets the annotation options of the schematic, as the Annotation page of Schematic Setup does: the symbol \
                  unit notation (0 A, 1 .A, 2 -A, 3 _A, 4 .1, 5 -1, 6 _1), the order (0 by X position, 1 by Y \
                  position), the numbering (0 first free number after start_number, 1 first free after sheet number \
                  X 100, 2 X 1000), and whether references may be reused. An absent argument keeps its value. The \
                  setup query with page schematic_annotation returns them.",
    args: &[
        ArgDef::new("unit_notation", ArgKind::Integer, "Multi-unit suffix: 0 A, 1 .A, 2 -A, 3 _A, 4 .1, 5 -1, 6 _1. Omit to keep."),
        ArgDef::new("sort_order", ArgKind::Integer, "Annotate by 0 X position or 1 Y position. Omit to keep."),
        ArgDef::new("method", ArgKind::Integer, "Numbering: 0 first free after start_number, 1 sheet number x 100, 2 sheet number x 1000. Omit to keep."),
        ArgDef::new("start_number", ArgKind::Integer, "Integer that first-free numbering starts after. Omit to keep."),
        ArgDef::new("reuse_designators", ArgKind::Bool, "Allow reuse of freed references. Omit to keep."),
    ],
    kicad_actions: &[],
    run: schematic_annotation_set,
};

fn ranged(args: &Args, arg: &str, max: i64) -> Result<Option<i32>, CommandError> {
    match args.opt_int(arg) {
        Some(value) if !(0..=max).contains(&value) => Err(CommandError::argument(arg, format!("the value is 0 to {max}"))),
        other => Ok(other.map(|value| value as i32)),
    }
}

fn schematic_annotation_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let notation = ranged(args, "unit_notation", 6)?.map(|index| UNIT_NOTATIONS[index as usize]);
    let order = ranged(args, "sort_order", 1)?;
    let algo = ranged(args, "method", 2)?;
    let start = match args.opt_int("start_number") {
        Some(value) => Some(i32::try_from(value).map_err(|_| CommandError::argument("start_number", "the number is out of range".to_string()))?),
        None => None,
    };
    let reuse_given = args.opt_bool("reuse_designators");
    commit.edit_project(|file| {
        let mut schematic = file.get(SCHEMATIC).cloned().unwrap_or_else(|| json!({}));
        if let Some((_, id, sep)) = notation {
            first_id().store(&i32::from(id), &mut schematic);
            separator().store(&i32::from(sep), &mut schematic);
        }
        if let Some(value) = order {
            sort_order().store(&value, &mut schematic);
        }
        if let Some(value) = algo {
            method().store(&value, &mut schematic);
        }
        if let Some(value) = start {
            start_number().store(&value, &mut schematic);
        }
        if let Some(value) = reuse_given {
            reuse().store(&value, &mut schematic);
        }
        file.set(SCHEMATIC, schematic);
        Ok(())
    })
}
