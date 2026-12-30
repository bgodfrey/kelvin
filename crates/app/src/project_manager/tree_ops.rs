// Port of KiCad 10.0.8 kicad/project_tree_pane.cpp (onCreateNewDirectory, onRenameFile, onDeleteFile, onOpenSelectedFileWithTextEditor) and kicad/project_tree_item.cpp (CanDelete, CanRename, Rename, Delete).

use std::path::{Path, PathBuf};
use std::process::Command;

use kelvin_engine::project::tree::{FileKind, kind_extension};
use kelvin_engine::project::user_settings_dir;
use kelvin_engine::settings::common_settings::new_common_settings;

use super::{NameKind, Prompt};
use crate::shell::State;
use crate::shell::feedback::Kind;

pub fn can_change(kind: FileKind) -> bool {
    !matches!(
        kind,
        FileKind::Directory
            | FileKind::LegacyProject
            | FileKind::JsonProject
            | FileKind::LegacySchematic
            | FileKind::SexprSchematic
            | FileKind::LegacyPcb
            | FileKind::SexprPcb
            | FileKind::DrawingSheet
            | FileKind::FootprintFile
            | FileKind::SchematicLibfile
            | FileKind::SexprSymbolLibFile
            | FileKind::DesignRules
    )
}

pub struct Allowed {
    pub switch_to_project: bool,
    pub create_new_directory: bool,
    pub open_directory: bool,
    pub edit: bool,
    pub rename: bool,
    pub delete: bool,
    pub run_jobs: bool,
}

pub fn allowed(selection: &[(PathBuf, FileKind)], project: &Path) -> Allowed {
    let many = selection.len() != 1;
    let mut allowed = Allowed { switch_to_project: !many, create_new_directory: !many, open_directory: true, edit: true, rename: !many, delete: true, run_jobs: false };
    for (path, kind) in selection {
        allowed.delete = can_change(*kind);
        allowed.rename = can_change(*kind);
        match kind {
            FileKind::JsonProject | FileKind::LegacyProject => {
                allowed.rename = false;
                if path == project {
                    allowed.switch_to_project = false;
                } else {
                    allowed.create_new_directory = false;
                    allowed.open_directory = false;
                }
            }
            FileKind::Directory => {
                allowed.switch_to_project = false;
                allowed.edit = false;
            }
            FileKind::ZipArchive | FileKind::Pdf => {
                allowed.edit = false;
                allowed.switch_to_project = false;
                allowed.create_new_directory = false;
                allowed.open_directory = false;
            }
            FileKind::JobsetFile => {
                allowed.run_jobs = true;
                allowed.edit = false;
                allowed.switch_to_project = false;
                allowed.create_new_directory = false;
                allowed.open_directory = false;
            }
            _ => {
                allowed.switch_to_project = false;
                allowed.create_new_directory = false;
                allowed.open_directory = false;
            }
        }
    }
    allowed
}

pub fn ask_new_directory(s: &mut State, directory: &Path) {
    ask(s, NameKind::NewDirectory, directory, "");
}

pub fn ask_rename(s: &mut State, path: &Path) {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    ask(s, NameKind::Rename, path, &name);
}

fn ask(s: &mut State, kind: NameKind, path: &Path, first: &str) {
    s.manager.entry = rune::TextEdit::new(first);
    s.manager.entry_error = None;
    s.manager.entry_extension_asked = false;
    s.manager.prompt = Some(Prompt::Name { kind, path: path.to_path_buf() });
}

pub fn name_words(kind: NameKind, path: &Path) -> (&'static str, String) {
    match kind {
        NameKind::NewDirectory => ("Create New Folder", "Folder name:".to_owned()),
        NameKind::Rename => ("Change filename", format!("Change filename: '{}'", path.display())),
    }
}

pub fn commit_name(s: &mut State) {
    if s.refused_view_only("Project files unchanged") {
        return;
    }
    let Some(Prompt::Name { kind, path }) = s.manager.prompt.clone() else { return };
    let name = s.manager.entry.text.trim().to_owned();
    if name.is_empty() {
        s.manager.prompt = None;
        return;
    }
    let result = match kind {
        NameKind::NewDirectory => std::fs::create_dir(path.join(&name)).map_err(|error| format!("Cannot create the directory '{name}': {error}.")),
        NameKind::Rename => rename(s, &path, &name),
    };
    match result {
        Ok(()) => {
            s.manager.prompt = None;
            if let Some(files) = s.manager.files.as_mut() {
                files.refresh();
            }
        }
        Err(error) => s.manager.entry_error = Some(error),
    }
}

fn rename(s: &mut State, path: &Path, name: &str) -> Result<(), String> {
    if name.is_empty() || name == "." || name == ".." || name.contains('/') || name.contains('\\') {
        return Err("Names cannot contain path separators.".to_owned());
    }
    let new = path.parent().map_or_else(|| PathBuf::from(name), |dir| dir.join(name));
    if new == path {
        return Ok(());
    }
    if new.exists() && !kelvin_engine::same_file_on_disk(path, &new) {
        return Err("A file with this name already exists.".to_owned());
    }
    let kind = s.manager.files.as_ref().and_then(|files| files.rows.iter().find(|row| row.item.path == path)).map(|row| row.item.kind);
    let extension = kind.and_then(kind_extension).unwrap_or_default().to_lowercase();
    if !extension.is_empty() && !new.to_string_lossy().to_lowercase().ends_with(&format!(".{extension}")) && !s.manager.entry_extension_asked {
        s.manager.entry_extension_asked = true;
        return Err("Changing file extension will change file type. Press Enter again to continue.".to_owned());
    }
    std::fs::rename(path, &new).map_err(|error| format!("Unable to rename file: {error}."))
}

pub fn delete(s: &mut State, path: &Path) {
    if s.refused_view_only("File not deleted") {
        return;
    }
    match move_to_trash(path) {
        Ok(()) => {
            if let Some(files) = s.manager.files.as_mut() {
                files.refresh();
            }
        }
        Err(cause) => {
            let place = if cfg!(target_os = "windows") { "recycle bin" } else { "trash" };
            s.manager.prompt = Some(Prompt::Failed { title: format!("Could not move '{}'", path.file_name().unwrap_or(path.as_os_str()).to_string_lossy()), message: format!("Can not move '{}' to {place}.\n{cause}", path.display()) });
        }
    }
}

fn move_to_trash(path: &Path) -> Result<(), String> {
    if rune::is_headless() {
        return Err("A headless run does not move files to the trash.".to_owned());
    }
    let mut command = if cfg!(target_os = "windows") {
        let mut command = Command::new("powershell");
        command.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Add-Type -AssemblyName Microsoft.VisualBasic; [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($env:KELVIN_TRASH, 'OnlyErrorDialogs', 'SendToRecycleBin')",
        ]);
        command.env("KELVIN_TRASH", path);
        command
    } else if cfg!(target_os = "macos") {
        let mut command = Command::new("osascript");
        command.args(["-e", "on run argv", "-e", "tell application \"Finder\" to delete POSIX file (item 1 of argv)", "-e", "end run"]).arg(path);
        command
    } else {
        let mut command = Command::new("gio");
        command.arg("trash").arg(path);
        command
    };
    let output = kelvin_engine::command_line::without_a_window(&mut command).output().map_err(|error| error.to_string())?;
    if output.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&output.stderr).trim().to_owned()) }
}

pub(crate) fn text_editor() -> Option<String> {
    let mut common = new_common_settings();
    let _ = common.load_from_file(user_settings_dir().as_deref());
    Some(common.values.system_text_editor).filter(|editor| !editor.is_empty()).or_else(|| std::env::var("EDITOR").ok().filter(|editor| !editor.is_empty()))
}

pub fn set_text_editor(editor: &str) {
    if rune::is_headless() {
        return;
    }
    let dir = user_settings_dir();
    let mut common = new_common_settings();
    let _ = common.load_from_file(dir.as_deref());
    common.values.system_text_editor = editor.to_owned();
    common.save_to_file(dir.as_deref(), false);
}

pub fn edit_in_text_editor(s: &mut State, paths: &[PathBuf]) {
    edit_with(s, text_editor(), paths);
}

pub(super) fn edit_with(s: &mut State, editor: Option<String>, paths: &[PathBuf]) {
    if !paths.is_empty() && s.refused_view_only("Text editor not opened") {
        return;
    }
    match editor {
        Some(editor) => {
            if let Err(error) = open_with(&editor, paths) {
                s.say(Kind::Refusal { near: None }, "Text editor", format!("Could not start the text editor: {error}"));
            }
        }
        None => s.manager.prompt = Some(Prompt::ChooseEditor { files: paths.to_vec() }),
    }
}

pub fn open_with(editor: &str, paths: &[PathBuf]) -> std::io::Result<()> {
    if rune::is_headless() {
        return Ok(());
    }
    start_editor(editor, paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Escaped(PathBuf);

    impl Drop for Escaped {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn two_files() -> (std::path::PathBuf, PathBuf, PathBuf) {
        let dir = crate::test_ref::scratch("tree-rename");
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        std::fs::write(&a, "A").unwrap();
        std::fs::write(&b, "B").unwrap();
        (dir, a, b)
    }

    #[test]
    fn rename_onto_an_existing_file_is_refused_and_keeps_both_files() {
        let (dir, a, b) = two_files();
        let mut s = State::blank();
        assert_eq!(rename(&mut s, &a, "b.txt"), Err("A file with this name already exists.".to_owned()));
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "A");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "B");
        let fab = dir.join("Fab.pdf");
        std::fs::write(&fab, "pdf").unwrap();
        assert_eq!(rename(&mut s, &fab, "fab.pdf"), Ok(()));
        let mut names: Vec<String> =
            std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.retain(|name| name.eq_ignore_ascii_case("fab.pdf"));
        assert_eq!(names, ["fab.pdf"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_name_with_a_separator_is_not_a_rename_into_another_folder() {
        let (dir, a, _) = two_files();
        let escaped = Escaped(std::env::temp_dir().join(format!("kelvin-tree-escape-{}.txt", std::process::id())));
        let escape_name = format!("../kelvin-tree-escape-{}.txt", std::process::id());
        let mut s = State::blank();
        for bad in [escape_name.as_str(), "a/b", "a\\b", "..", ".", ""] {
            assert_eq!(rename(&mut s, &a, bad), Err("Names cannot contain path separators.".to_owned()), "{bad:?}");
        }
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "A");
        assert!(!escaped.0.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

pub(crate) fn start_editor(editor: &str, paths: &[PathBuf]) -> std::io::Result<()> {
    let (program, first) = match editor.split_once(' ') {
        Some((program, rest)) if !Path::new(editor).exists() => (program.to_owned(), Some(rest.to_owned())),
        _ => (editor.to_owned(), None),
    };
    let mut first_error: Option<std::io::Error> = None;
    let mut launch = |path: Option<&Path>| {
        if let Err(error) = Command::new(&program).args(&first).args(path).spawn() {
            first_error.get_or_insert(error);
        }
    };
    if paths.is_empty() {
        launch(None);
    }
    paths.iter().filter(|path| !path.as_os_str().is_empty()).for_each(|path| launch(Some(path)));
    match first_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}
