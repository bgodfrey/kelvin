use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::Deserialize;

use crate::parts::{FileWrite, write_all};

use super::{
    Category, Component, ComponentLibrary, LibraryError, Reference, Status, io, refused,
    table,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    AddDraft(DraftSpec),
    SetCells {
        id: String,
        values: BTreeMap<String, String>,
    },
    SetStatus {
        ids: Vec<String>,
        status: Status,
    },
    SetReferences {
        id: String,
        references: Vec<ReferenceSpec>,
    },
    AddCategory(Category),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DraftSpec {
    pub category: String,
    pub id: String,
    pub value: String,
    #[serde(default)]
    pub description: String,
    pub symbol: String,
    #[serde(default)]
    pub footprint: String,
    #[serde(default)]
    pub datasheet: String,
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
    #[serde(default)]
    pub references: Vec<ReferenceSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReferenceSpec {
    pub manufacturer: String,
    pub mpn: String,
    #[serde(default)]
    pub suppliers: Vec<SupplierSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SupplierSpec {
    pub supplier: String,
    pub sku: String,
    #[serde(default)]
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    pub writes: Vec<PlannedWrite>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedWrite {
    pub path: PathBuf,
    pub old: Option<Vec<u8>>,
    pub new: Vec<u8>,
}

impl Receipt {
    pub fn restore(&self) -> Result<(), LibraryError> {
        for write in &self.writes {
            let now = std::fs::read(&write.path).ok();
            if now.as_ref() != Some(&write.new) {
                return Err(LibraryError::Changed(write.path.clone()));
            }
        }
        let writes: Vec<FileWrite> = self
            .writes
            .iter()
            .filter_map(|write| {
                write.old.as_ref().map(|old| FileWrite {
                    path: write.path.clone(),
                    bytes: old.clone(),
                })
            })
            .collect();
        write_all(&writes).map_err(|error| refused(error.to_string()))?;
        for write in self.writes.iter().filter(|write| write.old.is_none()) {
            std::fs::remove_file(&write.path).map_err(|error| io(&write.path, error))?;
        }
        Ok(())
    }
}

fn component<'a>(library: &'a ComponentLibrary, id: &str) -> Result<&'a Component, LibraryError> {
    library
        .component(id)
        .ok_or_else(|| refused(format!("the library has no component {id:?}")))
}

fn validate_refs(refs: &[ReferenceSpec]) -> Result<(), LibraryError> {
    let mut seen = BTreeSet::new();
    for reference in refs {
        if reference.manufacturer.trim().is_empty() || reference.mpn.trim().is_empty() {
            return Err(refused("a reference needs a manufacturer and an mpn"));
        }
        let mut suppliers = BTreeSet::new();
        for supplier in &reference.suppliers {
            if supplier.supplier.trim().is_empty() || supplier.sku.trim().is_empty() {
                return Err(refused("a supplier needs a name and SKU"));
            }
            if !suppliers.insert((supplier.supplier.to_ascii_lowercase(), supplier.sku.to_ascii_lowercase())) {
                return Err(refused(format!("Repeated supplier {} and SKU {}", supplier.supplier, supplier.sku)));
            }
        }
        if !seen.insert((
            reference.manufacturer.to_ascii_lowercase(),
            reference.mpn.to_ascii_lowercase(),
        )) {
            return Err(refused(format!(
                "repeated reference {} {}",
                reference.manufacturer, reference.mpn
            )));
        }
    }
    Ok(())
}

fn component_texts(
    library: &ComponentLibrary,
    component: &Component,
    changed: &BTreeMap<String, String>,
    status: Option<Status>,
) -> Result<Vec<String>, LibraryError> {
    let table = library
        .component_tables
        .get(&component.category)
        .ok_or_else(|| refused("the category table is missing"))?;
    let names: Vec<&str> = table.rows[0]
        .cells
        .iter()
        .map(|cell| cell.text.as_str())
        .collect();
    let status_text = status.unwrap_or(component.status).to_string();
    let mut values: BTreeMap<String, String> = [
        ("id", component.id.clone()),
        ("status", status_text),
        ("value", component.value.clone()),
        ("description", component.description.clone()),
        ("symbol", component.symbol.clone()),
        ("footprint", component.footprint.clone()),
        ("datasheet", component.datasheet.clone()),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_string(), value))
    .collect();
    for (name, value) in &component.fields {
        values.insert(name.clone(), value.clone());
    }
    for (name, value) in changed {
        if !names.contains(&name.as_str()) {
            return Err(refused(format!(
                "component {} has no column {name:?}",
                component.id
            )));
        }
        values.insert(name.clone(), value.clone());
    }
    if values.get("id").is_some_and(|id| id != &component.id) {
        return Err(refused("set cells cannot change id"));
    }
    if changed.contains_key("status") {
        return Err(refused("Use a status change to approve or retire a component"));
    }
    validate_part(&values["value"], &values["symbol"], &values["footprint"])?;
    Ok(names
        .iter()
        .map(|name| values.get(*name).cloned().unwrap_or_default())
        .collect())
}

fn validate_part(value: &str, symbol: &str, footprint: &str) -> Result<(), LibraryError> {
    if value.trim().is_empty() {
        return Err(refused("A component needs a value"));
    }
    if !super::valid_lib_id(symbol) || (!footprint.is_empty() && !super::valid_lib_id(footprint)) {
        return Err(refused("Use Library:Name for the symbol and for any footprint"));
    }
    Ok(())
}

fn draft_values(library: &ComponentLibrary, spec: &DraftSpec) -> Result<Vec<String>, LibraryError> {
    let category = library
        .category(&spec.category)
        .ok_or_else(|| refused(format!("the library has no category {:?}", spec.category)))?;
    if library.component(&spec.id).is_some() {
        return Err(refused(format!(
            "the library already has a component {:?}",
            spec.id
        )));
    }
    if !super::valid_id(&spec.id) {
        return Err(refused("Use 1 to 64 letters, numbers, periods, underscores or hyphens for the component ID"));
    }
    validate_part(&spec.value, &spec.symbol, &spec.footprint)?;
    for name in spec.fields.keys() {
        if !category.fields.contains(name) {
            return Err(refused(format!(
                "category {} has no field {name:?}",
                category.id
            )));
        }
    }
    let table = library
        .component_tables
        .get(&spec.category)
        .ok_or_else(|| refused("the category table is missing"))?;
    let names: Vec<&str> = table.rows[0]
        .cells
        .iter()
        .map(|cell| cell.text.as_str())
        .collect();
    let mut values = BTreeMap::new();
    values.insert("id".to_string(), spec.id.clone());
    values.insert("status".to_string(), "draft".to_string());
    values.insert("value".to_string(), spec.value.clone());
    values.insert("description".to_string(), spec.description.clone());
    values.insert("symbol".to_string(), spec.symbol.clone());
    values.insert("footprint".to_string(), spec.footprint.clone());
    values.insert("datasheet".to_string(), spec.datasheet.clone());
    for (name, value) in &spec.fields {
        values.insert(name.clone(), value.clone());
    }
    Ok(names
        .iter()
        .map(|name| values.get(*name).cloned().unwrap_or_default())
        .collect())
}

fn reference_writes(
    library: &ComponentLibrary,
    category: &str,
    component_id: &str,
    old: &[Reference],
    new: &[ReferenceSpec],
) -> Result<Vec<FileWrite>, LibraryError> {
    validate_refs(new)?;
    let mut writes = Vec::new();
    let path = library
        .path
        .join("parts")
        .join(category)
        .join("references.csv");
    let existing = library.reference_tables.get(category);
    let mut replacements = Vec::new();
    let mut removals = Vec::new();
    let mut additions = Vec::new();
    let shared = old.len().min(new.len());
    for index in 0..shared {
        replacements.push((
            old[index].row,
            vec![
                component_id.to_string(),
                new[index].manufacturer.clone(),
                new[index].mpn.clone(),
            ],
        ));
    }
    for reference in old.iter().skip(shared) {
        removals.push(reference.row);
    }
    for reference in new.iter().skip(shared) {
        additions.push(vec![
            component_id.to_string(),
            reference.manufacturer.clone(),
            reference.mpn.clone(),
        ]);
    }
    if let Some(table) = existing {
        let bytes = table::rewrite(table, &replacements, &removals, &additions);
        if bytes != table.bytes {
            writes.push(FileWrite { path, bytes });
        }
    } else if !new.is_empty() {
        let mut text = "component,manufacturer,mpn\n".to_string();
        for reference in new {
            text.push_str(&format!(
                "{},{},{}\n",
                escape(&component_id),
                escape(&reference.manufacturer),
                escape(&reference.mpn)
            ));
        }
        writes.push(FileWrite {
            path,
            bytes: text.into_bytes(),
        });
    }
    writes.extend(supplier_writes(library, category, component_id, old, new)?);
    Ok(writes)
}

fn escape(text: &str) -> String {
    String::from_utf8(table::quote(text)).expect("quoting keeps UTF-8")
}

fn supplier_writes(
    library: &ComponentLibrary,
    category: &str,
    component_id: &str,
    old: &[Reference],
    new: &[ReferenceSpec],
) -> Result<Vec<FileWrite>, LibraryError> {
    let shared: BTreeMap<_, _> = library.components.iter()
        .filter(|part| part.category == category && part.id != component_id)
        .flat_map(|part| &part.references)
        .map(|reference| ((&reference.manufacturer, &reference.mpn), &reference.suppliers))
        .collect();
    let mut rows = Vec::new();
    for reference in new {
        let key = (&reference.manufacturer, &reference.mpn);
        if let Some(suppliers) = shared.get(&key) {
            let existing = suppliers.iter().map(|s| (&s.supplier, &s.sku, &s.url));
            let proposed = reference.suppliers.iter().map(|s| (&s.supplier, &s.sku, &s.url));
            if !reference.suppliers.is_empty() && !existing.eq(proposed) {
                return Err(refused(format!("Other components use {} {} with different suppliers", key.0, key.1)));
            }
            continue;
        }
        for supplier in &reference.suppliers {
            rows.push(vec![key.0.clone(), key.1.clone(), supplier.supplier.clone(), supplier.sku.clone(), supplier.url.clone()]);
        }
    }
    let path = library.path.join("parts").join(category).join("suppliers.csv");
    let Some(table) = library.supplier_tables.get(category) else {
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let mut text = "manufacturer,mpn,supplier,sku,url\n".to_string();
        for row in rows {
            text.push_str(&row.iter().map(|cell| escape(cell)).collect::<Vec<_>>().join(","));
            text.push('\n');
        }
        return Ok(vec![FileWrite { path, bytes: text.into_bytes() }]);
    };
    let mut indices = old.iter()
        .filter(|r| !shared.contains_key(&(&r.manufacturer, &r.mpn)))
        .flat_map(|r| r.suppliers.iter().map(|s| s.row))
        .collect::<Vec<_>>();
    indices.sort_unstable();
    indices.dedup();
    let keep = indices.len().min(rows.len());
    let added = rows.split_off(keep);
    let replaced = indices.iter().copied().zip(rows).collect::<Vec<_>>();
    let bytes = table::rewrite(table, &replaced, &indices[keep..], &added);
    Ok(if bytes == table.bytes { Vec::new() } else { vec![FileWrite { path, bytes }] })
}

pub fn plan(library: &ComponentLibrary, edit: Edit) -> Result<Vec<FileWrite>, LibraryError> {
    match edit {
        Edit::SetCells { id, values } => {
            let component = component(library, &id)?;
            if component.status != Status::Draft {
                return Err(refused("Return the component to draft before editing it"));
            }
            let table = library
                .component_tables
                .get(&component.category)
                .ok_or_else(|| refused("the category table is missing"))?;
            let texts = component_texts(library, component, &values, None)?;
            let bytes = table::rewrite(table, &[(component.row, texts)], &[], &[]);
            Ok(if bytes == table.bytes {
                Vec::new()
            } else {
                vec![FileWrite {
                    path: component.file.clone(),
                    bytes,
                }]
            })
        }
        Edit::SetStatus { ids, status } => {
            let mut rows = BTreeMap::new();
            let mut seen = BTreeSet::new();
            for id in &ids {
                let component = component(library, id)?;
                if !seen.insert(&component.id) {
                    return Err(refused(format!("Component {id} was selected twice")));
                }
                if status == Status::Approved {
                    approve_ready(library, component)?;
                }
                let texts = component_texts(library, component, &BTreeMap::new(), Some(status))?;
                rows.entry(&component.category).or_insert_with(Vec::new).push((component.row, texts));
            }
            let mut writes = Vec::new();
            for (category, replacements) in rows {
                let table = library.component_tables.get(category).ok_or_else(|| refused("the category table is missing"))?;
                let bytes = table::rewrite(table, &replacements, &[], &[]);
                if bytes != table.bytes {
                    writes.push(FileWrite { path: table.path.clone(), bytes });
                }
            }
            Ok(writes)
        }
        Edit::AddDraft(spec) => {
            let texts = draft_values(library, &spec)?;
            let table = library
                .component_tables
                .get(&spec.category)
                .ok_or_else(|| refused("the category table is missing"))?;
            let bytes = table::rewrite(table, &[], &[], &[texts]);
            let mut writes = vec![FileWrite {
                path: table.path.clone(),
                bytes,
            }];
            writes.extend(reference_writes(
                library,
                &spec.category,
                &spec.id,
                &[],
                &spec.references,
            )?);
            Ok(writes)
        }
        Edit::SetReferences { id, references } => {
            let component = component(library, &id)?;
            if component.status != Status::Draft {
                return Err(refused("Return the component to draft before editing it"));
            }
            reference_writes(
                library,
                &component.category,
                &component.id,
                &component.references,
                &references,
            )
        }
        Edit::AddCategory(category) => {
            let json_path = library.path.join("library.json");
            let mut categories = library.categories.clone();
            categories.push(category.clone());
            super::validate_header(&json_path, &library.name, &categories)?;
            let mut value: serde_json::Value = serde_json::from_slice(&library.files[&json_path])
                .map_err(|error| io(&json_path, error))?;
            value["categories"]
                .as_array_mut()
                .ok_or_else(|| refused("library.json categories is not an array"))?
                .push(serde_json::to_value(&category).expect("a category serialises"));
            let mut head = "id,status,value,description,symbol,footprint,datasheet".to_string();
            for field in &category.fields {
                head.push(',');
                head.push_str(&escape(field));
            }
            head.push('\n');
            Ok(vec![
                FileWrite {
                    path: json_path,
                    bytes: (serde_json::to_string_pretty(&value).expect("library json serialises")
                        + "\n")
                        .into_bytes(),
                },
                FileWrite {
                    path: library
                        .path
                        .join("parts")
                        .join(&category.id)
                        .join("components.csv"),
                    bytes: head.into_bytes(),
                },
            ])
        }
    }
}

fn approve_ready(library: &ComponentLibrary, component: &Component) -> Result<(), LibraryError> {
    if component.symbol.is_empty() || component.footprint.is_empty() {
        return Err(refused(format!(
            "component {} needs a symbol and a footprint before approval",
            component.id
        )));
    }
    if component.references.is_empty() {
        return Err(refused(format!(
            "component {} needs a reference before approval",
            component.id
        )));
    }
    let mut problems = Vec::new();
    super::check::component_problems(library, component, &mut problems);
    if let Some(problem) = problems.first() {
        return Err(refused(format!(
            "component {} cannot be approved: {}",
            component.id, problem.message
        )));
    }
    Ok(())
}

pub fn commit(library: &ComponentLibrary, writes: Vec<FileWrite>) -> Result<Receipt, LibraryError> {
    let mut planned = Vec::new();
    for write in &writes {
        library.validate_inside(&write.path)?;
        if write
            .path
            .symlink_metadata()
            .is_ok_and(|meta| meta.file_type().is_symlink())
        {
            return Err(refused(format!(
                "{} is a symbolic link",
                write.path.display()
            )));
        }
        let now = match std::fs::read(&write.path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(io(&write.path, error)),
        };
        let before = library.files.get(&write.path).cloned();
        if now != before {
            return Err(LibraryError::Changed(write.path.clone()));
        }
        planned.push(PlannedWrite {
            path: write.path.clone(),
            old: now,
            new: write.bytes.clone(),
        });
    }
    write_all(&writes).map_err(|error| refused(error.to_string()))?;
    Ok(Receipt { writes: planned })
}
