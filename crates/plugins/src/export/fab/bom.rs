use std::collections::BTreeSet;
use std::path::Path;

use kelvin_engine::core::Engine;
use kelvin_engine::csv::{auto_decode_csv, write_lines};
use kelvin_engine::jobs::{ExportSchBom, Job};
use kelvin_engine::pcb::export::jobs::JobOutcome;
use kelvin_engine::sch::screen::SchItem;

const PLAIN_BOM_FIELDS: [&str; 4] = ["Reference", "Value", "Footprint", "${QUANTITY}"];
const PLAIN_BOM_GROUP_BY: [&str; 2] = ["Value", "Footprint"];
const BUILT_IN_FIELDS: [&str; 6] = ["Reference", "Value", "Footprint", "Datasheet", "Description", "${QUANTITY}"];

pub(super) fn export(schematic: &Path, output: &Path, chosen: &[String], variant: &str) -> Option<JobOutcome> {
    let mut fields: Vec<String> = chosen.to_vec();
    let mut group_by: Vec<String> = PLAIN_BOM_GROUP_BY.iter().map(std::string::ToString::to_string).collect();
    if fields.is_empty() {
        fields = PLAIN_BOM_FIELDS.iter().map(std::string::ToString::to_string).collect();
    } else {
        group_by.extend(chosen.iter().filter(|name| !matches!(name.as_str(), "Reference" | "${QUANTITY}")).cloned());
        fields.extend(PLAIN_BOM_GROUP_BY.iter().filter(|&&needed| !chosen.iter().any(|name| name == needed)).map(|hidden| format!("__{hidden}")));
    }
    let mut bom = ExportSchBom::default();
    bom.filename = schematic.to_string_lossy().into_owned();
    bom.base.set_configured_output_path(&output.display().to_string());
    bom.field_delimiter = ",".to_owned();
    bom.string_delimiter = "\"".to_owned();
    bom.ref_delimiter = ",".to_owned();
    bom.ref_range_delimiter = String::new();
    bom.fields_ordered = fields;
    bom.fields_labels = Vec::new();
    bom.fields_group_by = group_by;
    bom.sort_field = "Reference".to_owned();
    bom.sort_asc = true;
    bom.group_symbols = true;
    bom.exclude_dnp = !chosen.is_empty();
    if !variant.is_empty() {
        bom.variant_names.push(variant.to_owned());
    }
    kelvin_engine::jobs::sch_bom::run(&Job::ExportSchBom(bom))
}

pub(crate) fn refused_columns(engine: &Engine, chosen: &[String]) -> Option<String> {
    if chosen.first().is_none_or(|name| name != "Reference") {
        return Some("bom_fields starts with \"Reference\"".to_owned());
    }
    let Some(schematic) = engine.design().schematic.as_ref() else {
        return Some("bom_fields needs the schematic of the board".to_owned());
    };
    let own: BTreeSet<String> = schematic
        .screens
        .iter()
        .flat_map(|loaded| &loaded.screen.items)
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) => Some(&symbol.fields),
            _ => None,
        })
        .flatten()
        .filter(|field| !field.private)
        .map(|field| field.display_name().into_owned())
        .collect();
    let mut seen = BTreeSet::new();
    for name in chosen {
        if !seen.insert(name) {
            return Some(format!("bom_fields names {name:?} twice"));
        }
        if !BUILT_IN_FIELDS.contains(&name.as_str()) && !own.contains(name) {
            let known: BTreeSet<&str> = own.iter().map(String::as_str).chain(BUILT_IN_FIELDS).collect();
            return Some(format!("no symbol has a field named {name:?}; names are case-sensitive: {}", known.into_iter().collect::<Vec<_>>().join(", ")));
        }
    }
    None
}

pub(crate) fn column_problems(text: &str, chosen: &[String], references: &[String]) -> Vec<String> {
    let labels = chosen.iter().map(|name| name.strip_prefix("${").and_then(|rest| rest.strip_suffix('}')).unwrap_or(name).to_owned()).collect();
    if !text.starts_with(&write_lines(&[labels])) {
        return vec!["bom.csv does not start with the columns in bom_fields".to_owned()];
    }
    let rows = auto_decode_csv(text).unwrap_or_default();
    let listed: BTreeSet<&str> = rows.iter().skip(1).filter_map(|row| row.first()).flat_map(|cell| cell.split(',')).collect();
    references.iter().filter(|reference| !listed.contains(reference.as_str())).map(|reference| format!("bom.csv does not list {reference}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resistor(number: u32, part_number: &str) -> String {
        format!(
            "(symbol (lib_id \"Lib:R\") (at {x} 50.8 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) (uuid \"aaaaaaaa-0000-4000-8000-00000000000{number}\")\n\
             (property \"Reference\" \"R{number}\" (at 0 0 0)) (property \"Value\" \"10k\" (at 0 0 0)) (property \"Footprint\" \"Resistor_SMD:R_0603\" (at 0 0 0))\n\
             (property \"Manufacturer\" \"Acme, Inc\" (at 0 0 0)) (property \"MPN\" \"{part_number}\" (at 0 0 0))\n\
             (instances (project \"t\" (path \"/aaaaaaaa-0000-4000-8000-0000000000ff\" (reference \"R{number}\") (unit 1)))))\n",
            x = 25 * number
        )
    }

    fn schematic(name: &str) -> std::path::PathBuf {
        let folder = crate::testing::scratch(name);
        let file = folder.join("t.kicad_sch");
        let mut symbols: String = [(1, "A-1"), (2, "A-2"), (3, "A-1")].map(|(number, part)| resistor(number, part)).concat();
        symbols.push_str(&resistor(4, "A-1").replace("(dnp no)", "(dnp yes)"));
        let text = format!(
            "(kicad_sch (version 20260306) (generator \"eeschema\") (generator_version \"10.0\") (uuid \"aaaaaaaa-0000-4000-8000-0000000000ff\") (paper \"A4\")\n\
             (lib_symbols (symbol \"Lib:R\" (in_bom yes) (on_board yes) (property \"Reference\" \"R\" (at 0 0 0)) (property \"Value\" \"R\" (at 0 0 0))))\n\
             {symbols}(sheet_instances (path \"/\" (page \"1\"))) (embedded_fonts no))\n"
        );
        std::fs::write(&file, text).unwrap();
        file
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| name.to_string()).collect()
    }

    fn written(file: &Path, chosen: &[&str]) -> String {
        let output = file.with_file_name("bom.csv");
        assert_eq!(export(file, &output, &names(chosen), "").map(|outcome| outcome.code), Some(0));
        std::fs::read_to_string(output).unwrap()
    }

    #[test]
    fn selected_columns_keep_parts_with_other_part_numbers_on_their_own_rows() {
        let file = schematic("bom-columns");
        assert_eq!(
            written(&file, &["Reference", "Value", "Footprint", "Manufacturer", "MPN", "${QUANTITY}"]),
            "\"Reference\",\"Value\",\"Footprint\",\"Manufacturer\",\"MPN\",\"QUANTITY\"\n\
             \"R1,R3\",\"10k\",\"Resistor_SMD:R_0603\",\"Acme, Inc\",\"A-1\",\"2\"\n\
             \"R2\",\"10k\",\"Resistor_SMD:R_0603\",\"Acme, Inc\",\"A-2\",\"1\"\n"
        );
        assert_eq!(written(&file, &["Reference", "${QUANTITY}"]), "\"Reference\",\"QUANTITY\"\n\"R1,R2,R3\",\"3\"\n", "value and footprint still group when they are not shown");
    }

    #[test]
    fn a_bom_with_other_columns_or_a_missing_part_is_a_problem() {
        let chosen = names(&["Reference", "MPN", "${QUANTITY}"]);
        let text = "\"Reference\",\"MPN\",\"QUANTITY\"\n\"R1,R3\",\"A-1\",\"2\"\n";
        assert_eq!(column_problems(text, &chosen, &names(&["R1", "R3"])), Vec::<String>::new());
        assert_eq!(column_problems(text, &chosen, &names(&["R1", "R2"])), ["bom.csv does not list R2"]);
        assert_eq!(column_problems(text, &names(&["Reference", "Value"]), &[]), ["bom.csv does not start with the columns in bom_fields"]);
    }
}
