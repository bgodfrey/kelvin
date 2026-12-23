// Port of KiCad 10.0.8 eeschema/tools/symbol_editor_control.cpp (OpenDirectory, OpenWithTextEditor) and pcbnew/tools/footprint_editor_control.cpp (OpenDirectory, OpenWithTextEditor).

use std::path::{Path, PathBuf};

use super::State;
use crate::project_manager::{files, tree_ops};
use crate::shell::feedback::Kind;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Open {
    Directory,
    TextEditor,
}

#[derive(Debug, PartialEq)]
pub enum Explorer {
    Directory(PathBuf),
    Command(String),
    Malformed,
}

pub fn explorer(setting: &str, file: &Path) -> Option<Explorer> {
    if setting.is_empty() {
        return file.parent().filter(|directory| directory.is_dir()).map(|directory| Explorer::Directory(directory.to_path_buf()));
    }
    if !setting.ends_with("%F") {
        return Some(Explorer::Malformed);
    }
    let quoted = format!("\"{}\"", file.display().to_string().replace('"', "_"));
    Some(Explorer::Command(setting.replace("%F", &quoted)))
}

fn spawn(command: &str) -> std::io::Result<()> {
    if rune::is_headless() {
        return Ok(());
    }
    start(command)
}

fn start(command: &str) -> std::io::Result<()> {
    match kelvin_engine::command_line::command(command) {
        Some(mut command) => command.spawn().map(|_| ()),
        None => Ok(()),
    }
}

pub fn run(s: &mut State, open: Open, file: &Path) {
    match open {
        Open::TextEditor => tree_ops::edit_in_text_editor(s, &[file.to_path_buf()]),
        Open::Directory => match explorer(&s.ui.common.system_file_explorer, file) {
            Some(Explorer::Directory(directory)) => files::launch(&directory),
            Some(Explorer::Command(command)) => {
                if let Err(error) = spawn(&command) {
                    let program = kelvin_engine::command_line::command(&command).map(|started| started.get_program().to_string_lossy().into_owned()).unwrap_or_else(|| command.clone());
                    s.say(Kind::Refusal { near: None }, "File explorer", format!("Could not start the file explorer program '{program}': {error}"));
                }
            }
            Some(Explorer::Malformed) => s.say(Kind::Refusal { near: None }, "File explorer", "Missing/malformed file explorer argument '%F' in common settings."),
            None => {}
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_explorer_setting_gets_the_quoted_file_or_falls_back_to_the_directory() {
        let folder = crate::test_ref::scratch("explorer-setting");
        let file = folder.join("lib.kicad_sym");
        assert_eq!(explorer("explorer.exe /n,/select,%F", &file), Some(Explorer::Command(format!("explorer.exe /n,/select,\"{}\"", file.display()))));
        assert_eq!(explorer("files --open", &file), Some(Explorer::Malformed));
        assert_eq!(explorer("", &folder.join("no-such-folder").join("lib.kicad_sym")), None, "a directory that does not exist is not launched");
        assert_eq!(explorer("", &file), Some(Explorer::Directory(folder.clone())));
        let _ = std::fs::remove_dir_all(folder);
    }

}
