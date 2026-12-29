// Port of KiCad 10.0.8 libs/kiplatform/os/common/io.cpp (MakeSiblingTempPath, OpenUniqueSiblingTempFile, ResolveSymlinkTarget, FlushDirectory, AtomicRename, CommitTempFile, AtomicWriteFile), libs/kiplatform/os/unix/io.cpp (DuplicatePermissions, FlushToDisk) and libs/kiplatform/os/apple/io.mm (FlushToDisk).

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

const TEMP_MARK: &str = ".kicad-save-";

fn sibling_temp_path(target: &Path) -> PathBuf {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut name = target.as_os_str().to_os_string();
    name.push(format!("{TEMP_MARK}{}-{counter}", std::process::id()));
    PathBuf::from(name)
}

fn open_unique_sibling_temp(target: &Path) -> io::Result<(File, PathBuf)> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(if target.is_file() { 0o600 } else { 0o666 });
    }
    for _ in 0..32 {
        let candidate = sibling_temp_path(target);
        match options.open(&candidate) {
            Ok(file) => return Ok((file, candidate)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "Exhausted temp-file retry budget"))
}

fn resolve_symlink_target(path: &Path) -> PathBuf {
    if fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink())
        && let Ok(resolved) = fs::canonicalize(path)
    {
        return resolved;
    }
    path.to_path_buf()
}

fn flush_to_disk(file: &File) -> io::Result<()> {
    let flushed = file.sync_all();
    // Forced by macOS: F_FULLFSYNC, which sync_all uses, is refused by remote volumes and some FUSE mounts.
    #[cfg(target_os = "macos")]
    if flushed.is_err() {
        return fsync(file);
    }
    flushed
}

#[cfg(unix)]
fn fsync(file: &File) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    if unsafe { libc::fsync(file.as_raw_fd()) } == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

fn flush_output(file: &File) -> io::Result<()> {
    // Forced by macOS: F_FULLFSYNC empties the cache of the drive, about 5 ms a file, and an export writes dozens of files that the design can write again.
    #[cfg(target_os = "macos")]
    return fsync(file);
    #[cfg(not(target_os = "macos"))]
    file.sync_all()
}

#[cfg(unix)]
fn flush_directory(directory: &Path) -> io::Result<()> {
    // Forced by NFS and some FUSE mounts: they refuse to open or to fsync a directory.
    let tolerated = |error: &io::Error| matches!(error.raw_os_error(), Some(libc::EINVAL | libc::ENOTSUP));
    File::open(directory).and_then(|handle| fsync(&handle)).or_else(|error| if tolerated(&error) { Ok(()) } else { Err(error) })
}

#[cfg(not(unix))]
fn flush_directory(_: &Path) -> io::Result<()> {
    Ok(())
}

fn commit_temp(temp: &Path, target: &Path) -> io::Result<()> {
    // Forced by cloud drives and FAT volumes: they refuse a change of permissions.
    #[cfg(unix)]
    if let Some(existing) = fs::metadata(target).ok().filter(fs::Metadata::is_file) {
        let _ = fs::set_permissions(temp, existing.permissions());
    }
    fs::rename(temp, target)?;
    let directory = target.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(Path::new("."));
    flush_directory(directory)
}

pub fn write(path: &Path, contents: &[u8]) -> io::Result<()> {
    write_with(path, |file| file.write_all(contents))
}

pub fn write_text(path: &Path, text: &str) -> io::Result<()> {
    write_with(path, |file| crate::richio::write_text_mode(file, text.as_bytes()))
}

pub fn write_output(path: &Path, contents: &[u8]) -> io::Result<()> {
    write_output_with(path, |file| file.write_all(contents))
}

pub(crate) fn write_output_with(path: &Path, fill: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    crate::frame_guard::touch("file write", || path.display().to_string());
    stage(&resolve_symlink_target(path), fill, flush_output)?.commit()
}

pub(crate) fn write_with(path: &Path, fill: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    crate::frame_guard::touch("file write", || path.display().to_string());
    write_to(&resolve_symlink_target(path), fill)
}

pub fn replace_entry(path: &Path, contents: &[u8]) -> io::Result<()> {
    crate::frame_guard::touch("file write", || path.display().to_string());
    write_to(path, |file| file.write_all(contents))
}

fn write_to(target: &Path, fill: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    stage(target, fill, flush_to_disk)?.commit()
}

pub(crate) struct Staged {
    temp: Option<PathBuf>,
    target: PathBuf,
}

impl Staged {
    pub(crate) fn commit(mut self) -> io::Result<()> {
        let result = commit_temp(self.temp.as_ref().unwrap(), &self.target);
        if result.is_ok() {
            self.temp = None;
        }
        result
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if let Some(temp) = &self.temp {
            let _ = fs::remove_file(temp);
        }
    }
}

pub(crate) fn stage_bytes(path: &Path, bytes: &[u8]) -> io::Result<Staged> {
    stage(&resolve_symlink_target(path), |file| file.write_all(bytes), flush_to_disk)
}

fn stage(target: &Path, fill: impl FnOnce(&mut File) -> io::Result<()>, flush: fn(&File) -> io::Result<()>) -> io::Result<Staged> {
    refuse_read_only(target)?;
    let (mut file, temp) = open_unique_sibling_temp(target)?;
    let staged = Staged { temp: Some(temp), target: target.to_owned() };
    let result = fill(&mut file).and_then(|()| flush(&file));
    drop(file);
    result.map(|()| staged)
}

pub fn copy(source: &Path, target: &Path) -> io::Result<()> {
    crate::frame_guard::touch("file read", || source.display().to_string());
    write(target, &fs::read(source)?)
}

fn check_access(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        if unsafe { libc::access(name.as_ptr(), libc::W_OK) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(unix))]
    if fs::metadata(path)?.permissions().readonly() { Err(io::Error::from(io::ErrorKind::PermissionDenied)) } else { Ok(()) }
}

pub fn is_writable(path: &Path) -> bool {
    check_access(path).is_ok()
}

fn refuse_read_only(path: &Path) -> io::Result<()> {
    if path.is_file() { check_access(path) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;


    fn names(directory: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(directory).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[cfg(unix)]
    #[test]
    fn a_write_through_a_symlink_reaches_the_referent_keeps_its_mode_and_leaves_no_temp_file() {
        use std::os::unix::fs::PermissionsExt;
        let directory = crate::test_ref::scratch("link");
        let shared = directory.join("shared.kicad_pcb");
        fs::write(&shared, "old").unwrap();
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o640)).unwrap();
        let link = directory.join("board.kicad_pcb");
        std::os::unix::fs::symlink(&shared, &link).unwrap();
        fs::write(directory.join("board.kicad_pcb.tmp"), "the user's own file").unwrap();
        write(&link, b"new").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "the link stays a link");
        assert_eq!(fs::read_to_string(&shared).unwrap(), "new");
        assert_eq!(fs::metadata(&shared).unwrap().permissions().mode() & 0o777, 0o640);
        assert_eq!(fs::read_to_string(directory.join("board.kicad_pcb.tmp")).unwrap(), "the user's own file");
        assert_eq!(names(&directory), ["board.kicad_pcb", "board.kicad_pcb.tmp", "shared.kicad_pcb"]);
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_write_that_fails_leaves_the_old_file_and_no_temp_file() {
        let directory = crate::test_ref::scratch("fail");
        let target = directory.join("is-a-directory");
        fs::create_dir_all(target.join("child")).unwrap();
        assert!(write(&target, b"new").is_err());
        assert_eq!(names(&directory), ["is-a-directory"]);
        let _ = fs::remove_dir_all(&directory);
    }

    #[cfg(unix)]
    #[test]
    fn a_read_only_file_is_refused_with_the_error_of_the_system_also_behind_a_link() {
        use std::os::unix::fs::PermissionsExt;
        let directory = crate::test_ref::scratch("readonly");
        let (file, link) = (directory.join("a.kicad_sch"), directory.join("link.kicad_sch"));
        fs::write(&file, "x").unwrap();
        std::os::unix::fs::symlink(&file, &link).unwrap();
        write(&file, b"y").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o444)).unwrap();
        for target in [&file, &link] {
            assert_eq!(write(target, b"z").unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        }
        assert_eq!(copy(&directory.join("a.kicad_sch"), &file).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!((fs::read_to_string(&file).unwrap(), names(&directory)), ("y".to_owned(), vec!["a.kicad_sch".to_owned(), "link.kicad_sch".to_owned()]));
        write(&directory.join("absent"), b"new").unwrap();
        let _ = fs::remove_dir_all(&directory);
    }
}
