use std::path::{Path, PathBuf};

use super::{LIBRARY_NICKNAME, PartError, suffixed_name};
use crate::atomic_file::write as atomic_write;
use crate::core::pcb_item::BoardItem;
use crate::project::backup::sha256_hex;
use crate::project::library_table::{LibraryTable, LibraryTableRow, LibraryTableType};
use crate::pcb::footprint::{Footprint, LibId};
use crate::pcb::{parse_footprint, write_footprint};
use crate::sch::field::FieldId;
use crate::sch::lib_symbol::{LibSymbol, SymbolLib};
use crate::sch::{parse_symbol_lib, write_symbol_lib};

const TABLE_DESCRIPTION: &str = "Parts imported or created in Kelvin";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartLibrary {
    pub project_dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileWrite {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Written {
    Added,
    Replaced,
    Kept,
}

fn failed(path: &Path, message: impl ToString) -> PartError {
    PartError::Library { path: path.to_path_buf(), message: message.to_string() }
}

pub fn write_all(writes: &[FileWrite]) -> Result<Vec<PathBuf>, PartError> {
    let mut created: Vec<PathBuf> = Vec::new();
    let mut done: Vec<(&Path, Option<Vec<u8>>)> = Vec::new();
    let mut apply = || -> Result<(), PartError> {
        for write in writes {
            if let Some(parent) = write.path.parent() {
                let missing: Vec<&Path> = parent.ancestors().take_while(|dir| !dir.as_os_str().is_empty() && !dir.exists()).collect();
                created.extend(missing.iter().rev().map(|dir| dir.to_path_buf()));
                std::fs::create_dir_all(parent).map_err(|error| failed(parent, error))?;
            }
            let before = match std::fs::read(&write.path) {
                Ok(bytes) => Some(bytes),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(error) => return Err(failed(&write.path, error)),
            };
            atomic_write(&write.path, &write.bytes).map_err(|error| failed(&write.path, error))?;
            done.push((&write.path, before));
        }
        Ok(())
    };
    let outcome = apply();
    if let Err(error) = outcome {
        for (path, before) in done.into_iter().rev() {
            let _ = match before {
                Some(bytes) => atomic_write(path, &bytes),
                None => std::fs::remove_file(path),
            };
        }
        for dir in created.into_iter().rev() {
            let _ = std::fs::remove_dir(dir);
        }
        return Err(error);
    }
    Ok(writes.iter().map(|write| write.path.clone()).collect())
}

pub fn identity(symbol: &LibSymbol) -> &str {
    ["LCSC", "PartReel", "MPN"].iter().find_map(|name| symbol.field_by_name(name).map(|field| field.text.text.as_str()).filter(|text| !text.is_empty())).unwrap_or("")
}

fn land_pattern(footprint: &Footprint) -> Vec<(String, i32, i32, i32, i32, i32, i32)> {
    let mut pads: Vec<(String, i32, i32, i32, i32, i32, i32)> = footprint
        .pads
        .iter()
        .map(|pad| {
            let size = pad.size(crate::pcb::layer::F_CU);
            let drill = pad.padstack.drill.size;
            (pad.number.clone(), pad.pos.x, pad.pos.y, size.x, size.y, drill.x, drill.y)
        })
        .collect();
    pads.sort();
    pads
}

impl PartLibrary {
    pub fn open(path: &Path) -> Result<PartLibrary, PartError> {
        let dir = if path.is_file() { path.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(Path::new(".")) } else { path };
        let has_project = std::fs::read_dir(dir)
            .map_err(|_| PartError::NoProject(dir.to_path_buf()))?
            .filter_map(Result::ok)
            .any(|entry| entry.path().extension().is_some_and(|extension| extension == "kicad_pro"));
        if !has_project {
            return Err(PartError::NoProject(dir.to_path_buf()));
        }
        let dir = std::path::absolute(dir).map_err(|error| failed(dir, error))?;
        Ok(PartLibrary { project_dir: dir })
    }

    pub fn symbol_file(&self) -> PathBuf {
        self.project_dir.join("libs").join(format!("{LIBRARY_NICKNAME}.kicad_sym"))
    }

    pub fn footprint_dir(&self) -> PathBuf {
        self.project_dir.join("libs").join(format!("{LIBRARY_NICKNAME}.pretty"))
    }

    pub fn model_dir(&self) -> PathBuf {
        self.project_dir.join("libs").join(format!("{LIBRARY_NICKNAME}.3dshapes"))
    }

    pub fn model_uri(file: &str) -> String {
        format!("${{KIPRJMOD}}/libs/{LIBRARY_NICKNAME}.3dshapes/{file}")
    }

    pub fn symbols(&self) -> Result<SymbolLib, PartError> {
        let path = self.symbol_file();
        if !path.is_file() {
            return Ok(SymbolLib { version: crate::backplane::symbol_lib_file_version(), generator_version: crate::backplane::generator_version().to_string(), symbols: Vec::new(), kicad11: None });
        }
        let text = std::fs::read_to_string(&path).map_err(|error| failed(&path, error))?;
        parse_symbol_lib(&text).map_err(|error| failed(&path, error))
    }

    pub fn symbol_for(&self, identity_text: &str) -> Result<Option<LibSymbol>, PartError> {
        Ok(self.symbols()?.symbols.into_iter().find(|symbol| !identity_text.is_empty() && identity(symbol) == identity_text))
    }

    pub fn footprint(&self, name: &str) -> Option<Footprint> {
        let text = std::fs::read_to_string(self.footprint_dir().join(format!("{name}.kicad_mod"))).ok()?;
        parse_footprint(&text).ok()
    }

    fn used_by_another(&self, footprint_name: &str, owner: &str) -> bool {
        let wanted = format!("{LIBRARY_NICKNAME}:{footprint_name}");
        self.symbols().is_ok_and(|library| {
            library.symbols.iter().any(|symbol| identity(symbol) != owner && symbol.field(FieldId::Footprint).is_some_and(|field| field.text.text == wanted))
        })
    }

    pub fn free_footprint_name(&self, footprint: &Footprint, suffix: &str, owner: &str, replace: bool) -> (String, Written) {
        let wanted = footprint.fpid.item.clone();
        let candidates = std::iter::once(wanted.clone())
            .chain(std::iter::once(suffixed_name(&wanted, suffix)))
            .chain((2..100).map(|index| suffixed_name(&wanted, &format!("{suffix}_{index}"))));
        for name in candidates {
            if !self.footprint_dir().join(format!("{name}.kicad_mod")).exists() {
                return (name, Written::Added);
            }
            if replace && !self.used_by_another(&name, owner) {
                return (name, Written::Replaced);
            }
            if self.footprint(&name).is_some_and(|existing| land_pattern(&existing) == land_pattern(footprint)) {
                return (name, if replace { Written::Replaced } else { Written::Kept });
            }
        }
        (suffixed_name(&wanted, &format!("{suffix}_new")), Written::Added)
    }

    pub fn footprint_write(&self, footprint: &Footprint, name: &str) -> Result<FileWrite, PartError> {
        let mut named = footprint.clone();
        named.fpid = LibId { library: String::new(), item: name.to_string() };
        let path = self.footprint_dir().join(format!("{name}.kicad_mod"));
        let item = BoardItem::Footprint(named);
        if let Some(why) = crate::kicad11::refuse_in_kicad10(&item, || footprint.kicad11.is_some()) {
            return Err(failed(&path, why));
        }
        let BoardItem::Footprint(named) = item else { unreachable!("the item was built as a footprint") };
        Ok(FileWrite { path, bytes: write_footprint(&named).into_bytes() })
    }

    pub fn free_symbol_name(&self, symbol: &LibSymbol) -> Result<(String, Option<LibSymbol>), PartError> {
        let library = self.symbols()?;
        let mine = identity(symbol);
        if let Some(existing) = library.symbols.iter().find(|existing| !mine.is_empty() && identity(existing) == mine) {
            return Ok((existing.name.clone(), Some(existing.clone())));
        }
        let wanted = symbol.name.clone();
        let candidates = std::iter::once(wanted.clone())
            .chain(std::iter::once(format!("{wanted}_{mine}")))
            .chain((2..1000).map(|index| format!("{wanted}_{index}")));
        for name in candidates {
            match library.symbol(&name) {
                None => return Ok((name, None)),
                Some(existing) if identity(existing) == mine => return Ok((name, Some(existing.clone()))),
                Some(_) => {}
            }
        }
        Err(failed(&self.symbol_file(), format!("no free name for the symbol {wanted}")))
    }

    pub fn symbol_write(&self, symbol: LibSymbol) -> Result<FileWrite, PartError> {
        let path = self.symbol_file();
        let mut library = self.symbols()?;
        if let Some(why) = crate::kicad11::refuse_in_kicad10_library(&library, &symbol) {
            return Err(failed(&path, why));
        }
        match library.symbols.iter_mut().find(|existing| existing.name == symbol.name) {
            Some(existing) => *existing = symbol,
            None => library.symbols.push(symbol),
        }
        Ok(FileWrite { path, bytes: write_symbol_lib(&library).into_bytes() })
    }

    pub fn model_file(&self, title: &str, bytes: &[u8]) -> Result<(String, Option<FileWrite>), PartError> {
        self.model_file_as(title, "step", bytes)
    }

    pub fn model_file_as(&self, title: &str, extension: &str, bytes: &[u8]) -> Result<(String, Option<FileWrite>), PartError> {
        let digest = sha256_hex(bytes);
        let short: String = digest.chars().take(8).collect();
        let tails = [short.clone(), digest].into_iter().chain((2..100).map(|index| format!("{short}-{index}")));
        for tail in tails {
            let file = format!("{}.{extension}", suffixed_name(title, &tail));
            let path = self.model_dir().join(&file);
            match std::fs::read(&path) {
                Ok(existing) if existing == bytes => return Ok((file, None)),
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok((file, Some(FileWrite { path, bytes: bytes.to_vec() }))),
                Err(error) => return Err(failed(&path, error)),
            }
        }
        Err(failed(&self.model_dir(), format!("no free name for the 3D model {title}")))
    }

    pub fn table_writes(&self) -> Result<Vec<FileWrite>, PartError> {
        let rows = [
            ("sym-lib-table", LibraryTableType::Symbol, format!("${{KIPRJMOD}}/libs/{LIBRARY_NICKNAME}.kicad_sym")),
            ("fp-lib-table", LibraryTableType::Footprint, format!("${{KIPRJMOD}}/libs/{LIBRARY_NICKNAME}.pretty")),
        ];
        let mut writes = Vec::new();
        for (file, kind, uri) in rows {
            let path = self.project_dir.join(file);
            let mut table = if path.is_file() {
                LibraryTable::read(&path, kind).map_err(|error| failed(&path, error))?
            } else {
                LibraryTable { table_type: kind, version: None, rows: Vec::new() }
            };
            match table.row(LIBRARY_NICKNAME) {
                Some(row) if row.uri == uri => continue,
                Some(row) => {
                    return Err(failed(&path, format!("the library name {LIBRARY_NICKNAME} already points to {}; rename that row", row.uri)));
                }
                None => {}
            }
            table.rows.push(LibraryTableRow {
                nickname: LIBRARY_NICKNAME.to_string(),
                library_type: "KiCad".to_string(),
                uri,
                description: TABLE_DESCRIPTION.to_string(),
                ..LibraryTableRow::default()
            });
            writes.push(FileWrite { path, bytes: table.write().into_bytes() });
        }
        Ok(writes)
    }

    pub fn check_tables(&self) -> Result<(), PartError> {
        for (file, kind, tail) in [("sym-lib-table", LibraryTableType::Symbol, "kicad_sym"), ("fp-lib-table", LibraryTableType::Footprint, "pretty")] {
            let path = self.project_dir.join(file);
            if !path.is_file() {
                continue;
            }
            let table = LibraryTable::read(&path, kind).map_err(|error| failed(&path, error))?;
            let uri = format!("${{KIPRJMOD}}/libs/{LIBRARY_NICKNAME}.{tail}");
            if let Some(row) = table.row(LIBRARY_NICKNAME).filter(|row| row.uri != uri) {
                return Err(failed(&path, format!("the library name {LIBRARY_NICKNAME} already points to {}; rename that row", row.uri)));
            }
        }
        Ok(())
    }
}
