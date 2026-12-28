use serde_json::{Value, json};

use super::super::CommandError;
use super::super::args::meant;

pub(super) fn from_millimetres(nm: Option<i64>, mm: f64, name: &str, arg: &str) -> Result<i64, CommandError> {
    let converted = (mm * 1e6).round();
    if converted.abs() > f64::from(i32::MAX) {
        return Err(CommandError::argument(arg, format!("{mm} mm does not fit a board length")));
    }
    let converted = converted as i64;
    match nm {
        Some(nm) if nm != converted => Err(CommandError::argument(arg, format!("{mm} mm is {converted} nm, but {name} is {nm} nm; give one of the two"))),
        _ => Ok(converted),
    }
}

pub(super) fn fold_millimetres(entry: &mut Value, names: &[(&str, &str)], at: &str) -> Result<(), CommandError> {
    let Some(fields) = entry.as_object_mut() else { return Ok(()) };
    for &(name, alias) in names {
        let spelled = format!("{name}_mm");
        let Some(mm) = fields.remove(alias).into_iter().chain(fields.remove(&spelled)).find(|mm| !mm.is_null()) else { continue };
        let arg = format!("{at}.{alias}");
        let mm = mm.as_f64().ok_or_else(|| CommandError::bad_argument(&arg, "the value is a number in millimetres"))?;
        let nm = match fields.get(name).filter(|value| !value.is_null()) {
            Some(value) => Some(value.as_i64().ok_or_else(|| CommandError::bad_argument(&format!("{at}.{name}"), "a length is an integer in nanometres"))?),
            None => None,
        };
        let nm = from_millimetres(nm, mm, name, &arg)?;
        fields.insert(name.to_string(), json!(nm));
    }
    Ok(())
}

pub(super) fn first_of_each_name<T>(items: Vec<T>, name: fn(&T) -> &str) -> Vec<T> {
    let mut kept: Vec<T> = Vec::new();
    for item in items {
        if !kept.iter().any(|existing| name(existing) == name(&item)) {
            kept.push(item);
        }
    }
    kept.sort_by(|a, b| name(a).cmp(name(b)));
    kept
}

pub(super) fn refuse_unknown(entry: &Value, known: &[&str], at: &str) -> Result<(), CommandError> {
    let fields = entry.as_object().ok_or_else(|| CommandError::bad_argument(at, "the entry is an object"))?;
    match fields.keys().find(|key| !known.contains(&key.as_str())) {
        Some(unknown) => Err(CommandError::argument(&format!("{at}.{unknown}"), format!("the entry has no field of this name{}; its fields are {}", meant(unknown, fields, known, &[]), known.join(", ")))),
        None => Ok(()),
    }
}
