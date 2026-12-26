use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::check::{Verification, read_library_footprint, verify};
use super::{FileWrite, LIBRARY_NICKNAME, PartError, PartLibrary, file_safe_name, write_all};
use crate::import::{eagle, easyeda, kicad_legacy};
use crate::import::common::wx_log::WxLog;
use crate::pcb::footprint::{Footprint, Model3d};
use crate::project::zip::{ZipEntry, entries, read};
use crate::sch::field::{Field, FieldId};
use crate::sch::legacy_lib::LegacyLibCache;
use crate::sch::lib_symbol::{LibSymbol, SymbolLib};
use crate::sch::{GENERATOR_VERSION, SEXPR_SYMBOL_LIB_FILE_VERSION, parse_symbol_lib, write_symbol_lib};

const ZIP_BYTES: u64 = 200 << 20;
const ENTRIES: usize = 4000;
const UNPACKED_BYTES: u64 = 500 << 20;
const FILE_BYTES: u64 = 100 << 20;
const PART_FILES: usize = 400;
const PER_LIBRARY: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Format {
    KiCad,
    Legacy,
    Eagle,
    EasyEda,
}

#[derive(Default)]
pub struct Archive {
    symbols: Vec<(Format, LibSymbol)>,
    footprints: Vec<(Format, Footprint)>,
    models: Vec<(String, Vec<u8>)>,
    unread: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Found {
    pub name: String,
    pub symbol: bool,
    pub footprint: Option<String>,
    pub other_footprints: Vec<String>,
    pub model: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pick {
    pub part: Option<String>,
    pub footprint: Option<String>,
    pub name: Option<String>,
    pub replace: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ArchiveReport {
    pub name: String,
    pub symbol_id: Option<String>,
    pub footprint_id: Option<String>,
    pub model: Option<String>,
    pub already_present: bool,
    pub units: i32,
    pub verification: Option<Verification>,
    pub notes: Vec<String>,
    pub written: Vec<PathBuf>,
}

pub struct PlannedArchive {
    pub report: ArchiveReport,
    pub writes: Vec<FileWrite>,
}

fn refused(message: impl Into<String>) -> PartError {
    PartError::Archive(message.into())
}

fn unsafe_name(name: &str) -> bool {
    name.starts_with('/') || name.as_bytes().get(1) == Some(&b':') || name.split('/').any(|part| part == "..") || name.contains('\0')
}

fn extension(name: &str) -> String {
    name.rsplit_once('.').map_or_else(String::new, |(_, tail)| tail.to_ascii_lowercase())
}

fn stem(name: &str) -> &str {
    let file = name.rsplit('/').next().unwrap_or(name);
    file.rsplit_once('.').map_or(file, |(head, _)| head)
}

fn part_files(bytes: &[u8]) -> Result<Vec<ZipEntry>, PartError> {
    let list = entries(bytes).map_err(|error| refused(format!("Kelvin cannot read this file as a ZIP: {error}")))?;
    if list.len() > ENTRIES {
        return Err(refused(format!("the ZIP holds {} files; Kelvin reads at most {ENTRIES}", list.len())));
    }
    if list.iter().try_fold(0u64, |sum, entry| sum.checked_add(entry.size)).is_none_or(|sum| sum > UNPACKED_BYTES) {
        return Err(refused("the ZIP unpacks to more than 500 MB, so Kelvin does not open it"));
    }
    if let Some(entry) = list.iter().find(|entry| unsafe_name(&entry.name)) {
        return Err(refused(format!("the ZIP names a file outside its own folder ({:?}), so Kelvin does not open it", entry.name)));
    }
    if let Some(entry) = list.iter().find(|entry| entry.is_link()) {
        return Err(refused(format!("the ZIP holds a link ({:?}), so Kelvin does not open it", entry.name)));
    }
    let wanted: Vec<ZipEntry> = list
        .into_iter()
        .filter(|entry| !entry.is_dir() && !entry.name.starts_with("__MACOSX/") && !entry.name.rsplit('/').next().is_some_and(|file| file.starts_with("._")))
        .filter(|entry| matches!(extension(&entry.name).as_str(), "kicad_sym" | "kicad_mod" | "lib" | "dcm" | "mod" | "lbr" | "json" | "step" | "stp"))
        .collect();
    if wanted.len() > PART_FILES {
        return Err(refused(format!("the ZIP holds {} part files; Kelvin reads at most {PART_FILES}", wanted.len())));
    }
    if let Some(entry) = wanted.iter().find(|entry| entry.size > FILE_BYTES) {
        return Err(refused(format!("{:?} in the ZIP is larger than 100 MB", entry.name)));
    }
    Ok(wanted)
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Scratch, PartError> {
        let dir = std::env::temp_dir().join(format!("kelvin-part-{:016x}", RandomState::new().hash_one(std::process::id())));
        std::fs::create_dir(&dir).map_err(|error| PartError::Library { path: dir.clone(), message: error.to_string() })?;
        Ok(Scratch(dir))
    }

    fn file(&self, name: &str, data: &[u8]) -> Result<PathBuf, PartError> {
        let path = self.0.join(name);
        std::fs::write(&path, data).map_err(|error| PartError::Library { path: path.clone(), message: error.to_string() })?;
        Ok(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn read_archive(path: &Path) -> Result<Archive, PartError> {
    let shown = |error: std::io::Error| PartError::Library { path: path.to_path_buf(), message: error.to_string() };
    if std::fs::metadata(path).map_err(shown)?.len() > ZIP_BYTES {
        return Err(refused("the file is larger than 200 MB, so Kelvin does not open it"));
    }
    parse_archive(&std::fs::read(path).map_err(shown)?)
}

pub fn parse_archive(bytes: &[u8]) -> Result<Archive, PartError> {
    let files = part_files(bytes)?;
    let contents = |entry: &ZipEntry| read(bytes, entry).map_err(|error| refused(error.to_string()));
    let mut archive = Archive::default();
    for entry in &files {
        let ext = extension(&entry.name);
        if ext == "dcm" {
            continue;
        }
        let data = contents(entry)?;
        let text = || String::from_utf8_lossy(&data);
        match ext.as_str() {
            "step" | "stp" => archive.models.push((stem(&entry.name).to_string(), data)),
            "kicad_sym" => match parse_symbol_lib(&text()) {
                Ok(library) => archive.take_symbols(Format::KiCad, &library),
                Err(error) => archive.unread.push(format!("{}: {error}", entry.name)),
            },
            "kicad_mod" => match read_library_footprint(&text()) {
                Ok(footprint) => archive.footprints.push((Format::KiCad, footprint)),
                Err(error) => archive.unread.push(format!("{}: {error}", entry.name)),
            },
            "mod" if data.starts_with(b"PCBNEW-LibModule") => match kicad_legacy::library::read_library(&entry.name, &data) {
                Ok(found) => archive.footprints.extend(found.into_values().take(PER_LIBRARY).map(|footprint| (Format::Legacy, footprint))),
                Err(error) => archive.unread.push(format!("{}: {error}", entry.name)),
            },
            "lib" if data.starts_with(b"EESchema-LIB") => {
                let scratch = Scratch::new()?;
                let library = scratch.file("part.lib", &data)?;
                let docs = entry.name.rsplit_once('.').map(|(head, _)| head.to_ascii_lowercase() + ".dcm");
                if let Some(found) = files.iter().find(|other| docs.as_deref() == Some(other.name.to_ascii_lowercase().as_str())) {
                    scratch.file("part.dcm", &contents(found)?)?;
                }
                match LegacyLibCache::load(&library) {
                    Ok(cache) => archive.take_symbols(Format::Legacy, &cache.symbol_lib()),
                    Err(error) => archive.unread.push(format!("{}: {}", entry.name, error.message)),
                }
            }
            "lbr" => {
                let scratch = Scratch::new()?;
                let library = scratch.file("part.lbr", &data)?;
                let mut log = WxLog::default();
                match eagle::sch_io_eagle_library::enumerate_symbol_lib(&library, &mut log) {
                    Ok(found) => archive.symbols.extend(found.into_iter().take(PER_LIBRARY).map(|symbol| (Format::Eagle, symbol))),
                    Err(error) => archive.unread.push(format!("{}: {error}", entry.name)),
                }
                for name in eagle::pcb_io_eagle_library::footprint_enumerate(&library, &mut log).into_iter().take(PER_LIBRARY) {
                    archive.footprints.extend(eagle::pcb_io_eagle_library::footprint_load(&library, &name).map(|footprint| (Format::Eagle, footprint)));
                }
            }
            "json" => {
                let scratch = Scratch::new()?;
                let file = scratch.file("part.json", &data)?;
                if let Ok(found) = easyeda::sch::enumerate_symbols(&file) {
                    archive.symbols.extend(found.into_iter().take(PER_LIBRARY).map(|symbol| (Format::EasyEda, symbol)));
                }
                let mut log = WxLog::default();
                for name in easyeda::pcb::footprint_enumerate(&file, &mut log).unwrap_or_default().into_iter().take(PER_LIBRARY) {
                    if let Ok(Some(mut footprint)) = easyeda::pcb::footprint_load(&file, &name) {
                        footprint.fpid.item = name;
                        archive.footprints.push((Format::EasyEda, footprint));
                    }
                }
            }
            _ => {}
        }
    }
    archive.keep_best();
    if archive.symbols.is_empty() && archive.footprints.is_empty() {
        let why = archive.unread.first().map(|first| format!(" Kelvin could not read {first}.")).unwrap_or_default();
        return Err(refused(format!("the ZIP holds no KiCad, Eagle or EasyEDA symbol or footprint.{why} Download it again and pick the KiCad format")));
    }
    Ok(archive)
}

fn keep_first_of_best<T>(list: &mut Vec<(Format, T)>, name: impl Fn(&T) -> String) {
    let Some(best) = list.iter().map(|(format, _)| *format).min() else { return };
    let mut seen = Vec::new();
    list.retain(|(format, item)| {
        let name = name(item);
        let kept = *format == best && !seen.contains(&name);
        if kept {
            seen.push(name);
        }
        kept
    });
}

fn item_name(reference: &str) -> &str {
    reference.rsplit_once(':').map_or(reference, |(_, name)| name)
}

fn footprint_field(symbol: &LibSymbol) -> &str {
    symbol.field(FieldId::Footprint).map_or("", |field| field.text.text.as_str())
}

impl Archive {
    fn take_symbols(&mut self, format: Format, library: &SymbolLib) {
        self.symbols.extend(library.symbols.iter().take(PER_LIBRARY).map(|symbol| (format, library.flatten(symbol))));
    }

    fn keep_best(&mut self) {
        keep_first_of_best(&mut self.symbols, |symbol| symbol.name.clone());
        keep_first_of_best(&mut self.footprints, |footprint| footprint.fpid.item.clone());
    }

    fn footprint_names(&self) -> impl Iterator<Item = &str> {
        self.footprints.iter().map(|(_, footprint)| footprint.fpid.item.as_str())
    }

    fn footprint_of(&self, symbol: &LibSymbol) -> Option<&str> {
        let named = item_name(footprint_field(symbol));
        self.footprint_names()
            .find(|name| name.eq_ignore_ascii_case(named))
            .or_else(|| self.footprint_names().find(|name| name.eq_ignore_ascii_case(&symbol.name)))
            .or_else(|| (self.symbols.len() == 1 || self.footprints.len() == 1).then(|| self.footprint_names().min_by_key(|name| (name.len(), name.to_string()))).flatten())
    }

    fn model_of(&self, footprint: Option<&str>, symbol: Option<&str>) -> Option<&(String, Vec<u8>)> {
        let written = footprint
            .and_then(|wanted| self.footprints.iter().find(|(_, item)| item.fpid.item == wanted))
            .and_then(|(_, item)| item.models.first())
            .map(|model| stem(&model.filename.replace('\\', "/")).to_string());
        [written.as_deref(), footprint, symbol]
            .into_iter()
            .flatten()
            .find_map(|wanted| self.models.iter().find(|(name, _)| name.eq_ignore_ascii_case(wanted)))
            .or_else(|| self.models.iter().min_by_key(|(name, _)| (name.len(), name)).filter(|_| self.models.len() == 1 || self.symbols.len().max(self.footprints.len()) == 1))
    }

    pub fn parts(&self) -> Vec<Found> {
        let found = |name: &str, symbol: bool, footprint: Option<&str>| Found {
            name: name.to_string(),
            symbol,
            footprint: footprint.map(str::to_string),
            other_footprints: if self.symbols.len() <= 1 && symbol { self.footprint_names().filter(|other| Some(*other) != footprint).map(str::to_string).collect() } else { Vec::new() },
            model: self.model_of(footprint, Some(name)).map(|(model, _)| model.clone()),
        };
        if self.symbols.is_empty() {
            return self.footprint_names().map(|name| found(name, false, Some(name))).collect();
        }
        self.symbols.iter().map(|(_, symbol)| found(&symbol.name, true, self.footprint_of(symbol))).collect()
    }
}

fn without_ids(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter(|line| !line.trim_start().starts_with("(uuid "))
}

fn alone(symbol: &LibSymbol) -> String {
    write_symbol_lib(&SymbolLib { version: SEXPR_SYMBOL_LIB_FILE_VERSION, generator_version: GENERATOR_VERSION.to_string(), symbols: vec![symbol.clone()], kicad11: None })
}

pub fn plan_archive(library: &PartLibrary, archive: &Archive, pick: &Pick) -> Result<PlannedArchive, PartError> {
    library.check_tables()?;
    let parts = archive.parts();
    let part = match &pick.part {
        Some(wanted) => parts.iter().find(|part| part.name.eq_ignore_ascii_case(wanted)),
        None if parts.len() == 1 => parts.first(),
        None => None,
    };
    let Some(part) = part else { return Err(PartError::Choose(parts.into_iter().map(|part| part.name).collect())) };
    let footprint_name = match &pick.footprint {
        Some(wanted) => Some(archive.footprint_names().find(|name| name.eq_ignore_ascii_case(wanted)).ok_or_else(|| refused(format!("the ZIP has no footprint named {wanted:?}")))?),
        None => part.footprint.as_deref(),
    };
    let new_name = pick.name.as_deref().map(|name| file_safe_name(name, "part"));
    let mut notes: Vec<String> = archive.unread.iter().map(|unread| format!("not read: {unread}")).collect();
    let mut writes = Vec::new();
    let mut taken = Vec::new();
    let mut present = true;

    let footprint = match footprint_name.and_then(|wanted| archive.footprints.iter().find(|(_, item)| item.fpid.item == wanted)) {
        Some((format, source)) => {
            let mut footprint = source.clone();
            let name = new_name.clone().unwrap_or_else(|| file_safe_name(&footprint.fpid.item, "footprint"));
            footprint.fpid.library = String::new();
            footprint.fpid.item = name.clone();
            let placement = footprint.models.first().cloned();
            footprint.models.clear();
            match archive.model_of(Some(&source.fpid.item), Some(&part.name)) {
                Some((title, data)) => {
                    let (file, write) = library.model_file(title, data)?;
                    writes.extend(write);
                    if placement.is_none() {
                        notes.push("the ZIP does not say how the 3D model sits on the footprint; check it in the 3D view".to_string());
                    }
                    let placed = placement.unwrap_or(Model3d { filename: String::new(), offset: [0.0; 3], scale: [1.0; 3], rotation: [0.0; 3], opacity: 1.0, show: true });
                    footprint.models.push(Model3d { filename: PartLibrary::model_uri(&file), ..placed });
                }
                None => notes.push("no 3D model in the ZIP".to_string()),
            }
            if *format != Format::KiCad {
                notes.push("the footprint is converted from another format; check the pads against the datasheet".to_string());
            }
            let write = library.footprint_write(&footprint, &name)?;
            match std::fs::read_to_string(&write.path) {
                Ok(held) if without_ids(&held).eq(without_ids(&String::from_utf8_lossy(&write.bytes))) => {}
                Ok(_) if !pick.replace => taken.push(format!("footprint {name}")),
                _ => {
                    present = false;
                    writes.push(write);
                }
            }
            Some((name, footprint))
        }
        None => {
            notes.push("no footprint in the ZIP for this part".to_string());
            None
        }
    };

    let symbol = match archive.symbols.iter().find(|(_, symbol)| part.symbol && symbol.name == part.name) {
        Some((_, source)) => {
            let mut symbol = source.clone();
            let name = new_name.clone().unwrap_or_else(|| file_safe_name(&symbol.name, "symbol"));
            symbol.name = name.clone();
            symbol.lib_id.lib_nickname = String::new();
            symbol.lib_id.item_name = name.clone();
            if let Some((footprint_name, _)) = &footprint {
                let id = format!("{LIBRARY_NICKNAME}:{footprint_name}");
                match symbol.field_mut(FieldId::Footprint) {
                    Some(field) => field.text.text = id,
                    None => {
                        let mut field = Field::new(FieldId::Footprint, "", symbol.next_field_ordinal());
                        field.text.text = id;
                        field.text.visible = false;
                        symbol.fields.push(field);
                    }
                }
            }
            match library.symbols()?.symbol(&name) {
                Some(held) if without_ids(&alone(held)).eq(without_ids(&alone(&symbol))) => {}
                Some(_) if !pick.replace => taken.push(format!("symbol {name}")),
                _ => {
                    present = false;
                    writes.push(library.symbol_write(symbol.clone())?);
                }
            }
            Some(symbol)
        }
        None => {
            notes.push("no symbol in the ZIP for this part".to_string());
            None
        }
    };
    if !taken.is_empty() {
        return Err(PartError::Taken(taken));
    }
    writes.extend(library.table_writes()?);
    let verification = symbol.as_ref().zip(footprint.as_ref()).map(|(symbol, (_, footprint))| verify(Some(symbol), Some(footprint)));
    let report = ArchiveReport {
        name: new_name.unwrap_or_else(|| part.name.clone()),
        symbol_id: symbol.as_ref().map(|symbol| format!("{LIBRARY_NICKNAME}:{}", symbol.name)),
        footprint_id: footprint.as_ref().map(|(name, _)| format!("{LIBRARY_NICKNAME}:{name}")),
        model: footprint.as_ref().and_then(|(_, footprint)| footprint.models.first()).map(|model| model.filename.clone()),
        already_present: present,
        units: symbol.as_ref().map_or(0, |symbol| symbol.unit_count),
        verification,
        notes,
        written: writes.iter().map(|write| write.path.clone()).collect(),
    };
    Ok(PlannedArchive { report, writes })
}

pub fn import_archive(library: &PartLibrary, archive: &Archive, pick: &Pick) -> Result<ArchiveReport, PartError> {
    let planned = plan_archive(library, archive, pick)?;
    write_all(&planned.writes)?;
    Ok(planned.report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::platform::LocalTime;
    use crate::project::zip::ZipWriter;

    fn zip(files: &[(&str, &str)]) -> Vec<u8> {
        let mut writer = ZipWriter::new(Vec::new());
        for (name, text) in files {
            writer.add(name, LocalTime::from_dos(0x21, 0), text.as_bytes()).unwrap();
        }
        writer.finish().unwrap()
    }

    fn footprint(name: &str, x: &str) -> String {
        format!("(footprint \"{name}\" (version 20241229) (generator \"t\") (layer \"F.Cu\") (pad \"1\" smd rect (at {x} 0) (size 1 1) (layers \"F.Cu\")))\n")
    }

    #[test]
    fn a_hostile_zip_writes_nothing_outside_the_part_library() {
        let part = footprint("X", "0");
        for name in ["../x.kicad_mod", "/etc/x.kicad_mod", "a\\..\\..\\x.kicad_mod", &format!("{}:/x.kicad_mod", 'C')] {
            assert!(parse_archive(&zip(&[(name, &part)])).is_err(), "{name}");
        }
        let mut link = zip(&[("x.kicad_mod", &part)]);
        let central = link.windows(4).position(|window| window == [0x50, 0x4b, 0x01, 0x02]).unwrap();
        link[central + 41] = 0xa0;
        assert!(parse_archive(&link).is_err(), "a symbolic link");
        let mut bomb = zip(&[("x.kicad_mod", &part)]);
        bomb[central + 24..central + 28].copy_from_slice(&0xf000_0000u32.to_le_bytes());
        assert!(parse_archive(&bomb).is_err(), "a bomb");

        let dir = crate::test_ref::scratch("part-zip-names");
        std::fs::write(dir.join("a.kicad_pro"), "{}").unwrap();
        let library = PartLibrary::open(&dir).unwrap();
        let archive = parse_archive(&zip(&[("x.kicad_mod", &footprint("../../../out", "0"))])).unwrap();
        let written = plan_archive(&library, &archive, &Pick::default()).unwrap().report.written;
        assert!(written.iter().all(|path| path.starts_with(&library.project_dir) && !path.components().any(|part| part.as_os_str() == "..")), "{written:?}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_part_zip_never_replaces_a_different_library_part_unasked() {
        let dir = crate::test_ref::scratch("part-zip-taken");
        std::fs::write(dir.join("a.kicad_pro"), "{}").unwrap();
        let library = PartLibrary::open(&dir).unwrap();
        let first = parse_archive(&zip(&[("x.kicad_mod", &footprint("X", "0"))])).unwrap();
        let second = parse_archive(&zip(&[("x.kicad_mod", &footprint("X", "2"))])).unwrap();
        import_archive(&library, &first, &Pick::default()).unwrap();
        assert!(import_archive(&library, &first, &Pick::default()).unwrap().already_present);
        let held = std::fs::read(library.footprint_dir().join("X.kicad_mod")).unwrap();
        assert!(matches!(import_archive(&library, &second, &Pick::default()), Err(PartError::Taken(_))));
        assert_eq!(std::fs::read(library.footprint_dir().join("X.kicad_mod")).unwrap(), held);

        let new_shapes = r#"(kicad_symbol_lib (version 20261130) (generator "kicad_symbol_editor") (generator_version "11.0")
(symbol "E" (property "Reference" "U") (property "Value" "E") (symbol "E_0_1" (ellipse (center 0 0) (major_radius 2) (minor_radius 1) (rotation_angle 0) (stroke (width 0.1) (type default)) (fill (type none))))))
"#;
        let eleven = parse_archive(&zip(&[("e.kicad_sym", new_shapes)])).unwrap();
        let refused = import_archive(&library, &eleven, &Pick::default()).expect_err("KiCad 10 could not open the library").to_string();
        assert!(refused.contains("cannot hold ellipses") && !library.symbol_file().exists(), "{refused}");
        let mapped = r#"(kicad_symbol_lib (version 20261130) (generator "kicad_symbol_editor") (generator_version "11.0")
(symbol "M" (property "Reference" "Q") (property "Value" "M") (associated_footprints (footprint "F:P" (map "m"))) (pin_maps (pin_map "m" (entry "B" "1"))) (symbol "M_1_1" (pin passive line (at 0 0 0) (length 1.27) (name "B") (number "B")))))
"#;
        let refused = import_archive(&library, &parse_archive(&zip(&[("m.kicad_sym", mapped)])).unwrap(), &Pick::default()).expect_err("the pins would join the wrong pads").to_string();
        assert!(refused.contains("map of its pins to pads") && !library.symbol_file().exists(), "{refused}");
        let ellipse = r#"(fp_ellipse (center 0 0) (major_radius 2) (minor_radius 1) (rotation_angle 0) (stroke (width 0.1) (type solid)) (fill no) (layer "F.SilkS")) (pad"#;
        let drawn = footprint("Y", "0").replace("20241229", "20261217").replacen("(pad", ellipse, 1);
        let refused = import_archive(&library, &parse_archive(&zip(&[("y.kicad_mod", &drawn)])).unwrap(), &Pick::default()).expect_err("KiCad 10 could not open the footprint").to_string();
        assert!(refused.contains("cannot hold ellipses") && !library.footprint_dir().join("Y.kicad_mod").exists(), "{refused}");
        let remote = dir.join("remote.kicad_sym");
        let downloaded = crate::remote_provider::symbol_import::load_remote_symbol_from_payload(new_shapes.as_bytes(), "E").unwrap();
        let refused = crate::remote_provider::symbol_import::save_remote_symbol_to_library(&remote, downloaded).expect_err("KiCad 10 could not open the library");
        assert!(refused.message().contains("cannot hold ellipses") && !remote.exists(), "{refused}");
        std::fs::write(library.symbol_file(), new_shapes.replace(r#""E""#, r#""F""#).replace("E_0_1", "F_0_1")).unwrap();
        import_archive(&library, &eleven, &Pick::default()).unwrap();
        let held = std::fs::read_to_string(library.symbol_file()).unwrap();
        assert!(held.contains("(version 20261130)") && held.matches("(ellipse").count() == 2, "{held}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
