use std::collections::BTreeMap;

use serde::Serialize;

use super::ComponentLibrary;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FieldChange {
    pub field: String,
    pub old: String,
    pub new: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ComponentChange {
    pub id: String,
    pub state: String,
    pub changes: Vec<FieldChange>,
}

fn flat(library: &ComponentLibrary) -> BTreeMap<String, BTreeMap<String, String>> {
    library
        .components
        .iter()
        .map(|component| {
            let mut fields = BTreeMap::new();
            fields.insert("id".to_string(), component.id.clone());
            fields.insert("category".to_string(), component.category.clone());
            fields.insert("status".to_string(), component.status.to_string());
            fields.insert("value".to_string(), component.value.clone());
            fields.insert("description".to_string(), component.description.clone());
            fields.insert("symbol".to_string(), component.symbol.clone());
            fields.insert("footprint".to_string(), component.footprint.clone());
            fields.insert("datasheet".to_string(), component.datasheet.clone());
            fields.extend(component.fields.clone());
            for (index, reference) in component.references.iter().enumerate() {
                fields.insert(
                    format!("reference.{index}.manufacturer"),
                    reference.manufacturer.clone(),
                );
                fields.insert(format!("reference.{index}.mpn"), reference.mpn.clone());
                for (at, supplier) in reference.suppliers.iter().enumerate() {
                    fields.insert(
                        format!("reference.{index}.supplier.{at}.supplier"),
                        supplier.supplier.clone(),
                    );
                    fields.insert(
                        format!("reference.{index}.supplier.{at}.sku"),
                        supplier.sku.clone(),
                    );
                    fields.insert(
                        format!("reference.{index}.supplier.{at}.url"),
                        supplier.url.clone(),
                    );
                }
            }
            (component.id.to_ascii_lowercase(), fields)
        })
        .collect()
}

pub fn changes(old: &ComponentLibrary, new: &ComponentLibrary) -> Vec<ComponentChange> {
    let old = flat(old);
    let new = flat(new);
    let mut out = Vec::new();
    for (id, fields) in &new {
        match old.get(id) {
            None => out.push(ComponentChange {
                id: fields["id"].clone(),
                state: "added".to_string(),
                changes: Vec::new(),
            }),
            Some(before) => {
                let mut names: Vec<&String> = before.keys().chain(fields.keys()).collect();
                names.sort();
                names.dedup();
                let changes = names
                    .into_iter()
                    .filter_map(|name| {
                        let a = before.get(name).cloned().unwrap_or_default();
                        let b = fields.get(name).cloned().unwrap_or_default();
                        (a != b).then(|| FieldChange {
                            field: name.clone(),
                            old: a,
                            new: b,
                        })
                    })
                    .collect::<Vec<_>>();
                if !changes.is_empty() {
                    out.push(ComponentChange {
                        id: fields["id"].clone(),
                        state: "changed".to_string(),
                        changes,
                    });
                }
            }
        }
    }
    for id in old.keys().filter(|id| !new.contains_key(*id)) {
        out.push(ComponentChange {
            id: old[id]["id"].clone(),
            state: "removed".to_string(),
            changes: Vec::new(),
        });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}
