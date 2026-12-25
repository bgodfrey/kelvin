// Port of KiCad 10.0.8 common/settings/bom_settings.cpp and include/settings/bom_settings.h.

use std::cmp::Ordering;

use serde_json::{json, Value};

use super::params::ParamValue;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BomField {
    pub name: String,
    pub label: String,
    pub show: bool,
    pub group_by: bool,
}

impl BomField {
    fn new(name: &str, label: &str, show: bool, group_by: bool) -> BomField {
        BomField { name: name.to_string(), label: label.to_string(), show, group_by }
    }
}

impl PartialOrd for BomField {
    fn partial_cmp(&self, other: &BomField) -> Option<Ordering> {
        Some(self.name.cmp(&other.name))
    }
}

impl ParamValue for BomField {
    fn from_json(value: &Value) -> Option<BomField> {
        Some(BomField {
            name: value.get("name")?.as_str()?.to_string(),
            label: value.get("label")?.as_str()?.to_string(),
            show: value.get("show")?.as_bool()?,
            group_by: value.get("group_by")?.as_bool()?,
        })
    }

    fn to_json(&self) -> Value {
        json!({ "name": self.name, "label": self.label, "show": self.show, "group_by": self.group_by })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BomPreset {
    pub name: String,
    pub read_only: bool,
    pub fields_ordered: Vec<BomField>,
    pub sort_field: String,
    pub sort_asc: bool,
    pub filter_string: String,
    pub group_symbols: bool,
    pub exclude_dnp: bool,
    pub include_excluded_from_bom: bool,
}

impl PartialOrd for BomPreset {
    fn partial_cmp(&self, other: &BomPreset) -> Option<Ordering> {
        Some(self.name.cmp(&other.name))
    }
}

impl ParamValue for BomPreset {
    fn from_json(value: &Value) -> Option<BomPreset> {
        Some(BomPreset {
            name: value.get("name")?.as_str()?.to_string(),
            read_only: false,
            fields_ordered: Vec::<BomField>::from_json(value.get("fields_ordered")?)?,
            sort_field: value.get("sort_field")?.as_str()?.to_string(),
            sort_asc: value.get("sort_asc")?.as_bool()?,
            filter_string: value.get("filter_string")?.as_str()?.to_string(),
            group_symbols: value.get("group_symbols")?.as_bool()?,
            exclude_dnp: value.get("exclude_dnp")?.as_bool()?,
            include_excluded_from_bom: value.get("include_excluded_from_bom").and_then(Value::as_bool).unwrap_or(false),
        })
    }

    fn to_json(&self) -> Value {
        let mut value = json!({
            "name": self.name,
            "sort_field": self.sort_field,
            "sort_asc": self.sort_asc,
            "filter_string": self.filter_string,
            "group_symbols": self.group_symbols,
            "exclude_dnp": self.exclude_dnp,
            "include_excluded_from_bom": self.include_excluded_from_bom,
        });
        if !self.fields_ordered.is_empty() {
            value["fields_ordered"] = self.fields_ordered.to_json();
        }
        value
    }
}

impl BomPreset {
    fn built_in(name: &str, group_symbols: bool, include_excluded_from_bom: bool, fields: Vec<BomField>) -> BomPreset {
        BomPreset {
            name: name.to_string(),
            read_only: true,
            fields_ordered: fields,
            sort_field: "Reference".to_string(),
            sort_asc: true,
            filter_string: String::new(),
            group_symbols,
            exclude_dnp: false,
            include_excluded_from_bom,
        }
    }

    pub fn default_editing() -> BomPreset {
        BomPreset::built_in(
            "Default Editing",
            true,
            true,
            vec![
                BomField::new("Reference", "Reference", true, false),
                BomField::new("${QUANTITY}", "Qty", true, false),
                BomField::new("Value", "Value", true, true),
                BomField::new("${DNP}", "DNP", true, true),
                BomField::new("${EXCLUDE_FROM_BOM}", "Exclude from BOM", true, true),
                BomField::new("${EXCLUDE_FROM_BOARD}", "Exclude from Board", true, true),
                BomField::new("${EXCLUDE_FROM_SIM}", "Exclude from Simulation", true, true),
                BomField::new("${EXCLUDE_FROM_POS_FILES}", "Exclude from Position Files", true, true),
                BomField::new("Footprint", "Footprint", true, true),
                BomField::new("Datasheet", "Datasheet", true, false),
            ],
        )
    }

    pub fn grouped_by_value() -> BomPreset {
        BomPreset::built_in(
            "Grouped By Value",
            true,
            false,
            vec![
                BomField::new("Reference", "Reference", true, false),
                BomField::new("Value", "Value", true, true),
                BomField::new("Datasheet", "Datasheet", true, false),
                BomField::new("Footprint", "Footprint", true, false),
                BomField::new("${QUANTITY}", "Qty", true, false),
                BomField::new("${DNP}", "DNP", true, true),
            ],
        )
    }

    pub fn grouped_by_value_footprint() -> BomPreset {
        BomPreset::built_in(
            "Grouped By Value and Footprint",
            true,
            false,
            vec![
                BomField::new("Reference", "Reference", true, false),
                BomField::new("Value", "Value", true, true),
                BomField::new("Datasheet", "Datasheet", true, false),
                BomField::new("Footprint", "Footprint", true, true),
                BomField::new("${QUANTITY}", "Qty", true, false),
                BomField::new("${DNP}", "DNP", true, true),
            ],
        )
    }

    pub fn attributes() -> BomPreset {
        BomPreset::built_in(
            "Attributes",
            true,
            true,
            vec![
                BomField::new("Reference", "Reference", true, false),
                BomField::new("Value", "Value", true, true),
                BomField::new("Datasheet", "Datasheet", false, false),
                BomField::new("Footprint", "Footprint", false, true),
                BomField::new("${DNP}", "Do Not Place", true, false),
                BomField::new("${EXCLUDE_FROM_BOM}", "Exclude from BOM", true, false),
                BomField::new("${EXCLUDE_FROM_BOARD}", "Exclude from Board", true, false),
                BomField::new("${EXCLUDE_FROM_SIM}", "Exclude from Simulation", true, false),
                BomField::new("${EXCLUDE_FROM_POS_FILES}", "Exclude from Position Files", true, false),
            ],
        )
    }

    pub fn built_in_presets() -> Vec<BomPreset> {
        vec![BomPreset::default_editing(), BomPreset::grouped_by_value(), BomPreset::grouped_by_value_footprint(), BomPreset::attributes()]
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BomFmtPreset {
    pub name: String,
    pub read_only: bool,
    pub field_delimiter: String,
    pub string_delimiter: String,
    pub ref_delimiter: String,
    pub ref_range_delimiter: String,
    pub keep_tabs: bool,
    pub keep_line_breaks: bool,
}

impl PartialOrd for BomFmtPreset {
    fn partial_cmp(&self, other: &BomFmtPreset) -> Option<Ordering> {
        Some(self.name.cmp(&other.name))
    }
}

impl ParamValue for BomFmtPreset {
    fn from_json(value: &Value) -> Option<BomFmtPreset> {
        let text = |key: &str| value.get(key)?.as_str().map(str::to_string);
        Some(BomFmtPreset {
            name: text("name")?,
            read_only: false,
            field_delimiter: text("field_delimiter")?,
            string_delimiter: text("string_delimiter")?,
            ref_delimiter: text("ref_delimiter")?,
            ref_range_delimiter: text("ref_range_delimiter")?,
            keep_tabs: value.get("keep_tabs")?.as_bool()?,
            keep_line_breaks: value.get("keep_line_breaks")?.as_bool()?,
        })
    }

    fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "field_delimiter": self.field_delimiter,
            "string_delimiter": self.string_delimiter,
            "ref_delimiter": self.ref_delimiter,
            "ref_range_delimiter": self.ref_range_delimiter,
            "keep_tabs": self.keep_tabs,
            "keep_line_breaks": self.keep_line_breaks,
        })
    }
}

impl BomFmtPreset {
    fn built_in(name: &str, field_delimiter: &str, string_delimiter: &str) -> BomFmtPreset {
        BomFmtPreset {
            name: name.to_string(),
            read_only: true,
            field_delimiter: field_delimiter.to_string(),
            string_delimiter: string_delimiter.to_string(),
            ref_delimiter: ",".to_string(),
            ref_range_delimiter: String::new(),
            keep_tabs: false,
            keep_line_breaks: false,
        }
    }

    pub fn csv() -> BomFmtPreset {
        BomFmtPreset::built_in("CSV", ",", "\"")
    }

    pub fn tsv() -> BomFmtPreset {
        BomFmtPreset::built_in("TSV", "\t", "")
    }

    pub fn semicolons() -> BomFmtPreset {
        BomFmtPreset::built_in("Semicolons", ";", "'")
    }

    pub fn built_in_presets() -> Vec<BomFmtPreset> {
        vec![BomFmtPreset::csv(), BomFmtPreset::tsv(), BomFmtPreset::semicolons()]
    }
}
