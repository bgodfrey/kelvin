// Port of KiCad 10.0.8 pcbnew/python/scripting/pcb_scripting_tool.cpp (SCRIPTING_TOOL::ShowPluginFolder) and scripting/python_scripting.cpp (SCRIPTING::PyPluginsPath, USER): Open Plugin Directory opens the user plugin directory in the file manager.

use std::path::{Path, PathBuf};

use kelvin_engine::project::platform::user_document_path;

use super::State;
use crate::shell::feedback::Kind;

pub fn plugin_directory() -> Option<PathBuf> {
    Some(user_document_path()?.join("scripting").join("plugins"))
}

pub fn launch_directory(directory: &Path, launch: impl Fn(&Path) -> bool) -> Option<String> {
    (!launch(directory)).then(|| format!("Unable to open plugin directory '{}'.", directory.display()))
}

pub fn make_and_launch(directory: &Path, launch: impl Fn(&Path) -> bool) -> Option<String> {
    if std::fs::create_dir_all(directory).is_err() {
        return Some(format!("Unable to create plugin directory '{}'.", directory.display()));
    }
    launch_directory(directory, launch)
}

fn system_launch(path: &Path) -> bool {
    rune::is_headless() || cfg!(test) || crate::project_manager::files::open_in_system(path.as_os_str())
}

impl State {
    pub fn open_plugin_directory(&mut self) {
        let Some(directory) = plugin_directory() else { return };
        self.show_plugin_folder(directory, system_launch);
    }

    pub(super) fn show_plugin_folder(&mut self, directory: PathBuf, launch: impl Fn(&Path) -> bool + 'static) {
        if directory.is_dir() {
            if let Some(message) = launch_directory(&directory, launch) {
                self.say(Kind::Info, "Plugin Folder", message);
            }
            return;
        }
        let question = format!("The plugin folder '{}' does not exist. Create it?", directory.display());
        super::confirm::is_ok(self, "Plugin folder", &question, "Create folder", move |s, create| {
            if create && let Some(message) = make_and_launch(&directory, launch) {
                s.say(Kind::Info, "Plugin Folder", message);
            }
        });
    }
}
