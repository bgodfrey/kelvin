// Port of KiCad 10.0.8 eeschema/bom_plugins.cpp (BOM_GENERATOR_HANDLER), NETLIST_EXPORTER_BASE::MakeCommandLine of eeschema/netlist_exporters/netlist_exporter_base.cpp and the command step of SCH_EDIT_FRAME::WriteNetListFile of eeschema/netlist_exporters/netlist_generator.cpp.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::project::env_vars::stock_data_dir;
use crate::project::platform::user_document_path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BomGenerator {
    pub stored_path: String,
    pub file: PathBuf,
    pub name: String,
    pub command: String,
    pub info: String,
    pub is_ok: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Execution {
    pub code: i32,
    pub output: Vec<String>,
    pub errors: Vec<String>,
}

pub fn user_plugins_path() -> Option<PathBuf> {
    Some(user_document_path()?.join("plugins"))
}

pub fn stock_plugins_path() -> Option<PathBuf> {
    if let Some(installed) = crate::project::paths::process_sources(crate::project::paths::get_stock_plugins_path).filter(|path| path.is_dir()) {
        return Some(installed);
    }
    if cfg!(windows) {
        let cli = PathBuf::from(std::env::var_os("KICAD_CLI")?);
        Some(cli.parent()?.join("scripting").join("plugins"))
    } else {
        Some(stock_data_dir()?.join("plugins"))
    }
}

fn native(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    if cfg!(windows) { text.replace('/', "\\") } else { text }
}

impl BomGenerator {
    pub fn new(stored_path: &str) -> BomGenerator {
        let mut generator = BomGenerator { stored_path: stored_path.to_owned(), file: PathBuf::from(stored_path), name: String::new(), command: String::new(), info: String::new(), is_ok: false };
        if !generator.file.is_file() {
            generator.file = generator.find_file_path();
        }
        if !generator.file.is_file() {
            generator.info = format!("Script file:\n{stored_path}\nnot found. Script not available.");
            return generator;
        }
        generator.is_ok = true;
        generator.name = generator.file.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let extension = generator.file.extension().map(|ext| ext.to_string_lossy().to_lowercase()).unwrap_or_default();
        let full_path = native(&generator.file);
        let in_folder = format!("{}/{}", generator.file.parent().map(native).unwrap_or_default(), generator.file.file_name().map(|name| name.to_string_lossy()).unwrap_or_default());
        match extension.as_str() {
            "xsl" => {
                generator.info = generator.read_header("-->");
                generator.command = format!("xsltproc -o \"%O{}\" \"{full_path}\" \"%I\"", output_extension(&generator.info));
            }
            "py" => {
                generator.info = generator.read_header("\"\"\"");
                let extension = output_extension(&generator.info);
                generator.command = if cfg!(windows) { format!("python \"{in_folder}\" \"%I\" \"%O{extension}\"") } else { format!("python3 \"{full_path}\" \"%I\" \"%O{extension}\"") };
            }
            "pyw" if cfg!(windows) => {
                generator.info = generator.read_header("\"\"\"");
                generator.command = format!("pythonw \"{in_folder}\" \"%I\" \"%O{}\"", output_extension(&generator.info));
            }
            _ => generator.command = full_path,
        }
        generator
    }

    pub fn find_file_path(&self) -> PathBuf {
        if self.file.is_absolute() && self.file.is_file() {
            return self.file.clone();
        }
        let Some(name) = self.file.file_name() else { return self.file.clone() };
        [user_plugins_path(), stock_plugins_path()].into_iter().flatten().map(|folder| folder.join(name)).find(|candidate| candidate.is_file()).unwrap_or_else(|| self.file.clone())
    }

    fn read_header(&self, end_section: &str) -> String {
        let Ok(bytes) = std::fs::read(&self.file) else { return String::new() };
        let data = String::from_utf8_lossy(&bytes);
        let Some(found) = data.find("@package") else { return String::new() };
        let start = found + "@package".len();
        let Some(end) = data[start..].find(end_section).map(|at| at + start) else { return String::new() };
        let skipped = data[start..].bytes().take_while(|byte| *byte < b' ').count();
        data.get(start + skipped..end).unwrap_or_default().to_owned()
    }
}

fn output_extension(header: &str) -> String {
    let argument = "\"%O";
    let Some(found) = header.find(argument) else { return String::new() };
    let start = found + argument.len();
    header[start..].find('"').map(|end| header[start..start + end].to_owned()).unwrap_or_default()
}

pub fn make_command_line(format: &str, netlist_file: &Path, final_file: &Path, project_path: &str) -> String {
    let base_name = final_file.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    let mut output = native(final_file);
    if cfg!(windows) && !output.starts_with("\\\\") {
        output = output.replace('\\', "/");
    }
    format.replace("%P", project_path).replace("%B", &base_name).replace("%I", &native(netlist_file)).replace("%O", &output)
}

pub fn python_runtime_folder() -> Option<PathBuf> {
    let folder = std::env::current_exe().ok()?.parent()?.join("python-runtime");
    folder.join(if cfg!(windows) { "python.exe" } else { "python3" }).is_file().then_some(folder)
}

pub fn path_with_runtime(folder: &Path, path: Option<std::ffi::OsString>) -> Option<std::ffi::OsString> {
    std::env::join_paths(std::iter::once(folder.to_path_buf()).chain(path.iter().flat_map(std::env::split_paths))).ok()
}

pub fn execute(command_line: &str) -> Execution {
    let failed = |error: String| Execution { code: -1, output: Vec::new(), errors: vec![error] };
    let Some(mut command) = crate::command_line::command(command_line) else { return failed("The command line is empty.".to_owned()) };
    command.env_remove("PYTHONHOME").env_remove("PYTHONPATH").stdin(Stdio::null());
    if let Some(path) = python_runtime_folder().and_then(|folder| path_with_runtime(&folder, std::env::var_os("PATH"))) {
        command.env("PATH", path);
    }
    match crate::command_line::without_a_window(&mut command).output() {
        Ok(result) => Execution { code: result.status.code().unwrap_or(-1), output: lines(&result.stdout), errors: lines(&result.stderr) },
        Err(error) => failed(error.to_string()),
    }
}

fn lines(bytes: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(bytes).lines().map(str::to_owned).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_python_generator_gets_its_command_and_its_header_from_the_script() {
        let dir = crate::test_ref::scratch("python");
        let script = dir.join("grouped.py");
        std::fs::write(&script, "\"\"\"\n    @package\n    Generates a list.\n    Command line:\n    python \"pathToFile/grouped.py\" \"%I\" \"%O.csv\"\n\"\"\"\nprint(1)\n").unwrap();
        let generator = BomGenerator::new(&script.to_string_lossy());
        assert!(generator.is_ok);
        assert_eq!(generator.name, "grouped");
        assert!(generator.info.trim_start().starts_with("Generates a list."), "{:?}", generator.info);
        assert!(generator.command.ends_with("\"%I\" \"%O.csv\""), "{}", generator.command);
        assert!(generator.command.contains("grouped.py"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_xsl_generator_runs_xsltproc_and_a_missing_script_says_so() {
        let dir = crate::test_ref::scratch("xsl");
        let script = dir.join("list.xsl");
        std::fs::write(&script, "<!--\n@package\nText.\nCommand line:\nxsltproc -o \"%O.html\" \"x\" \"%I\"\n-->\n").unwrap();
        let generator = BomGenerator::new(&script.to_string_lossy());
        assert!(generator.command.starts_with("xsltproc -o \"%O.html\" \""), "{}", generator.command);
        let missing = BomGenerator::new("C:/nowhere/absent_generator.py");
        assert!(!missing.is_ok);
        assert_eq!(missing.info, "Script file:\nC:/nowhere/absent_generator.py\nnot found. Script not available.");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_command_line_expands_the_four_symbols_and_the_command_runs() {
        let line = make_command_line("run %B %P %I %O", Path::new("D:/p/s.xml"), Path::new("D:/p/s"), "D:/p");
        assert_eq!(line, format!("run s D:/p {} D:/p/s", native(Path::new("D:/p/s.xml"))));
        let (echo, exit) = if cfg!(windows) { ("cmd /c echo done", "cmd /c exit 3") } else { ("echo done", "sh -c \"exit 3\"") };
        let result = execute(echo);
        assert_eq!((result.code, result.output), (0, vec!["done".to_owned()]));
        assert_eq!(execute(exit).code, 3);
    }

    #[test]
    fn a_plugin_gets_a_project_path_with_shell_syntax_as_plain_arguments() {
        let dir = crate::test_ref::scratch("no-shell");
        let script = dir.join("record.py");
        std::fs::write(&script, "import sys\nopen(sys.argv[0] + '.args', 'w', encoding='utf-8').write('\\n'.join(sys.argv[1:]))\n").unwrap();
        let marker = format!("kelvin-bom-ran-{}", std::process::id());
        let project = dir.join(format!("p $(touch {marker}); touch {marker} & touch {marker} `touch {marker}`"));
        std::fs::create_dir_all(&project).unwrap();
        let (netlist, chosen) = (project.join("s.xml"), project.join("s"));
        let python = if cfg!(windows) { "python" } else { "python3" };
        let format = format!("{python} \"{}\" \"%I\" \"%O.csv\" \"%P\" %B", native(&script));
        let result = execute(&make_command_line(&format, &netlist, &chosen, &native(&project)));
        let ran = Path::new(&marker).exists();
        let _ = std::fs::remove_file(&marker);
        let given = std::fs::read_to_string(dir.join("record.py.args")).unwrap_or_default();
        assert!(!ran, "the shell syntax of the project path ran");
        assert_eq!(result.code, 0, "{:?}", result.errors);
        let output = if cfg!(windows) { native(&chosen).replace('\\', "/") } else { native(&chosen) };
        assert_eq!(given.lines().collect::<Vec<_>>(), [native(&netlist), format!("{output}.csv"), native(&project), "s".to_owned()]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
