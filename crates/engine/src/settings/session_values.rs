// Port of KiCad 10.0.8 scripting/python_manager.cpp (FindPythonInterpreter) and common/pgm_base.cpp (InitPgm, SaveCommonSettings).

use std::process::Command;

use super::common_settings::CommonSettings;
use crate::project::env_vars::stock_data_dir;

fn first_output_line(program: &str, arguments: &[&str]) -> Option<String> {
    let output = crate::command_line::without_a_window(&mut Command::new(program)).args(arguments).output().ok().filter(|output| output.status.success())?;
    String::from_utf8_lossy(&output.stdout).lines().map(str::trim).find(|line| !line.is_empty()).map(str::to_string)
}

fn python_of_the_install() -> Option<String> {
    let beside_program = std::env::current_exe().ok().and_then(|program| program.parent().map(|folder| folder.join("pythonw.exe")));
    let in_install = stock_data_dir().and_then(|stock| stock.parent()?.parent().map(|install| install.join("bin").join("pythonw.exe")));
    [beside_program, in_install].into_iter().flatten().find(|path| path.is_file()).map(|path| path.to_string_lossy().replace('/', "\\"))
}

pub fn find_python_interpreter() -> String {
    if cfg!(windows) {
        return python_of_the_install().or_else(|| first_output_line("where", &["pythonw.exe"])).unwrap_or_default();
    }
    first_output_line("which", &["-a", "python3"]).or_else(|| first_output_line("which", &["-a", "python"])).unwrap_or_default()
}

impl CommonSettings {
    pub fn fill_session_values(&mut self) {
        if self.api_interpreter_path.is_empty() {
            self.api_interpreter_path = find_python_interpreter();
        }
        if let Ok(folder) = std::env::current_dir() {
            self.system_working_dir = folder.to_string_lossy().into_owned();
        }
    }
}

pub fn save_python_interpreter(dir: &std::path::Path, previous: &str, chosen: &str) -> std::io::Result<()> {
    use super::{common_settings::new_common_settings, json_settings::SettingsError};
    use std::io::Error;

    let mut settings = new_common_settings();
    match settings.load_from_file(Some(dir)) {
        Ok(()) | Err(SettingsError::Missing(_)) => {}
        Err(error) => return Err(Error::other(error.to_string())),
    }
    if settings.values.api_interpreter_path == chosen {
        return Ok(());
    }
    if settings.is_future_format || settings.values.api_interpreter_path != previous {
        return Err(Error::other("Python preferences changed. Reopen Kelvin and try again."));
    }
    settings.values.api_interpreter_path = chosen.to_owned();
    if !settings.try_save_to_file(Some(dir), false).map_err(|e| Error::other(e.to_string()))? {
        return Err(Error::other("Check write access to Kelvin’s settings folder."));
    }
    Ok(())
}
