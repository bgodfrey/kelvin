// Port of KiCad 10.0.8 eeschema/dialogs/dialog_database_lib_settings.cpp (TransferDataToWindow, OnBtnTest, OnBtnReloadConfig, hasPotentiallyValidConfig): the connection, the libraries and the cache of a database library, with the test of the connection.

pub mod scenes;
mod view;

use crate::shell::explain::{ErrorKind, explain};
use std::path::{Path, PathBuf};

use kelvin_engine::database::lib_settings::{DatabaseCacheSettings, DatabaseLibSettings, DatabaseSource};
use kelvin_engine::database::permission;
use kelvin_engine::database::sch_io_database::SchIoDatabase;
use kelvin_engine::project::user_settings_dir;
use rune::TextEdit;
use rune_kit::Kit;

pub use view::view;

use crate::shell::State;
use crate::theme::kit;

pub const TITLE: &str = "Database Library Settings";

pub struct DatabaseSettingsDialog {
    pub path: PathBuf,
    by_string: bool,
    dsn: TextEdit,
    username: TextEdit,
    password: TextEdit,
    connection_string: TextEdit,
    pub cache: DatabaseCacheSettings,
    pub plugin: SchIoDatabase,
    pub load_error: Option<String>,
    pub connection_status: String,
    details: Option<String>,
    pub libraries_status: String,
    pub kit: Kit,
}

impl DatabaseSettingsDialog {
    fn has_potentially_valid_config(&self) -> bool {
        let value = if self.by_string { &self.connection_string.text } else { &self.dsn.text };
        self.load_error.is_none() && !value.trim().is_empty()
    }

    fn edited(&mut self) {
        self.connection_status.clear();
        self.libraries_status.clear();
        if self.load_error.is_none() {
            self.details = None;
        }
    }

    fn select_mode(&mut self, by_string: bool) {
        if self.by_string != by_string {
            self.by_string = by_string;
            self.connection_string.set_revealed(false);
            self.edited();
        }
    }

    fn connection_failed(&mut self, mut message: String) {
        for secret in [&self.connection_string.text, &self.password.text] {
            if !secret.is_empty() {
                message = message.replace(secret.as_str(), "••••");
            }
        }
        let missing = message.contains("IM002") || message.to_ascii_lowercase().contains("data source name not found");
        let issue = explain(ErrorKind::Driver, &message, None);
        self.connection_status = if self.by_string {
            "Could not connect with this connection string.".to_owned()
        } else if missing {
            format!("The DSN “{}” is not set up on this computer.", self.dsn.text.trim())
        } else {
            format!("Could not connect to the DSN “{}”.", self.dsn.text.trim())
        };
        self.details = Some(issue.details);
    }
}

fn dialog(s: &mut State) -> &mut DatabaseSettingsDialog {
    s.database_settings.as_mut().expect("the database library settings are open")
}

fn read_settings(path: &Path) -> (DatabaseLibSettings, Option<crate::shell::explain::Explained>) {
    let mut settings = DatabaseLibSettings::new(path);
    let issue = settings.load_from_file().err().map(|error| explain(ErrorKind::CannotRead, &error.to_string(), Some(path)));
    (settings, issue)
}

impl State {
    pub fn open_database_settings(&mut self, path: &Path) {
        self.load_database_settings(path);
        self.database_settings_test_if_allowed();
    }

    fn database_settings_test_if_allowed(&mut self) {
        let opened = dialog(self);
        let source = opened.plugin.settings.as_ref().map(|settings| settings.source.clone()).unwrap_or_default();
        if permission::is_allowed(user_settings_dir().as_deref(), &opened.path, &source) {
            self.database_settings_test();
        } else if opened.has_potentially_valid_config() {
            opened.connection_status = "Not connected. An ODBC connection can run code from the library's author. Test connection allows it.".to_owned();
        }
    }

    pub fn database_settings_allow_and_test(&mut self) {
        let opened = dialog(self);
        let (settings, issue) = read_settings(&opened.path);
        let source = settings.source;
        let unchanged = if opened.by_string {
            opened.connection_string.text == source.connection_string
        } else {
            source.connection_string.is_empty() && opened.dsn.text.trim() == source.dsn && opened.username.text == source.username
        };
        let saved = match user_settings_dir() {
            Some(dir) if issue.is_none() && unchanged && !permission::is_allowed(Some(&dir), &opened.path, &source) => permission::allow(&dir, &opened.path, &source),
            _ => Ok(()),
        };
        if let Err(error) = saved {
            opened.connection_status = "Kelvin could not save your permission for this library.".to_owned();
            opened.details = Some(error.to_string());
            return;
        }
        self.database_settings_test();
    }

    fn load_database_settings(&mut self, path: &Path) {
        let kit = kit(&self.theme.c);
        let (settings, issue) = read_settings(path);
        let source = &settings.source;
        let mut opened = DatabaseSettingsDialog {
            path: path.to_owned(),
            by_string: !source.connection_string.is_empty(),
            dsn: TextEdit::new(&source.dsn),
            username: TextEdit::new(&source.username),
            password: TextEdit::new(&source.password).secure(),
            connection_string: TextEdit::new(&source.connection_string).secure(),
            cache: settings.cache,
            plugin: SchIoDatabase::new(),
            details: issue.as_ref().map(|error| error.details.clone()),
            load_error: issue.map(|error| error.cause),
            connection_status: String::new(),
            libraries_status: String::new(),
            kit,
        };
        opened.plugin.settings = Some(settings);
        self.database_settings = Some(Box::new(opened));
    }

    pub fn database_settings_test(&mut self) {
        let opened = dialog(self);
        if !opened.has_potentially_valid_config() {
            return;
        }
        opened.edited();
        let mut settings = opened.plugin.settings.take().expect("the library settings are loaded");
        let timeout = settings.source.timeout;
        settings.source = if opened.by_string {
            DatabaseSource { connection_string: opened.connection_string.text.clone(), timeout, ..DatabaseSource::default() }
        } else {
            DatabaseSource { dsn: opened.dsn.text.trim().to_owned(), username: opened.username.text.clone(), password: opened.password.text.clone(), timeout, ..DatabaseSource::default() }
        };
        opened.plugin = SchIoDatabase::new();
        opened.plugin.settings = Some(settings);
        if kelvin_engine::offline::network_is_forbidden() {
            let driver = opened.connection_string.text.split(';').next().unwrap_or_default().trim();
            if !opened.by_string || !(driver.eq_ignore_ascii_case("Driver={SQLite3}") || driver.eq_ignore_ascii_case("Driver=SQLite3")) {
                opened.connection_status = if opened.by_string { "Connection testing is offline.".to_owned() } else { format!("Cannot test the DSN “{}” while offline.", opened.dsn.text.trim()) };
                opened.details = Some(kelvin_engine::offline::REFUSAL.to_owned());
                return;
            }
        }
        match opened.plugin.test_connection() {
            Ok(()) => {
                opened.details = None;
                opened.connection_status = "Connected to the database.".to_owned();
                match opened.plugin.get_sub_library_names() {
                    Ok(names) => opened.libraries_status = format!("Loaded {} libraries", names.len()),
                    Err(error) => {
                        let issue = explain(ErrorKind::CannotRead, &error.to_string(), Some(&opened.path));
                        opened.libraries_status = issue.cause;
                        opened.details = Some(issue.details);
                    }
                }
            }
            Err(error) => opened.connection_failed(error.into()),
        }
    }

    pub fn database_settings_reload(&mut self) {
        let opened = dialog(self);
        let (settings, issue) = read_settings(&opened.path);
        if let Some(issue) = issue {
            opened.edited();
            opened.load_error = Some(issue.cause);
            opened.details = Some(issue.details);
            return;
        }
        if opened.load_error.is_some() && [&opened.dsn, &opened.username, &opened.password, &opened.connection_string].iter().all(|edit| edit.text.is_empty()) {
            opened.by_string = !settings.source.connection_string.is_empty();
            opened.dsn.replace_text(&settings.source.dsn);
            opened.username.replace_text(&settings.source.username);
            opened.password.replace_text(&settings.source.password);
            opened.connection_string.replace_text(&settings.source.connection_string);
            opened.connection_string.set_revealed(false);
        }
        opened.cache = settings.cache;
        opened.plugin.settings = Some(settings);
        opened.load_error = None;
        opened.edited();
        self.database_settings_test_if_allowed();
    }

    pub fn close_database_settings(&mut self) {
        self.database_settings = None;
    }
}
