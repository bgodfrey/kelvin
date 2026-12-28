use std::io;
use std::path::Path;

const PAUSES_MS: [u64; 9] = [0, 25, 50, 100, 200, 400, 800, 1600, 3200];

fn transient(error: &io::Error) -> bool {
    cfg!(windows) && (error.kind() == io::ErrorKind::PermissionDenied || matches!(error.raw_os_error(), Some(5 | 32 | 33 | 123 | 145)))
}

fn retrying(gone: impl Fn() -> bool, operation: impl Fn() -> io::Result<()>, retry_every_error: bool) -> io::Result<()> {
    let mut last = Ok(());
    for pause in PAUSES_MS {
        if pause > 0 {
            std::thread::sleep(std::time::Duration::from_millis(pause));
        }
        last = operation();
        match &last {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound && gone() => return Ok(()),
            Err(error) if !retry_every_error && !transient(error) && !gone() => return last,
            Err(_) => {}
        }
        if gone() {
            return Ok(());
        }
    }
    last
}

fn named(path: &Path, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}

fn remove_entry(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            let mut permissions = std::fs::metadata(path)?.permissions();
            permissions.set_readonly(false);
            std::fs::set_permissions(path, permissions)?;
            std::fs::remove_file(path)
        }
        result => result,
    }
}

pub(crate) fn remove_entrywise(path: &Path) -> io::Result<()> {
    let mut first = None;
    for entry in std::fs::read_dir(path).map_err(|error| named(path, error))? {
        let child = entry.map_err(|error| named(path, error))?.path();
        let removed = match std::fs::symlink_metadata(&child) {
            Ok(meta) if meta.is_dir() => remove_entrywise(&child),
            Ok(_) => remove_entry(&child).map_err(|error| named(&child, error)),
            Err(error) => Err(named(&child, error)),
        };
        if let Err(error) = removed {
            first.get_or_insert(error);
        }
    }
    match first {
        Some(error) => Err(error),
        None => std::fs::remove_dir(path).map_err(|error| named(path, error)),
    }
}

pub fn remove_dir_all(path: &Path) -> io::Result<()> {
    retrying(|| !path.exists(), || std::fs::remove_dir_all(path).or_else(|_| remove_entrywise(path)), true)
}

pub fn remove_file(path: &Path) -> io::Result<()> {
    retrying(|| !path.exists(), || std::fs::remove_file(path), true)
}

pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    retrying(|| false, || std::fs::rename(from, to), false)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let a = CString::new(from.as_os_str().as_bytes())?;
    let b = CString::new(to.as_os_str().as_bytes())?;
    #[cfg(target_os = "linux")]
    let code = unsafe { libc::renameat2(libc::AT_FDCWD, a.as_ptr(), libc::AT_FDCWD, b.as_ptr(), libc::RENAME_NOREPLACE) };
    #[cfg(target_os = "macos")]
    let code = unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_EXCL) };
    if code != 0 { return Err(io::Error::last_os_error()); }
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn rename_new(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn failing_then_done(failures: u32, kind: io::ErrorKind, retry_every_error: bool) -> (io::Result<()>, u32) {
        let calls = Cell::new(0);
        let result = retrying(
            || calls.get() > failures,
            || {
                calls.set(calls.get() + 1);
                if calls.get() > failures { Ok(()) } else { Err(io::Error::from(kind)) }
            },
            retry_every_error,
        );
        (result, calls.get())
    }

        #[test]
    fn fs_retry_transient() {
        let cases: &[(&str, fn())] = &[
            ("a_removal_retries_an_error_of_any_kind_while_the_path_is_there", || {
        for kind in [io::ErrorKind::NotFound, io::ErrorKind::Other, io::ErrorKind::InvalidInput] {
            let (result, calls) = failing_then_done(2, kind, true);
            assert!(result.is_ok(), "{kind:?}");
            assert_eq!(calls, 3);
        }
    }),
            ("a_rename_stops_at_an_error_that_is_not_transient", || {
        let (result, calls) = failing_then_done(2, io::ErrorKind::InvalidInput, false);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert_eq!(calls, 1);
    }),
        ];
        crate::test_ref::run_cases(cases);
    }

    #[test]
    fn the_entrywise_removal_takes_a_tree_with_a_read_only_file_and_names_a_failing_entry() {
        let root = crate::test_ref::scratch("fs-retry");
        let inner = root.join("a").join("b");
        std::fs::create_dir_all(&inner).unwrap();
        let locked = inner.join("locked.txt");
        std::fs::write(&locked, "x").unwrap();
        let mut permissions = std::fs::metadata(&locked).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&locked, permissions).unwrap();
        remove_entrywise(&root).unwrap();
        assert!(!root.exists());
        let error = remove_entrywise(&root).unwrap_err();
        assert!(error.to_string().contains("kelvin-fs-retry"), "{error}");
    }

}
