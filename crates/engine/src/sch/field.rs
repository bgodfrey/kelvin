// Port of KiCad 10.0.8 eeschema/sch_field.cpp, common/template_fieldnames.cpp and the drawing.field_names parameter
// of eeschema/schematic_settings.cpp.

use serde_json::Value;

use super::common::EdaText;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FieldId {
    User,
    Reference,
    Value,
    Footprint,
    Datasheet,
    Description,
    IntersheetRefs,
    SheetName,
    SheetFilename,
    SheetUser,
}

pub const MANDATORY_FIELDS: [FieldId; 5] =
    [FieldId::Reference, FieldId::Value, FieldId::Footprint, FieldId::Datasheet, FieldId::Description];
pub const SHEET_MANDATORY_FIELDS: [FieldId; 2] = [FieldId::SheetName, FieldId::SheetFilename];
pub const GLOBALLABEL_MANDATORY_FIELDS: [FieldId; 1] = [FieldId::IntersheetRefs];

pub fn field_names_are_duplicates_in(lhs: &str, rhs: &str, mandatory: &[FieldId]) -> bool {
    if lhs == rhs {
        return true;
    }
    if lhs.to_lowercase() != rhs.to_lowercase() {
        return false;
    }
    mandatory.iter().any(|id| id.canonical_name().to_lowercase() == lhs.to_lowercase())
}

pub fn field_names_are_duplicates(lhs: &str, rhs: &str) -> bool {
    field_names_are_duplicates_in(lhs, rhs, &MANDATORY_FIELDS)
}

impl FieldId {
    pub fn canonical_name(self) -> String {
        match self {
            FieldId::Reference => "Reference".to_string(),
            FieldId::Value => "Value".to_string(),
            FieldId::Footprint => "Footprint".to_string(),
            FieldId::Datasheet => "Datasheet".to_string(),
            FieldId::Description => "Description".to_string(),
            FieldId::SheetName => "Sheetname".to_string(),
            FieldId::SheetFilename => "Sheetfile".to_string(),
            FieldId::IntersheetRefs => "Intersheetrefs".to_string(),
            FieldId::User | FieldId::SheetUser => "Field42".to_string(),
        }
    }

    pub fn is_mandatory(self) -> bool {
        !matches!(self, FieldId::User | FieldId::SheetUser)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldParent {
    LibSymbol,
    Symbol,
    Sheet,
    Label,
    GlobalLabel,
}

pub fn symbol_field_item_id(symbol: crate::kiid::Kiid, index: usize) -> crate::kiid::Kiid {
    crate::kiid::Kiid::from_name(&format!("{symbol}/field/{index}"))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub id: FieldId,
    pub ordinal: i32,
    pub name: String,
    pub text: EdaText,
    pub show_name: bool,
    pub can_autoplace: bool,
    pub private: bool,
    pub generated: bool,
}

impl Field {
    pub fn new(id: FieldId, name: &str, ordinal: i32) -> Field {
        let mut field = Field {
            id,
            ordinal,
            name: String::new(),
            text: EdaText::new(""),
            show_name: false,
            can_autoplace: true,
            private: false,
            generated: false,
        };
        field.set_name(&if name.is_empty() { id.canonical_name() } else { name.to_string() });
        field
    }

    pub fn set_name(&mut self, name: &str) {
        self.name = name.to_string();
        self.generated = is_generated_field(name);
        if self.generated {
            self.text.text = name.to_string();
        }
    }

    pub fn set_text(&mut self, text: &str) {
        if self.generated {
            return;
        }
        self.text.text = if self.id.is_mandatory() { strip_whitespace(text).to_string() } else { text.to_string() };
    }

    pub fn ordinal(&self) -> i32 {
        if self.id.is_mandatory() { self.id as i32 } else { self.ordinal }
    }

    pub fn canonical_name(&self, parent: FieldParent) -> String {
        if matches!(parent, FieldParent::Label | FieldParent::GlobalLabel) && is_netclass_label_field_name(&self.name) {
            return "Netclass".to_string();
        }
        if self.id.is_mandatory() { self.id.canonical_name() } else { self.name.clone() }
    }

    pub fn display_name(&self) -> String {
        if self.id.is_mandatory() {
            self.id.canonical_name()
        } else if self.name.is_empty() {
            format!("Field{}", self.ordinal)
        } else {
            self.name.clone()
        }
    }
}

pub fn is_generated_field(name: &str) -> bool {
    name.strip_prefix("${")
        .and_then(|rest| rest.strip_suffix('}'))
        .is_some_and(|inner| inner.chars().all(|c| c.is_alphanumeric() || c == '_'))
}

pub fn strip_whitespace(text: &str) -> &str {
    text.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c'))
}

pub fn is_netclass_label_field_name(name: &str) -> bool {
    const TRANSLATIONS: [&str; 39] = [
        "Net Class",
        "صنف الشبكة",
        "Верига Клас",
        "Classe de xarxa",
        "Třídy spojů",
        "Netklasse",
        "Netzklasse",
        "Κλάση Δικτύου",
        "Clase de red",
        "Ühendusniidiklass",
        "Verkkoluokka",
        "Classe d'Equipot",
        "מחלקת רשת",
        "नेट क्लास",
        "Hálózatosztály",
        "Kelas Net",
        "Netclass",
        "ネットクラス",
        "ქსელის კლასი",
        "네트 클래스",
        "Grandinių klasė",
        "Tīklu klase",
        "Nettklasse",
        "Klasy sieci",
        "Classes da rede",
        "Classe de Rede",
        "Класс цепей",
        "Triedy spojov",
        "Razred vozlišča",
        "Класа везе",
        "Nätklass",
        "நிகர வகுப்பு",
        "నెట్ క్లాస్",
        "เน็ตคลาส",
        "Ağ Sınıfı",
        "Клас зв'язків",
        "Lớp mạng",
        "网络类",
        "網路類",
    ];
    name == "Netclass" || TRANSLATIONS.contains(&name)
}

pub fn next_field_ordinal(fields: &[Field]) -> i32 {
    fields.iter().map(|field| field.ordinal() + 1).fold(42, i32::max)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateField {
    pub name: String,
    pub visible: bool,
    pub url: bool,
}

pub fn add_template_field_name(templates: &mut Vec<TemplateField>, field: TemplateField) {
    if MANDATORY_FIELDS.iter().any(|id| id.canonical_name().to_lowercase() == field.name.to_lowercase()) {
        return;
    }
    match templates.iter_mut().find(|existing| existing.name == field.name) {
        Some(template) => *template = field,
        None => templates.push(field),
    }
}

pub fn template_fields(json: Option<&Value>) -> Vec<TemplateField> {
    let mut templates = Vec::new();
    for entry in json.and_then(Value::as_array).into_iter().flatten() {
        let (Some(name), Some(url), Some(visible)) =
            (entry.get("name").and_then(Value::as_str), entry.get("url").and_then(Value::as_bool), entry.get("visible").and_then(Value::as_bool))
        else {
            continue;
        };
        add_template_field_name(&mut templates, TemplateField { name: name.to_string(), visible, url });
    }
    templates
}

pub fn parse_global_templates(text: &str) -> Vec<TemplateField> {
    use crate::sexpr::{Node, parse};
    let mut templates = Vec::new();
    let Ok(root) = parse(text) else { return templates };
    if root.name() != "templatefields" {
        return templates;
    }
    for field in root.children().filter(|list| list.name() == "field") {
        let Some(name) = field.child("name").and_then(|list| list.atom(0)).map(|atom| atom.text().into_owned()) else { continue };
        let flag = |token: &str| field.args().iter().any(|node| matches!(node, Node::Atom(atom) if !atom.quoted && atom.raw == token));
        if !name.is_empty() {
            add_template_field_name(&mut templates, TemplateField { name, visible: flag("visible"), url: flag("url") });
        }
    }
    templates
}

pub fn format_global_templates(templates: &[TemplateField]) -> String {
    let mut out = String::from("(templatefields");
    for field in templates.iter().filter(|field| !field.name.is_empty()) {
        out.push_str(&format!("(field (name {})", crate::pcb::out::quote(&field.name)));
        if field.visible {
            out.push_str(" visible");
        }
        if field.url {
            out.push_str(" url");
        }
        out.push(')');
    }
    out.push(')');
    out.replace("  ", " ")
}

pub fn resolve_templates(project: Vec<(String, bool)>, globals: &[(String, bool)]) -> Vec<(String, bool)> {
    let kept: Vec<(String, bool)> = globals.iter().filter(|(name, _)| project.iter().all(|(project_name, _)| project_name != name)).cloned().collect();
    let mut resolved = project;
    resolved.extend(kept);
    resolved
}

pub fn template_field_names(json: Option<&Value>) -> Vec<(String, bool)> {
    template_fields(json).into_iter().map(|field| (field.name, field.visible)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template(name: &str) -> TemplateField {
        TemplateField { name: name.to_string(), visible: false, url: false }
    }

    #[test]
    fn the_global_templates_format_as_kicad_writes_them_and_read_back() {
        let templates = vec![TemplateField { name: "Manufacturer".to_string(), visible: true, url: false }, TemplateField { name: "Link \"x\"".to_string(), visible: false, url: true }, template("MPN")];
        let text = format_global_templates(&templates);
        assert_eq!(text, "(templatefields(field (name \"Manufacturer\") visible)(field (name \"Link \\\"x\\\"\") url)(field (name \"MPN\")))");
        assert_eq!(parse_global_templates(&text), templates);
        assert_eq!(parse_global_templates("(templatefields (field (name Value) visible)(field (name \"Old\")(value \"x\") url))"), vec![TemplateField { name: "Old".to_string(), visible: false, url: true }], "a mandatory name is rejected and an older value is skipped");
        assert!(parse_global_templates("").is_empty());
    }

    #[test]
    fn a_project_template_hides_the_global_template_of_the_same_name_and_the_others_follow() {
        let project = vec![("Manufacturer".to_string(), true), ("MPN".to_string(), false)];
        let globals = [("MPN".to_string(), true), ("Link".to_string(), false)];
        assert_eq!(resolve_templates(project, &globals), [("Manufacturer".to_string(), true), ("MPN".to_string(), false), ("Link".to_string(), false)]);
    }

    fn has_template(templates: &[TemplateField], name: &str) -> bool {
        templates.iter().any(|template| template.name == name)
    }

    #[test]
    fn field_name_duplicate_cases() {
        let cases: [(&str, fn()); 3] = [
            ("mandatory_fields_are_case_insensitive_and_user_fields_are_not", || {
                for (lhs, rhs) in [("Value", "VALUE"), ("VALUE", "value"), ("Reference", "REFERENCE"), ("Footprint", "footprint"), ("Datasheet", "DATASHEET"), ("Description", "DESCRIPTION")] {
                    assert!(field_names_are_duplicates(lhs, rhs), "{lhs} {rhs}");
                }
                for (lhs, rhs) in [("Manufacturer", "MANUFACTURER"), ("MPN", "mpn"), ("Supplier", "supplier")] {
                    assert!(!field_names_are_duplicates(lhs, rhs), "{lhs} {rhs}");
                }
            }),
            ("identical_names_match_and_different_or_resembling_names_do_not", || {
                for (lhs, rhs) in [("Manufacturer", "Manufacturer"), ("Value", "Value"), ("", "")] {
                    assert!(field_names_are_duplicates(lhs, rhs));
                }
                for (lhs, rhs) in [("Manufacturer", "Supplier"), ("MPN", "Description"), ("Value", "MyValue"), ("VALUE", "ValueAdded")] {
                    assert!(!field_names_are_duplicates(lhs, rhs), "{lhs} {rhs}");
                }
            }),
            ("the_mandatory_set_of_a_sheet_a_global_label_or_nothing_decides_which_names_fold", || {
                assert!(field_names_are_duplicates_in("Sheetname", "SHEETNAME", &SHEET_MANDATORY_FIELDS));
                assert!(field_names_are_duplicates_in("Sheetfile", "SHEETFILE", &SHEET_MANDATORY_FIELDS));
                assert!(!field_names_are_duplicates_in("Value", "VALUE", &SHEET_MANDATORY_FIELDS));
                assert!(field_names_are_duplicates_in("Intersheetrefs", "INTERSHEETREFS", &GLOBALLABEL_MANDATORY_FIELDS));
                assert!(!field_names_are_duplicates_in("Value", "VALUE", &GLOBALLABEL_MANDATORY_FIELDS));
                assert!(!field_names_are_duplicates_in("Value", "VALUE", &[]));
                assert!(!field_names_are_duplicates_in("Manufacturer", "MANUFACTURER", &[]));
                assert!(field_names_are_duplicates_in("Same", "Same", &[]));
            }),
        ];
        crate::test_ref::run_cases(&cases);
    }

    #[test]
    fn a_template_that_differs_from_a_mandatory_name_only_in_case_is_rejected_and_user_case_variants_stay() {
        let mut templates = Vec::new();
        add_template_field_name(&mut templates, template("VALUE"));
        add_template_field_name(&mut templates, template("reference"));
        assert!(!has_template(&templates, "VALUE") && !has_template(&templates, "reference"));
        add_template_field_name(&mut templates, template("Manufacturer"));
        add_template_field_name(&mut templates, template("MANUFACTURER"));
        assert!(has_template(&templates, "Manufacturer") && has_template(&templates, "MANUFACTURER"));
        assert_eq!(templates.len(), 2);
    }
}
