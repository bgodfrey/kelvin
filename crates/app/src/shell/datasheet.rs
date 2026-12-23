// Port of KiCad 10.0.8 eeschema/tools/sch_inspection_tool.cpp (SCH_INSPECTION_TOOL::ShowDatasheet), pcbnew/tools/footprint_editor_control.cpp (FOOTPRINT_EDITOR_CONTROL::ShowDatasheet), pcbnew/generate_footprint_info.cpp (GetFootprintDocumentationURL), common/eda_doc.cpp (GetAssociatedDocument: the kicad-embed:// address) and common/embedded_files.cpp (EMBEDDED_FILES::GetTemporaryFileName): the datasheet of the selected symbol, of the symbol in the symbol editor or of the footprint in the footprint editor opens in the system program; an empty text or ~ reports that no datasheet is defined.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kelvin_engine::import::common::embedded_files::decompress_and_decode;
use kelvin_engine::jobs::resolve_uri_by_env_vars;
use kelvin_engine::project::EMBED_PREFIX;
use kelvin_engine::project::env_vars::stock_data_dir;
use rune::{FileDialogOptions, Tx};
use kelvin_engine::sch::screen::SchItem;
use kelvin_engine::sch::field::FieldId;
use kelvin_engine::sch::connectivity::design::Design as TextResolver;

use super::{State, View};
use crate::shell::feedback::Kind;

const NO_DATASHEET: &str = "No datasheet defined.";
const NO_FOOTPRINT_DATASHEET: &str = "No datasheet found in the footprint.";

pub enum Document {
    Url(String),
    File(PathBuf),
    Choose(PathBuf),
}

#[derive(Debug, PartialEq)]
pub enum Launch {
    System(std::ffi::OsString),
    PdfViewer { program: String, file: PathBuf },
}

fn launch_of(found: Document, use_system_pdf_viewer: bool, viewer: &str) -> Launch {
    match found {
        Document::Url(url) => Launch::System(url.into()),
        Document::Choose(name) => Launch::System(name.into_os_string()),
        Document::File(file) if !use_system_pdf_viewer && file.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("pdf")) => Launch::PdfViewer { program: viewer.to_owned(), file },
        Document::File(file) => Launch::System(file.into_os_string()),
    }
}

fn run_pdf_viewer(program: &str, file: &Path) -> std::io::Result<std::process::Child> {
    std::process::Command::new(program).arg(file).spawn()
}

fn is_url(text: &str) -> bool {
    text.split_once("://").is_some_and(|(scheme, _)| !scheme.is_empty() && scheme.chars().all(|c| c.is_ascii_alphabetic()))
}

fn description_url(description: &str) -> Option<String> {
    let start = description.find("http:").or_else(|| description.find("https:"))?;
    let mut nesting = 0;
    let mut url = String::new();
    for ch in description[start..].chars() {
        if ch <= ' ' || ch >= '\x7f' || ch == '"' {
            break;
        }
        if ch == '(' {
            nesting += 1;
        } else if ch == ')' {
            nesting -= 1;
            if nesting < 0 {
                break;
            }
        }
        url.push(ch);
    }
    Some(url)
}

pub struct Embedded {
    pub compressed_encoded_data: String,
    pub data_hash: String,
}

fn embedded_file(name: &str, found: &Embedded) -> Option<PathBuf> {
    let (data, _) = decompress_and_decode(&found.compressed_encoded_data, &found.data_hash, false)?;
    let directory = std::env::temp_dir().join("embed");
    std::fs::create_dir_all(&directory).ok()?;
    let extension = Path::new(name).extension().map(|extension| format!(".{}", extension.to_string_lossy())).unwrap_or_default();
    let file = directory.join(format!("kicad_embedded_{}{extension}", found.data_hash));
    if !file.is_file() {
        std::fs::write(&file, data).ok()?;
    }
    Some(file)
}

fn search_stack(project: &Path) -> Vec<PathBuf> {
    let mut stack = vec![project.to_path_buf()];
    stack.extend(std::env::var_os("KICAD").map(PathBuf::from));
    stack.extend(stock_data_dir());
    stack.retain(|directory| directory.is_dir());
    stack
}

fn is_wild(name: &str) -> bool {
    name.contains(['*', '?'])
}

fn document(text: &str, stack: &[PathBuf], variables: &BTreeMap<String, String>, none: &str, embedded: &dyn Fn(&str) -> Option<Embedded>) -> Result<Document, String> {
    if text.is_empty() || text == "~" {
        return Err(none.to_owned());
    }
    let resolved = resolve_uri_by_env_vars(text, variables);
    if let Some(name) = resolved.strip_prefix(EMBED_PREFIX) {
        return embedded(name).and_then(|found| embedded_file(name, &found)).map(Document::File).ok_or_else(String::new);
    }
    if is_url(&resolved) {
        return Ok(Document::Url(resolved));
    }
    let separated = if cfg!(windows) { resolved.replace('/', "\\") } else { resolved.replace('\\', "/") };
    let named = PathBuf::from(&separated);
    if named.is_absolute() && is_wild(&separated) {
        return Ok(Document::Choose(named));
    }
    let file = if named.is_absolute() || named.is_file() { Some(named.clone()) } else { stack.iter().map(|directory| directory.join(&named)).find(|candidate| candidate.is_file()) };
    match file.filter(|file| file.is_file()) {
        Some(file) => Ok(Document::File(file)),
        None => Err(format!("Documentation file '{separated}' not found.")),
    }
}

impl State {
    fn datasheet_text(&self) -> Option<String> {
        match self.ui.view {
            View::Footprint => {
                let design = self.engine.as_ref()?.design();
                let doc = self.footprint_document(self.footprint_editor.open.as_deref()?)?;
                let footprint = design.footprint(doc);
                let field = footprint.field_text("Datasheet").unwrap_or_default();
                Some(if field.is_empty() { description_url(&footprint.lib_description).unwrap_or_default() } else { field.to_owned() })
            }
            View::Symbol => self.symbol_editor.fields.iter().find(|row| row.name == "Datasheet").map(|row| row.text.clone()),
            View::Schematic => {
                let design = self.engine.as_ref()?.design();
                let schematic = design.schematic.as_ref()?;
                let sheets = self.sheets.as_ref()?;
                let screen = schematic.hierarchy[sheets.current].screen;
                let resolver = TextResolver::new(schematic, Vec::new(), design.text_vars.clone());
                sheets.screen(schematic).items.iter().find_map(|item| match item {
                    SchItem::Symbol(symbol) if self.selected.contains(&symbol.uuid) => {
                        let field = symbol.fields.iter().find(|field| field.id == FieldId::Datasheet)?;
                        Some(resolver.symbol_field_text(screen, symbol, field, sheets.current))
                    }
                    _ => None,
                })
            }
            _ => None,
        }
    }

    fn embedded_datasheet(&self, name: &str) -> Option<Embedded> {
        let design = self.engine.as_ref()?.design();
        let taken = |file: &kelvin_engine::sch::embedded::EmbeddedFile| Embedded { compressed_encoded_data: file.compressed_encoded_data.clone(), data_hash: file.data_hash.clone() };
        match self.ui.view {
            View::Footprint => {
                let doc = self.footprint_document(self.footprint_editor.open.as_deref()?)?;
                design.footprint(doc).embedded_files.get(name).map(|file| Embedded { compressed_encoded_data: file.compressed_encoded_data.clone(), data_hash: file.data_hash.clone() })
            }
            View::Symbol => {
                let (library, symbol) = self.symbol_editor.open.as_deref()?.split_once(':')?;
                let library = design.library_view(library).ok()?;
                library.symbol(symbol)?.embedded_files.0.get(name).map(taken)
            }
            View::Schematic => {
                let schematic = design.schematic.as_ref()?;
                let sheets = self.sheets.as_ref()?;
                if let Some(file) = schematic.embedded_files.0.get(name) {
                    return Some(taken(file));
                }
                let screen = sheets.screen(schematic);
                screen.items.iter().find_map(|item| match item {
                    SchItem::Symbol(symbol) if self.selected.contains(&symbol.uuid) => screen.lib_symbols.get(&symbol.sch_symbol_library_name())?.embedded_files.0.get(name).map(taken),
                    _ => None,
                })
            }
            _ => None,
        }
    }

    pub fn datasheet(&self) -> Option<Result<Document, String>> {
        let text = self.datasheet_text()?;
        let design = self.engine.as_ref().map(|engine| engine.design());
        let project = design.map(|design| design.dir.clone()).unwrap_or_default();
        let mut variables = design.map(|design| design.text_vars.clone()).unwrap_or_default();
        variables.insert("KIPRJMOD".to_owned(), project.to_string_lossy().into_owned());
        let none = if self.ui.view == View::Footprint { NO_FOOTPRINT_DATASHEET } else { NO_DATASHEET };
        Some(document(text.trim(), &search_stack(&project), &variables, none, &|name| self.embedded_datasheet(name)))
    }

    pub fn show_datasheet(&mut self) {
        match self.datasheet() {
            None => {}
            Some(Err(reason)) if reason.is_empty() => {}
            Some(Err(reason)) => self.say(Kind::Refusal { near: None }, "Show Datasheet", reason),
            Some(Ok(Document::Choose(pattern))) => self.datasheet_choice = Some(pattern),
            Some(Ok(found)) => self.open_document(found),
        }
    }

    fn open_document(&mut self, found: Document) {
        if rune::is_headless() || cfg!(test) {
            return;
        }
        self.launch_document(found);
    }

    pub(crate) fn launch_document(&mut self, found: Document) {
        let common = &self.ui.common;
        match launch_of(found, common.system_use_system_pdf_viewer, &common.system_pdf_viewer_name) {
            Launch::System(target) => {
                crate::project_manager::files::open_in_system(&target);
            }
            Launch::PdfViewer { program, file } => {
                if run_pdf_viewer(&program, &file).is_err() {
                    self.say(Kind::Refusal { near: None }, "Show Datasheet", format!("Problem while running the PDF viewer '{program}'."));
                }
            }
        }
    }

    pub fn take_datasheet_choice(&mut self, tx: &mut Tx) -> bool {
        let Some(pattern) = self.datasheet_choice.take() else { return false };
        let options = FileDialogOptions {
            title: "Documentation File".into(),
            directory: pattern.parent().map(Path::to_path_buf),
            file_name: pattern.file_name().map(|name| name.to_string_lossy().into_owned()),
            ..FileDialogOptions::default()
        };
        tx.open_file(options, |s: &mut State, result: rune::FileDialogResult, _: &mut Tx| {
            if let Ok(Some(file)) = result {
                s.open_document(Document::File(file));
            }
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_embedded_address_writes_the_file_of_the_stack_to_the_cache_and_a_missing_name_opens_nothing() {
        let (compressed_encoded_data, data_hash) = kelvin_engine::import::common::embedded_files::compress_and_encode(b"datasheet text");
        let found = |name: &str| (name == "part.txt").then(|| Embedded { compressed_encoded_data: compressed_encoded_data.clone(), data_hash: data_hash.clone() });
        let Ok(Document::File(file)) = document("kicad-embed://part.txt", &[], &BTreeMap::new(), "none", &found) else { panic!("the embedded file opens") };
        assert_eq!(std::fs::read(&file).unwrap(), b"datasheet text");
        assert!(file.file_name().unwrap().to_string_lossy().starts_with("kicad_embedded_") && file.extension().is_some_and(|extension| extension == "txt"));
        assert_eq!(document("kicad-embed://other.txt", &[], &BTreeMap::new(), "none", &found).err().as_deref(), Some(""), "a name that no file of the stack holds opens nothing");
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "opens a text file in the program of the system on the desktop of the user and closes the window again: run C:/kelvin-build/run-interactive-tests.cmd one interactive_show_datasheet; do not touch the keyboard for 20 seconds"]
    fn interactive_show_datasheet_opens_a_local_file_in_the_program_of_the_system() {
        use crate::shell::send_input::{close_windows_titled_containing, visible_titles_containing, wait_for_title_containing};
        let name = format!("kelvin-datasheet-{}", std::process::id());
        let file = crate::test_ref::scratch("datasheet").join(format!("{name}.txt"));
        std::fs::write(&file, "Kelvin datasheet test file.
").unwrap();
        let Ok(found) = document(&file.to_string_lossy(), &[], &BTreeMap::new(), NO_DATASHEET, &|_| None) else { panic!("the file is found") };
        State::blank().launch_document(found);
        let shown = wait_for_title_containing(&name, 20);
        close_windows_titled_containing(&name);
        let closed = (0..50).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(200));
            visible_titles_containing(&name).is_empty()
        });
        let _ = std::fs::remove_file(&file);
        println!("interactive: window title {shown:?}, closed again: {closed}");
        assert!(shown.is_some(), "a window of the system program shows the file {name}.txt");
        assert!(closed, "the window of the system program closed again");
    }
}
