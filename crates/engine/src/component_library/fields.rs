use crate::sch::field::FieldId;

pub const COMPONENT: &str = "Component";
pub const COMPONENT_LIBRARY: &str = "Component Library";
pub const MANUFACTURER: &str = "Manufacturer";
pub const MPN: &str = "MPN";
pub const SUPPLIER: &str = "Supplier";
pub const SUPPLIER_PART: &str = "Supplier Part";

pub fn validate_category_field(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("a category field is empty".to_string());
    }
    if name
        .chars()
        .any(|c| c.is_control() || matches!(c, '$' | '{' | '}'))
    {
        return Err(format!(
            "category field {name:?} holds $, braces or a control character"
        ));
    }
    let mandatory = [
        FieldId::Reference,
        FieldId::Value,
        FieldId::Footprint,
        FieldId::Datasheet,
        FieldId::Description,
    ]
    .iter()
    .any(|id| id.canonical_name().eq_ignore_ascii_case(name));
    let own = [
        COMPONENT,
        COMPONENT_LIBRARY,
        MANUFACTURER,
        MPN,
        SUPPLIER,
        SUPPLIER_PART,
    ]
    .iter()
    .any(|reserved| reserved.eq_ignore_ascii_case(name));
    if mandatory || own || ["id", "category", "status", "symbol", "Symbols", "Footprints"].iter().any(|key| key.eq_ignore_ascii_case(name)) {
        return Err(format!("category field {name:?} is reserved"));
    }
    Ok(())
}
