// Port of KiCad 10.0.8 common/dialogs/panel_plugin_settings.cpp (validatePythonInterpreter, OnBtnDetectAutomaticallyClicked).

use crate::shell::explain::{ErrorKind, explain};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{TryRecvError, channel};

use kelvin_engine::settings::session_values::find_python_interpreter;
use serde_json::Value;

use super::pages::{File, PAGES, Row};
use super::{Preferences, panel};
use crate::shell::State;

pub(super) const PATH: &str = "api.interpreter_path";

pub fn browse_python(tx: &mut rune::Tx) {
    let options = rune::FileDialogOptions { title: "Python Interpreter".into(), ..rune::FileDialogOptions::default() };
    tx.open_file(options, |s: &mut State, result: rune::FileDialogResult, _: &mut rune::Tx| {
        if let Ok(Some(path)) = result {
            s.preferences_set_interpreter(path.to_string_lossy().into_owned());
        }
    });
}

fn python_version(interpreter: &str) -> Option<String> {
    if !Path::new(interpreter).is_file() {
        return None;
    }
    let mut command = Command::new(interpreter);
    command.arg("--version").stdin(Stdio::null()).stderr(Stdio::null());
    kelvin_engine::offline::tell_child(&mut command);
    let output = kelvin_engine::command_line::without_a_window(&mut command).output().ok().filter(|output| output.status.success())?;
    Some(String::from_utf8_lossy(&output.stdout).trim().to_owned()).filter(|version| version.contains("Python 3"))
}

pub fn valid_interpreter(interpreter: &str) -> bool {
    python_version(interpreter).is_some()
}

fn quick_status(enabled: bool, interpreter: &str) -> Option<String> {
    if !enabled {
        return Some("Enable the KiCad API to run external Python plugins.".to_owned());
    }
    if !Path::new(interpreter).is_file() {
        return Some("Choose a Python 3 interpreter to run external plugins.".to_owned());
    }
    None
}

pub fn status(enabled: bool, interpreter: &str) -> String {
    if let Some(message) = quick_status(enabled, interpreter) {
        return message;
    }
    match python_version(interpreter) {
        Some(version) => format!("Found {version}"),
        None => explain(ErrorKind::Plugin, "The interpreter did not report Python 3.", Some(Path::new(interpreter))).cause,
    }
}

impl Preferences {
    pub fn api_status(&self) -> String {
        let enabled = self.json(File::Common, "api.enable_server").and_then(Value::as_bool).unwrap_or(false);
        match (&self.api_socket, enabled) {
            (Some(socket), true) => format!("Listening at {socket}"),
            _ => String::new(),
        }
    }

    pub fn python_status(&self) -> String {
        let file = PAGES[self.page].file;
        let enabled = self.json(file, "api.enable_server").and_then(Value::as_bool).unwrap_or(false);
        let interpreter = self.json(file, PATH).and_then(Value::as_str).unwrap_or_default().to_owned();
        let mut cache = self.python_checked.borrow_mut();
        match cache.as_ref() {
            Some((was_enabled, was_interpreter, message)) if *was_enabled == enabled && *was_interpreter == interpreter => return message.clone(),
            _ => {}
        }
        if let Some(message) = quick_status(enabled, &interpreter) {
            *cache = Some((enabled, interpreter, message.clone()));
            return message;
        }
        let mut pending = self.python_pending.borrow_mut();
        if pending.as_ref().is_none_or(|(key, _)| *key != (enabled, interpreter.clone())) {
            let (sender, receiver) = channel();
            let path = interpreter.clone();
            std::thread::spawn(move || drop(sender.send(status(true, &path))));
            *pending = Some(((enabled, interpreter), receiver));
        }
        "Checking the Python interpreter…".to_owned()
    }

    pub fn interpreter_valid(&self, interpreter: &str) -> bool {
        match self.python_checked.borrow().as_ref() {
            Some((true, checked, message)) if checked == interpreter => message.starts_with("Found "),
            _ => valid_interpreter(interpreter),
        }
    }
}

impl State {
    pub fn take_python_check(&mut self) -> bool {
        let Some(preferences) = self.preferences.as_ref() else { return false };
        let mut pending = preferences.python_pending.borrow_mut();
        let Some((key, receiver)) = pending.as_ref() else { return false };
        let received = if rune::is_headless() { receiver.recv().map_err(|_| TryRecvError::Disconnected) } else { receiver.try_recv() };
        match received {
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                *pending = None;
                false
            }
            Ok(message) => {
                let (enabled, interpreter) = key.clone();
                *preferences.python_checked.borrow_mut() = Some((enabled, interpreter, message));
                *pending = None;
                true
            }
        }
    }

    pub fn preferences_detect_python(&mut self) {
        let found = find_python_interpreter();
        if !found.is_empty() {
            self.preferences_set_interpreter(found);
        }
    }

    pub fn preferences_set_interpreter(&mut self, found: String) {
        let preferences = panel(self);
        let Some((page, row)) = PAGES.iter().enumerate().find_map(|(page, section)| {
            section.rows.iter().position(|row| matches!(row, Row::Text(_, PATH))).map(|row| (page, row))
        }) else { return };
        let file = PAGES[page].file;
        preferences.edits[page][row] = rune::TextEdit::new(&found);
        preferences.put(file, PATH, Value::String(found));
    }
}
