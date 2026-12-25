// Port of the wxWidgets 3.2 behaviour that KiCad 10.0.8 importers reach through wxLogMessage and wxLogError: in
// kicad-cli, wxLogStderr writes each message to stderr behind the local time ("%X", which is HH:MM:SS), and an error
// gets the prefix "Error: ". wxMessageOutputStderr adds a line feed only to a message that does not end with one.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use crate::pcb::export::Severity;
use crate::project::platform::LocalTime;

#[derive(Debug, Default)]
pub struct WxLog {
    pub lines: Vec<String>,
    untimed: bool,
}

impl WxLog {
    pub fn untimed() -> WxLog {
        WxLog { lines: Vec::new(), untimed: true }
    }

    pub fn message(&mut self, text: &str) {
        self.push("", text);
    }

    pub fn warning(&mut self, text: &str) {
        self.push("Warning: ", text);
    }

    pub fn error(&mut self, text: &str) {
        self.push("Error: ", text);
    }

    pub fn report(&mut self, text: &str, severity: Severity) {
        match severity {
            Severity::Error => self.error(text),
            Severity::Warning => self.warning(text),
            Severity::Info | Severity::Action => self.message(text),
        }
    }

    pub fn write_file(&mut self, path: &Path, bytes: &[u8]) {
        self.put_file(File::create(path), path, bytes);
    }

    pub fn append_file(&mut self, path: &Path, bytes: &[u8]) {
        self.put_file(OpenOptions::new().append(true).create(true).open(path), path, bytes);
    }

    fn put_file(&mut self, opened: io::Result<File>, path: &Path, bytes: &[u8]) {
        match opened {
            Err(error) => self.error(&sys_error(&format!("can't open file '{}'", path.display()), &error)),
            Ok(mut file) => {
                if let Err(error) = file.write_all(bytes) {
                    self.error(&sys_error(&format!("Write error on file '{}'", path.display()), &error));
                }
            }
        }
    }

    fn push(&mut self, prefix: &str, text: &str) {
        let line_feed = if text.ends_with('\n') { "" } else { "\n" };
        let time = if self.untimed { String::new() } else { format!("{}: ", timestamp()) };
        self.lines.push(format!("{time}{prefix}{text}{line_feed}"));
    }
}

fn sys_error(what: &str, error: &io::Error) -> String {
    let code = error.raw_os_error().unwrap_or_default();
    let text = error.to_string();
    let text = text.strip_suffix(&format!(" (os error {code})")).unwrap_or(&text);
    format!("{what} (error {code}: {text})")
}

fn timestamp() -> String {
    let LocalTime { hour, minute, second, .. } = LocalTime::now();
    format!("{hour:02}:{minute:02}:{second:02}")
}
