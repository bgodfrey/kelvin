pub mod advice;
pub mod assembly;
pub mod bundle;
pub mod canvas;
pub mod checks;
pub mod choice;
pub mod cliffs;
pub mod fabrication_md;
pub mod house;
pub(crate) mod house_rules;
pub mod ibom;
pub mod order;
pub mod order_sheet;
pub mod panel;
pub mod parts_order;
mod preflight;
pub mod ready;
pub mod rotations;
pub mod stackup;
pub mod stitch;
pub mod versions;

use std::fmt;
use std::path::PathBuf;

#[derive(Debug)]
pub enum FabError {
    Load(String),
    Io(PathBuf, std::io::Error),
    Export(String),
    Invalid(String),
}

impl fmt::Display for FabError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FabError::Load(message) | FabError::Export(message) | FabError::Invalid(message) => f.write_str(message),
            FabError::Io(path, error) => write!(f, "{}: {error}", path.display()),
        }
    }
}

impl std::error::Error for FabError {}

pub(crate) fn write(path: &std::path::Path, bytes: &[u8]) -> Result<(), FabError> {
    crate::atomic_file::write(path, bytes).map_err(|error| FabError::Io(path.to_path_buf(), error))
}

pub(crate) struct Staging(PathBuf);

impl Staging {
    pub(crate) fn create(directory: PathBuf) -> Result<Staging, FabError> {
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).map_err(|error| FabError::Io(directory.clone(), error))?;
        Ok(Staging(directory))
    }

    pub(crate) fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn mm(iu: i64) -> f64 {
    iu as f64 / 1e6
}

pub(crate) fn csv_row(cells: &[&str]) -> String {
    let mut row = String::new();
    for (index, cell) in cells.iter().enumerate() {
        if index > 0 {
            row.push(',');
        }
        if cell.contains([',', '"', '\n', '\r']) || cell.starts_with(' ') || cell.ends_with(' ') {
            row.push('"');
            row.push_str(&cell.replace('"', "\"\""));
            row.push('"');
        } else {
            row.push_str(cell);
        }
    }
    row.push_str("\r\n");
    row
}

#[cfg(test)]
mod tests {
    use super::csv_row;

    #[test]
    fn cells_with_separators_are_quoted() {
        assert_eq!(csv_row(&["10k", "R1,R2", "5\" screen", ""]), "10k,\"R1,R2\",\"5\"\" screen\",\r\n");
    }
}
