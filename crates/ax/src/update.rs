use std::path::Path;

use kelvin_engine::core::{Call, DocId};
use serde_json::{Map, Value};

use crate::board_command;
use crate::cli::{Outcome, gate};

pub const USAGE: &str = "usage: kelvin pcb update BOARD [--dry-run] [--relink-footprints] [--no-replace-footprints] \
                     [--delete-extra-footprints] [--override-locks] [--no-update-fields] [--remove-extra-fields] \
                     [--transfer-groups] [--force]\n\
\n\
The board is not saved when a row of the report is an error, or when the checks that do {save: true} runs\n\
hold the change (new DRC or ERC errors, changed rules, pads off their nets). --force saves it anyway.";

const FLAGS: [(&str, &str, bool); 8] = [
    ("--dry-run", "dry_run", true),
    ("--relink-footprints", "relink_footprints", true),
    ("--no-replace-footprints", "replace_footprints", false),
    ("--delete-extra-footprints", "delete_extra_footprints", true),
    ("--override-locks", "override_locks", true),
    ("--no-update-fields", "update_fields", false),
    ("--remove-extra-fields", "remove_extra_fields", true),
    ("--transfer-groups", "transfer_groups", true),
];

pub fn run(args: &[String]) -> Outcome {
    let mut board = None;
    let mut force = false;
    let mut options = Map::new();
    for arg in args {
        if arg == "--force" {
            force = true;
            continue;
        }
        match FLAGS.iter().find(|(flag, _, _)| flag == arg) {
            Some(&(_, option, value)) => {
                options.insert(option.to_owned(), Value::Bool(value));
            }
            None if arg.starts_with('-') || board.is_some() => return Outcome::failed(1, format!("unknown argument {arg}\n{USAGE}")),
            None => board = Some(arg),
        }
    }
    let Some(board) = board else { return Outcome::failed(1, USAGE) };
    let dry_run = options.contains_key("dry_run");
    let (_claim, mut engine) = match board_command::open(Path::new(board), !dry_run) {
        Ok(opened) => opened,
        Err(outcome) => return outcome,
    };
    let call = Call { command: "board.update_from_schematic".to_owned(), args: Value::Object(options) };
    let report = match gate::board_edit(&mut engine, call) {
        Ok(report) => report,
        Err(error) => return Outcome::failed(1, error),
    };
    let mut stdout = String::new();
    let mut errors = false;
    for row in report["report"].as_array().into_iter().flatten() {
        let severity = row["severity"].as_str().unwrap_or_default();
        errors |= severity == "error";
        match row["message"].as_str().unwrap_or_default() {
            "" => stdout.push('\n'),
            message => stdout.push_str(&format!("{severity}: {message}\n")),
        }
    }
    if !dry_run && engine.modified().contains(&DocId::Board) {
        let held = if errors { Some("the report has errors".to_owned()) } else { gate::holds(&mut engine).err() };
        if let Some(why) = &held {
            if !force {
                return Outcome { code: 1, stdout, stderr: format!("nothing was written: {why}\n--force saves it anyway\n"), ..Outcome::default() };
            }
            stdout.push_str(&format!("Saving because of --force, although {why}\n"));
        }
        match engine.save() {
            Ok(written) => written.iter().for_each(|path| stdout.push_str(&format!("Saved {}\n", path.display()))),
            Err(error) => return Outcome { code: 1, stdout, stderr: format!("{error}\n"), ..Outcome::default() },
        }
    }
    Outcome { code: i32::from(errors), stdout, ..Outcome::default() }
}

#[cfg(test)]
mod tests {
    #[test]
    fn update_given_a_project_file_writes_the_board_and_leaves_the_project_file() {
        let project = crate::ax::tests::copied("pic_programmer", "update-project", |board| board.replacen("(property \"Value\" \"", "(property \"Value\" \"999-", 1));
        let before = std::fs::read(&project).unwrap();
        let outcome = super::run(&[project.to_str().unwrap().to_string()]);
        let board = project.with_extension("kicad_pcb");
        assert!(outcome.stdout.contains(&format!("Saved {}", board.display())), "{}{}", outcome.stdout, outcome.stderr);
        assert!(!std::fs::read_to_string(&board).unwrap().contains("\"999-"), "the board took the value of the schematic");
        assert!(std::fs::read(&project).unwrap() == before, "the project file is not touched");
        std::fs::remove_dir_all(project.parent().unwrap()).unwrap();
    }

    #[test]
    fn contract_update_with_a_missing_footprint_writes_the_board_only_when_forced() {
        let dir = crate::ax::tests::scratch("ax-update-missing");
        let symbol = |n: u32| {
            format!("(symbol (lib_id \"Lib:R\") (at 50.8 {n}0 0) (unit 1) (in_bom yes) (on_board yes) (uuid \"aaaaaaaa-0000-4000-8000-00000000000{n}\") (property \"Reference\" \"R{n}\" (at 50.8 {n}0 0)) (property \"Value\" \"10k\" (at 50.8 {n}0 0)) (property \"Footprint\" \"No_Such_Lib:R\" (at 50.8 {n}0 0)) (instances (project \"t\" (path \"/aaaaaaaa-0000-4000-8000-0000000000ff\" (reference \"R{n}\") (unit 1)))))")
        };
        let footprint = |n: u32| {
            format!("(footprint \"Old_Lib:R\" (layer \"F.Cu\") (uuid \"bbbbbbbb-0000-4000-8000-00000000000{n}\") (at {n}0 10) (property \"Reference\" \"R{n}\" (at 0 0 0) (layer \"F.SilkS\")) (property \"Value\" \"999-10k\" (at 0 0 0) (layer \"F.SilkS\")) (path \"/aaaaaaaa-0000-4000-8000-00000000000{n}\"))")
        };
        let schematic = format!("(kicad_sch (version 20260306) (generator \"eeschema\") (generator_version \"10.0\") (uuid \"aaaaaaaa-0000-4000-8000-0000000000ff\") (paper \"A4\") (lib_symbols (symbol \"Lib:R\" (property \"Reference\" \"R\" (at 0 0 0)) (property \"Value\" \"R\" (at 0 0 0)))) {} {})", symbol(1), symbol(2));
        let layout = format!("(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (5 \"F.SilkS\" user)) {} {})", footprint(1), footprint(2));
        let project = dir.join("t.kicad_pro");
        std::fs::write(&project, "{}").unwrap();
        std::fs::write(dir.join("t.kicad_sch"), schematic).unwrap();
        let board = project.with_extension("kicad_pcb");
        std::fs::write(&board, layout).unwrap();
        let before = std::fs::read(&board).unwrap();
        let mut args = vec![project.to_str().unwrap().to_string()];
        let refused = super::run(&args);
        assert_eq!(refused.code, 1, "{}{}", refused.stdout, refused.stderr);
        assert!(refused.stderr.contains("nothing was written: the report has errors"), "{}", refused.stderr);
        assert!(std::fs::read(&board).unwrap() == before, "the board is byte-identical");
        args.push("--force".to_string());
        let forced = super::run(&args);
        assert_eq!(forced.code, 1, "{}{}", forced.stdout, forced.stderr);
        assert!(forced.stdout.contains("because of --force") && forced.stdout.contains("Saved "), "{}", forced.stdout);
        assert!(std::fs::read(&board).unwrap() != before);
        std::fs::remove_dir_all(project.parent().unwrap()).unwrap();
    }
}
