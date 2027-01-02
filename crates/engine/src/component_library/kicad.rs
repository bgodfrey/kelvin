use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde::Serialize;

use super::{ComponentLibrary, LibraryError, Status, io, refused};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExportReport {
    pub database: PathBuf,
    pub sqlite: PathBuf,
    pub tables: usize,
    pub components: usize,
}

fn safe_file_name(name: &str) -> Result<String, LibraryError> {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect();
    if cleaned.is_empty() || cleaned.starts_with('.') {
        return Err(refused("the library name makes no safe export file name"));
    }
    Ok(cleaned)
}

fn own_export(dir: &Path, stem: &str) -> Result<(), LibraryError> {
    if dir.exists() {
        for entry in std::fs::read_dir(dir).map_err(|error| io(dir, error))? {
            let entry = entry.map_err(|error| io(dir, error))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name != format!("{stem}.kicad_dbl") && name != format!("{stem}.sqlite") {
                return Err(refused(format!(
                    "{} holds {}, which is not an earlier export of this library",
                    dir.display(),
                    name
                )));
            }
        }
    }
    Ok(())
}

pub fn export(library: &ComponentLibrary, out: &Path) -> Result<ExportReport, LibraryError> {
    let stem = safe_file_name(&library.name)?;
    std::fs::create_dir_all(out).map_err(|error| io(out, error))?;
    own_export(out, &stem)?;
    let sqlite = out.join(format!("{stem}.sqlite"));
    let database = out.join(format!("{stem}.kicad_dbl"));
    for path in [&sqlite, &database] {
        if path
            .symlink_metadata()
            .is_ok_and(|meta| meta.file_type().is_symlink())
        {
            return Err(refused(format!("{} is a symbolic link", path.display())));
        }
    }
    if sqlite.exists() || database.exists() {
        let previous = std::fs::read(&database).map_err(|error| io(&database, error))?;
        let descriptor: serde_json::Value = serde_json::from_slice(&previous).map_err(|error| io(&database, error))?;
        if descriptor["source"]["connection_string"] != format!("Driver={{SQLite3}};Database=${{CWD}}/{stem}.sqlite")
            || !sqlite.is_file()
        {
            return Err(refused(format!("Choose an empty export folder. {} already contains a database.", out.display())));
        }
    }
    let stage = out.join(format!(".kelvin-{}", crate::kiid::Kiid::random()));
    std::fs::create_dir(&stage).map_err(|error| io(&stage, error))?;
    let result = build_database(library, &stage.join("parts.sqlite"));
    std::fs::remove_dir_all(&stage).map_err(|error| io(&stage, error))?;
    let (bytes, count) = result?;
    let tables = library.categories.iter().map(|category| {
        let fields = category.fields.iter().map(|field| serde_json::json!({"column":field,"name":field,"visible_on_add":false,"visible_in_chooser":true,"show_name":false,"inherit_properties":false})).collect::<Vec<_>>();
        let mut own = vec![
            serde_json::json!({"column":"Component","name":"Component","visible_on_add":false,"visible_in_chooser":true,"show_name":false,"inherit_properties":false}),
            serde_json::json!({"column":"Component Library","name":"Component Library","visible_on_add":false,"visible_in_chooser":false,"show_name":false,"inherit_properties":false}),
            serde_json::json!({"column":"Manufacturer","name":"Manufacturer","visible_on_add":false,"visible_in_chooser":true,"show_name":false,"inherit_properties":false}),
            serde_json::json!({"column":"MPN","name":"MPN","visible_on_add":false,"visible_in_chooser":true,"show_name":false,"inherit_properties":false}),
            serde_json::json!({"column":"Supplier","name":"Supplier","visible_on_add":false,"visible_in_chooser":true,"show_name":false,"inherit_properties":false}),
            serde_json::json!({"column":"Supplier Part","name":"Supplier Part","visible_on_add":false,"visible_in_chooser":true,"show_name":false,"inherit_properties":false}),
        ];
        own.extend(fields);
        serde_json::json!({"name":category.title,"table":category.id,"key":"id","symbols":"Symbols","footprints":"Footprints","properties":{"description":"Description"},"fields":own})
    }).collect::<Vec<_>>();
    let json = serde_json::json!({
        "meta":{"version":1},
        "source":{"connection_string":format!("Driver={{SQLite3}};Database=${{CWD}}/{stem}.sqlite"),"timeout_seconds":2},
        "libraries":tables,
        "cache":{"max_size":256,"max_age":60},
        "globally_unique_keys":true
    });
    let descriptor = serde_json::to_string_pretty(&json).map_err(|error| io(&database, error))? + "\n";
    crate::parts::write_all(&[
        crate::parts::FileWrite { path: sqlite.clone(), bytes },
        crate::parts::FileWrite { path: database.clone(), bytes: descriptor.into_bytes() },
    ]).map_err(|error| io(out, error))?;
    Ok(ExportReport {
        database,
        sqlite,
        tables: library.categories.len(),
        components: count,
    })
}

fn build_database(library: &ComponentLibrary, sqlite: &Path) -> Result<(Vec<u8>, usize), LibraryError> {
    let conn = Connection::open(sqlite).map_err(|error| io(sqlite, error))?;
    conn.execute_batch("BEGIN").map_err(|error| io(sqlite, error))?;
    let mut count = 0;
    for category in &library.categories {
        let mut columns = vec![
            "id".to_string(),
            "Symbols".to_string(),
            "Footprints".to_string(),
            "Value".to_string(),
            "Datasheet".to_string(),
            "Description".to_string(),
            "Component".to_string(),
            "Component Library".to_string(),
            "Manufacturer".to_string(),
            "MPN".to_string(),
            "Supplier".to_string(),
            "Supplier Part".to_string(),
        ];
        columns.extend(category.fields.clone());
        let definitions = columns
            .iter()
            .map(|name| format!("\"{}\" TEXT", name.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join(", ");
        conn.execute(
            &format!(
                "CREATE TABLE \"{}\" ({definitions})",
                category.id.replace('"', "\"\"")
            ),
            [],
        )
        .map_err(|error| io(sqlite, error))?;
        let names = columns
            .iter()
            .map(|name| format!("\"{}\"", name.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join(",");
        let marks = columns.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let mut statement = conn
            .prepare(&format!(
                "INSERT INTO \"{}\" ({names}) VALUES ({marks})",
                category.id.replace('"', "\"\"")
            ))
            .map_err(|error| io(sqlite, error))?;
        for component in library.components.iter().filter(|component| {
            component.category == category.id && component.status == Status::Approved
        }) {
            let reference = component.preferred();
            let supplier = reference.and_then(|reference| reference.suppliers.first());
            let mut values: Vec<String> = vec![
                component.id.clone(),
                component.symbol.clone(),
                component.footprint.clone(),
                component.value.clone(),
                component.datasheet.clone(),
                component.description.clone(),
                component.id.clone(),
                library.name.clone(),
                reference.map_or(String::new(), |r| r.manufacturer.clone()),
                reference.map_or(String::new(), |r| r.mpn.clone()),
                supplier.map_or(String::new(), |s| s.supplier.clone()),
                supplier.map_or(String::new(), |s| s.sku.clone()),
            ];
            for field in &category.fields {
                values.push(component.fields.get(field).cloned().unwrap_or_default());
            }
            statement
                .execute(rusqlite::params_from_iter(values))
                .map_err(|error| io(sqlite, error))?;
            count += 1;
        }
    }
    conn.execute_batch("COMMIT").map_err(|error| io(sqlite, error))?;
    conn.close().map_err(|(_, error)| io(sqlite, error))?;
    let bytes = std::fs::read(sqlite).map_err(|error| io(sqlite, error))?;
    Ok((bytes, count))
}
