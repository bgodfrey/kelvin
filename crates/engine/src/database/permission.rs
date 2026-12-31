use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use super::connection::is_embedded;
use super::lib_settings::DatabaseSource;

const ALLOWED_FILE: &str = "allowed_databases.json";

pub const REFUSAL: &str = "this project's database library needs your permission, because an ODBC connection can run code. Open the library's settings in Manage Symbol Libraries and press Test connection to allow it";

fn list(settings_dir: &Path) -> PathBuf {
    settings_dir.join(ALLOWED_FILE)
}

pub(super) fn expanded_connection_string(library: &Path, source: &DatabaseSource) -> String {
    let base_path = library.parent().map(|parent| parent.to_string_lossy().into_owned()).unwrap_or_default();
    source.connection_string.replace("${CWD}", &base_path)
}

fn mark(library: &Path, source: &DatabaseSource) -> String {
    let connection_string = expanded_connection_string(library, source);
    let library = std::fs::canonicalize(library).unwrap_or_else(|_| library.to_path_buf());
    let parts = [&*library.to_string_lossy(), &connection_string, &source.dsn, &source.username].map(|part| format!("{}:{part}", part.len()));
    crate::vcs::sha256::hash256_hex_string(parts.concat().as_bytes())
}

fn read(settings_dir: &Path) -> io::Result<BTreeSet<String>> {
    match std::fs::read(list(settings_dir)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(BTreeSet::new()),
        Err(error) => Err(error),
    }
}

pub fn is_allowed(settings_dir: Option<&Path>, library: &Path, source: &DatabaseSource) -> bool {
    is_embedded(&expanded_connection_string(library, source)) || settings_dir.is_some_and(|dir| read(dir).is_ok_and(|allowed| allowed.contains(&mark(library, source))))
}

pub fn allow(settings_dir: &Path, library: &Path, source: &DatabaseSource) -> io::Result<()> {
    let mut allowed = read(settings_dir)?;
    if allowed.insert(mark(library, source)) {
        std::fs::create_dir_all(settings_dir)?;
        crate::atomic_file::write(&list(settings_dir), serde_json::to_string_pretty(&allowed)?.as_bytes())?;
    }
    Ok(())
}
