use serde_json::Value;

use crate::cli::argparse::{Action, Arg, Command, Kind};
use crate::cli::common::{ERR_ARGS, Failure};
use crate::cli::{PROGRAM_NAME, job_from_argv, tree};
use kelvin_engine::jobs::Job;

pub fn property_name(arg: &Arg) -> String {
    arg.key().trim_start_matches('-').replace('-', "_")
}

fn find<'a>(root: &'a Command, path: &[&str]) -> Option<&'a Command> {
    path.iter().try_fold(root, |command, name| command.find(name))
}

fn is_listed(arg: &Arg) -> bool {
    !arg.names.contains(&"--help") && !arg.names.contains(&"--version")
}

fn mismatch(name: &str, expected: &str) -> Failure {
    Failure::new(ERR_ARGS, &format!("Argument \"{name}\" must be {expected}"))
}

fn tokens(arg: &Arg, name: &str, value: &Value) -> Result<Vec<String>, Failure> {
    let flag = arg.names.iter().rev().find(|n| n.starts_with("--")).map_or_else(String::new, |n| (*n).to_string());
    let one = |text: String| Ok(vec![flag.clone(), text]);
    match (&arg.kind, value) {
        (Kind::Flag, Value::Bool(set)) => Ok(if *set { vec![flag] } else { Vec::new() }),
        (Kind::Flag, _) => Err(mismatch(name, "a boolean")),
        (Kind::Bool(_), Value::Bool(value)) => one(value.to_string()),
        (Kind::Bool(_), _) => Err(mismatch(name, "a boolean")),
        (Kind::Str(_), Value::String(text)) => one(text.clone()),
        (Kind::Str(_), _) => Err(mismatch(name, "a string")),
        (Kind::Int(_), Value::Number(number)) => match number.as_i64() {
            Some(value) => one(value.to_string()),
            None => Err(mismatch(name, "an integer")),
        },
        (Kind::Int(_), _) => Err(mismatch(name, "an integer")),
        (Kind::Float(_), Value::Number(number)) => one(number.to_string()),
        (Kind::Float(_), _) => Err(mismatch(name, "a number")),
        (Kind::List, Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map(|text| vec![flag.clone(), text.to_string()]).ok_or_else(|| mismatch(name, "a list of strings")))
            .collect::<Result<Vec<_>, _>>()
            .map(|pairs| pairs.concat()),
        (Kind::List, _) => Err(mismatch(name, "a list of strings")),
        (Kind::Required, Value::String(text)) => Ok(vec![text.clone()]),
        (Kind::Required, _) => Err(mismatch(name, "a string")),
    }
}

pub fn argv_from_json(path: &[&str], arguments: &Value) -> Result<Vec<String>, Failure> {
    let root = tree();
    let command = find(&root, path)
        .filter(|command| matches!(command.action, Action::Job(_)))
        .ok_or_else(|| Failure::new(ERR_ARGS, &format!("Unknown command: {}", path.join(" "))))?;
    let Value::Object(object) = arguments else {
        return Err(Failure::new(ERR_ARGS, "The arguments must be a JSON object"));
    };
    let listed: Vec<&Arg> = command.arguments.iter().filter(|arg| is_listed(arg)).collect();
    if let Some(unknown) = object.keys().find(|key| !listed.iter().any(|arg| &property_name(arg) == *key)) {
        return Err(Failure::new(ERR_ARGS, &format!("Unknown argument: {unknown}")));
    }
    let mut argv = vec![PROGRAM_NAME.to_string()];
    argv.extend(path.iter().map(|word| (*word).to_string()));
    let mut positional = Vec::new();
    for arg in listed {
        let name = property_name(arg);
        let Some(value) = object.get(&name) else {
            if arg.positional {
                return Err(Failure::new(ERR_ARGS, &format!("{}: 1 argument(s) expected. 0 provided.", arg.names[0])));
            }
            continue;
        };
        let words = tokens(arg, &name, value)?;
        if arg.positional { positional.extend(words) } else { argv.extend(words) }
    }
    argv.extend(positional);
    Ok(argv)
}

pub fn job_from_json(path: &[&str], arguments: &Value) -> Result<Job, Failure> {
    job_from_argv(&argv_from_json(path, arguments)?)
}
