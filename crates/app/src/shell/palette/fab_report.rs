use kelvin_engine::core::Call;
use kelvin_engine::fab::stackup::Preset;
use serde_json::Value;

use super::super::State;
use super::super::confirm::{self, Dialog, Reply};
use super::super::model::length_text;

pub(super) fn show(s: &mut State, args: Value) {
    let Some(rows) = s.last_output.as_array() else { return };
    let applied = args["apply"] == true;
    let units = s.doc.cursor.units;
    let said = |value: &Value| value.as_i64().map_or_else(|| value.as_str().unwrap_or_default().to_owned(), |nm| length_text(nm, units));
    let lines: Vec<String> = rows.iter().map(|row| line(row, said)).collect();
    let buttons: &[(Reply, &str)] = if applied { &[(Reply::Ok, "OK")] } else { &[(Reply::Ok, "Apply"), (Reply::Cancel, "Cancel")] };
    let dialog = Dialog::new("Use fab rules", "", move |s, answer| {
        if !applied && answer.reply == Reply::Ok {
            let mut args = args;
            args["apply"] = Value::Bool(true);
            s.engine_call(Call { command: "fab.apply_house".to_owned(), args });
        }
    })
    .html(&confirm::html_lines(&lines.join("\n")))
    .buttons(buttons, Some(Reply::Ok));
    confirm::show(s, dialog);
}

fn line(row: &Value, said: impl Fn(&Value) -> String) -> String {
    let setting = row["setting"].as_str().unwrap_or_default();
    let name = match setting {
        "board_stackup" => "Stackup",
        "min_track_width" => "Minimum track width",
        "min_clearance" => "Minimum clearance",
        "min_via_annular_width" => "Minimum annular ring",
        "min_via_diameter" => "Minimum via diameter",
        "min_through_hole_diameter" => "Minimum drill",
        "min_hole_to_hole" => "Minimum hole to hole",
        "min_copper_edge_clearance" => "Minimum copper to edge",
        "solder_mask_min_width" => "Minimum mask web",
        other => other,
    };
    let stackup = |value: &Value| (setting == "board_stackup").then(|| value.as_str().and_then(Preset::find)).flatten();
    let named = |value: &Value| stackup(value).map_or_else(|| said(value), |preset| preset.name.to_owned());
    let (now, house) = (named(&row["now"]), named(&row["house"]));
    match (setting, row["action"].as_str().unwrap_or_default()) {
        ("rules file", "would apply") => "Rules file: adds the fab's spacing rules".to_owned(),
        ("rules file", "applied") => "Rules file: fab spacing rules added".to_owned(),
        ("rules file", _) => "Rules file: kept, it has your rules".to_owned(),
        (_, "would apply") => format!("{name}: {now} \u{2192} {house}"),
        (_, "applied") => format!("{name}: {house}, was {now}"),
        (_, "already set") => format!("{name}: {now}, already set"),
        (_, "kept, below the fab's limit") => format!("{name}: kept your {now}, below the fab's {house}"),
        _ => format!("{name}: kept your {now}, the fab's is {house}"),
    }
}
