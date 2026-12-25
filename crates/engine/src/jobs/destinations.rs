// Port of KiCad 10.0.8 common/jobs/jobs_output_folder.cpp, common/jobs/jobs_output_archive.cpp and the copy and zip
// functions of common/gestfich.cpp (CopyDirectory, CopyFilesOrDirectory, AddDirectoryToZip).

use std::fs;
use std::path::{Path, PathBuf};

const DOS_DATE: u16 = (1 << 5) | 1;

fn sorted_entries(directory: &Path) -> Option<Vec<fs::DirEntry>> {
    let mut entries: Vec<fs::DirEntry> = fs::read_dir(directory).ok()?.filter_map(Result::ok).collect();
    entries.sort_by_key(|entry| entry.file_name().to_string_lossy().to_lowercase());
    Some(entries)
}

pub fn copy_directory(source: &Path, destination: &Path, paths_with_overwrite_disallowed: &[PathBuf]) -> bool {
    let Some(entries) = sorted_entries(source) else { return false };
    if fs::create_dir_all(destination).is_err() {
        return false;
    }
    for entry in entries {
        let source_path = source.join(entry.file_name());
        let destination_path = destination.join(entry.file_name());
        if source_path.is_dir() {
            if !copy_directory(&source_path, &destination_path, paths_with_overwrite_disallowed) {
                return false;
            }
        } else {
            let keeps_existing = paths_with_overwrite_disallowed.contains(&source_path) && destination_path.exists();
            if !keeps_existing && fs::copy(&source_path, &destination_path).is_err() {
                return false;
            }
        }
    }
    true
}

fn matches_pattern(name: &str, pattern: &str) -> bool {
    fn matches(name: &[char], pattern: &[char]) -> bool {
        match pattern.split_first() {
            None => name.is_empty(),
            Some(('*', rest)) => (0..=name.len()).any(|skip| matches(&name[skip..], rest)),
            Some(('?', rest)) => !name.is_empty() && matches(&name[1..], rest),
            Some((c, rest)) => name.first().is_some_and(|n| n.to_lowercase().eq(c.to_lowercase())) && matches(&name[1..], rest),
        }
    }
    let name: Vec<char> = name.chars().collect();
    let pattern: Vec<char> = pattern.chars().collect();
    matches(&name, &pattern)
}

fn copy_file(source: &Path, destination: &Path, allow_overwrites: bool, written: &mut Vec<PathBuf>) -> bool {
    if !allow_overwrites && destination.exists() {
        return false;
    }
    if fs::copy(source, destination).is_err() {
        return false;
    }
    written.push(destination.to_path_buf());
    true
}

fn copy_matching_entries(source: &Path, pattern: &str, destination: &Path, allow_overwrites: bool, written: &mut Vec<PathBuf>) -> bool {
    let Some(entries) = sorted_entries(source) else { return false };
    let mut success = true;
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !pattern.is_empty() && !matches_pattern(&name, pattern) {
            continue;
        }
        if matches_pattern(&name, "*.lck") {
            continue;
        }
        let entry_source = source.join(&name);
        if entry_source.is_dir() {
            if !copy_files_or_directory(&entry_source.to_string_lossy(), destination, allow_overwrites, written) {
                success = false;
            }
        } else if !copy_file(&entry_source, &destination.join(&name), allow_overwrites, written) {
            success = false;
        }
    }
    success
}

fn full_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or("")
}

pub fn copy_files_or_directory(source: &str, destination: &Path, allow_overwrites: bool, written: &mut Vec<PathBuf>) -> bool {
    let source_path = PathBuf::from(source);
    let source_is_directory = source_path.is_dir();
    let base_destination = if source_is_directory { destination.join(full_name(source)) } else { destination.to_path_buf() };
    if fs::create_dir_all(&base_destination).is_err() {
        return false;
    }
    if source_is_directory {
        return copy_matching_entries(&source_path, "", &base_destination, allow_overwrites, written);
    }
    let name = full_name(source);
    if name.contains(['*', '?']) {
        let directory = source_path.parent().map(Path::to_path_buf).unwrap_or_default();
        if !directory.is_dir() {
            return false;
        }
        return copy_matching_entries(&directory, name, &base_destination, allow_overwrites, written);
    }
    copy_file(&source_path, &base_destination.join(name), allow_overwrites, written)
}

fn crc32(bytes: &[u8]) -> u32 {
    crate::project::zip::crc32(bytes)
}

struct CentralEntry {
    name: String,
    crc: u32,
    compressed: u32,
    size: u32,
    method: u16,
    offset: u32,
}

#[derive(Default)]
struct ZipWriter {
    bytes: Vec<u8>,
    entries: Vec<CentralEntry>,
}

impl ZipWriter {
    fn put(&mut self, name: &str, data: &[u8]) {
        let is_directory = name.ends_with('/');
        let (method, stored) = if is_directory { (0u16, Vec::new()) } else { (8u16, miniz_oxide::deflate::compress_to_vec(data, 6)) };
        let entry = CentralEntry {
            name: name.to_string(),
            crc: crc32(data),
            compressed: stored.len() as u32,
            size: data.len() as u32,
            method,
            offset: self.bytes.len() as u32,
        };
        self.bytes.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        self.bytes.extend_from_slice(&20u16.to_le_bytes());
        self.bytes.extend_from_slice(&0x0800u16.to_le_bytes());
        self.bytes.extend_from_slice(&method.to_le_bytes());
        self.bytes.extend_from_slice(&0u16.to_le_bytes());
        self.bytes.extend_from_slice(&DOS_DATE.to_le_bytes());
        self.bytes.extend_from_slice(&entry.crc.to_le_bytes());
        self.bytes.extend_from_slice(&entry.compressed.to_le_bytes());
        self.bytes.extend_from_slice(&entry.size.to_le_bytes());
        self.bytes.extend_from_slice(&(name.len() as u16).to_le_bytes());
        self.bytes.extend_from_slice(&0u16.to_le_bytes());
        self.bytes.extend_from_slice(name.as_bytes());
        self.bytes.extend_from_slice(&stored);
        self.entries.push(entry);
    }

    fn finish(mut self) -> Vec<u8> {
        let directory_start = self.bytes.len() as u32;
        for entry in &self.entries {
            self.bytes.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            self.bytes.extend_from_slice(&20u16.to_le_bytes());
            self.bytes.extend_from_slice(&20u16.to_le_bytes());
            self.bytes.extend_from_slice(&0x0800u16.to_le_bytes());
            self.bytes.extend_from_slice(&entry.method.to_le_bytes());
            self.bytes.extend_from_slice(&0u16.to_le_bytes());
            self.bytes.extend_from_slice(&DOS_DATE.to_le_bytes());
            self.bytes.extend_from_slice(&entry.crc.to_le_bytes());
            self.bytes.extend_from_slice(&entry.compressed.to_le_bytes());
            self.bytes.extend_from_slice(&entry.size.to_le_bytes());
            self.bytes.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
            self.bytes.extend_from_slice(&[0u8; 8]);
            self.bytes.extend_from_slice(&(if entry.name.ends_with('/') { 0x10u32 } else { 0 }).to_le_bytes());
            self.bytes.extend_from_slice(&entry.offset.to_le_bytes());
            self.bytes.extend_from_slice(entry.name.as_bytes());
        }
        let directory_size = self.bytes.len() as u32 - directory_start;
        self.bytes.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        self.bytes.extend_from_slice(&[0u8; 4]);
        self.bytes.extend_from_slice(&(self.entries.len() as u16).to_le_bytes());
        self.bytes.extend_from_slice(&(self.entries.len() as u16).to_le_bytes());
        self.bytes.extend_from_slice(&directory_size.to_le_bytes());
        self.bytes.extend_from_slice(&directory_start.to_le_bytes());
        self.bytes.extend_from_slice(&0u16.to_le_bytes());
        self.bytes
    }
}

fn add_directory_to_zip(zip: &mut ZipWriter, source: &Path, parent: &str) -> bool {
    let Some(entries) = sorted_entries(source) else { return false };
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let source_path = source.join(&name);
        let zip_path = format!("{parent}{name}");
        if source_path.is_dir() {
            zip.put(&format!("{zip_path}/"), &[]);
            if !add_directory_to_zip(zip, &source_path, &format!("{zip_path}/")) {
                return false;
            }
        } else {
            let Ok(data) = fs::read(&source_path) else { return false };
            zip.put(&zip_path, &data);
        }
    }
    true
}

pub fn handle_folder_outputs(temp_path: &Path, output_path: &Path, paths_with_overwrite_disallowed: &[PathBuf]) -> Option<PathBuf> {
    if !output_path.is_dir() && fs::create_dir_all(output_path).is_err() {
        return None;
    }
    copy_directory(temp_path, output_path, paths_with_overwrite_disallowed).then(|| output_path.to_path_buf())
}

fn ensure_zip_extension(path: &str) -> String {
    if path.to_lowercase().rsplit('.').next() == Some("zip") {
        return path.to_string();
    }
    if path.ends_with('.') { format!("{path}zip") } else { format!("{path}.zip") }
}

pub fn handle_archive_outputs(temp_path: &Path, output_path: &str) -> Option<PathBuf> {
    let output = PathBuf::from(ensure_zip_extension(output_path));
    if let Some(parent) = output.parent().filter(|parent| !parent.as_os_str().is_empty() && !parent.is_dir())
        && fs::create_dir_all(parent).is_err()
    {
        return None;
    }
    let mut zip = ZipWriter::default();
    let added = add_directory_to_zip(&mut zip, temp_path, "");
    let written = crate::atomic_file::write(&output, &zip.finish()).is_ok();
    (added && written).then_some(output)
}
