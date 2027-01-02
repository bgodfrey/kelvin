use super::super::{Design, DiskStamps, SaveError};
use super::{Distance, check_path, path};
use crate::atomic_file;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pending {
    before: Option<String>,
    after: String,
    previous: Vec<Distance>,
    next: Vec<Distance>,
}

fn previous(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn hash(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

fn decode(board: &Path, bytes: &[u8]) -> io::Result<Vec<Distance>> {
    if bytes.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
        return Ok(serde_json::from_slice(bytes)?);
    }
    let pending: Pending = serde_json::from_slice(bytes)?;
    let current = previous(board)?.as_deref().map(hash);
    if current.as_ref() == Some(&pending.after) {
        Ok(pending.next)
    } else if current == pending.before {
        Ok(pending.previous)
    } else {
        Err(io::Error::other(
            "The board changed during an interrupted save. Restore the matching board or repair the distance file.",
        ))
    }
}

pub(in crate::core) fn load(
    board: &Path,
    file: &Path,
    draft: Option<&Vec<u8>>,
) -> io::Result<Vec<Distance>> {
    check_path(file)?;
    if let Some(bytes) = draft {
        return Ok(serde_json::from_slice(bytes)?);
    }
    previous(file)?.map_or(Ok(Vec::new()), |bytes| decode(board, &bytes))
}

impl Design {
    pub(crate) fn distance_file(&self) -> Option<(PathBuf, String)> {
        let file = path(self)?;
        if self.distances.is_empty() && !file.exists() {
            return None;
        }
        Some((
            file,
            serde_json::to_string_pretty(&self.distances).expect("serializable distances"),
        ))
    }
}

pub(crate) fn restore(
    board: &Path,
    copy: &Path,
    file: &Path,
    lock_copy: &Path,
    check_newer: bool,
) -> Result<(), SaveError> {
    let stamps = DiskStamps::default();
    stamps.note([board, file]);
    let read = |path: &Path| {
        fs::read_to_string(path).map_err(|error| SaveError {
            path: path.to_owned(),
            error,
        })
    };
    check_path(lock_copy).map_err(|error| SaveError {
        path: lock_copy.to_owned(),
        error,
    })?;
    let text = read(copy)?;
    let locks = recovery_bytes(copy, lock_copy).map_err(|error| SaveError {
        path: lock_copy.to_owned(),
        error,
    })?;
    let locks = String::from_utf8(locks).map_err(|error| SaveError {
        path: lock_copy.to_owned(),
        error: io::Error::other(error),
    })?;
    if check_newer {
        let matches_pending = serde_json::from_str::<Pending>(&read(file)?).is_ok_and(|pending| {
            pending.after == hash(crate::richio::text_mode(&text).as_bytes())
                && serde_json::from_str::<serde_json::Value>(&locks)
                    .is_ok_and(|next| next == serde_json::json!(pending.next))
        });
        if !matches_pending {
            return Err(SaveError {
                path: file.to_owned(),
                error: io::Error::other("The distances changed after the recovery copy was made."),
            });
        }
    }
    if board.exists() {
        let draft = std::collections::BTreeMap::from([
            (board.to_owned(), text.as_bytes().to_vec()),
            (file.to_owned(), locks.as_bytes().to_vec()),
        ]);
        crate::core::Engine::open_draft(board, &draft).map_err(|error| SaveError {
            path: board.to_owned(),
            error: io::Error::other(error),
        })?;
    }
    save(board, &text, file, &locks, &stamps)
}

fn publish(file: &Path, bytes: &[u8], stamps: &DiskStamps) -> io::Result<()> {
    atomic_file::write(file, bytes).inspect_err(|_| {
        let observed = DiskStamps::default();
        observed.note([file]);
        if fs::read(file).is_ok_and(|actual| actual == bytes) {
            stamps.keep_earlier(&observed);
        }
    })
}

pub(in crate::core) fn save(
    board: &Path,
    text: &str,
    file: &Path,
    locks: &str,
    stamps: &DiskStamps,
) -> Result<(), SaveError> {
    write_pair(
        board,
        crate::richio::text_mode(text).as_bytes(),
        file,
        crate::richio::text_mode(locks).as_bytes(),
        stamps,
    )
}

pub(crate) fn recovery_bytes(board: &Path, file: &Path) -> io::Result<Vec<u8>> {
    check_path(file)?;
    let bytes = fs::read(file)?;
    if bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{') {
        return Ok(serde_json::to_vec_pretty(&decode(board, &bytes)?)?);
    }
    Ok(bytes)
}

pub(crate) fn autosave(
    board: &Path,
    bytes: &[u8],
    file: &Path,
    locks: &[u8],
) -> Result<(), SaveError> {
    write_pair(board, bytes, file, locks, &DiskStamps::default())
}

fn write_pair(
    board: &Path,
    bytes: &[u8],
    file: &Path,
    locks: &[u8],
    stamps: &DiskStamps,
) -> Result<(), SaveError> {
    let board_error = |error| SaveError {
        path: board.to_owned(),
        error,
    };
    let side_error = |error| SaveError {
        path: file.to_owned(),
        error,
    };
    check_path(file).map_err(side_error)?;
    fs::create_dir_all(file.parent().unwrap()).map_err(side_error)?;
    let staged = atomic_file::stage_bytes(board, bytes).map_err(board_error)?;
    let original = previous(file).map_err(side_error)?;
    let before = previous(board).map_err(board_error)?.as_deref().map(hash);
    let after = hash(bytes);
    let pending = Pending {
        before,
        after,
        previous: original
            .as_deref()
            .map_or(Ok(Vec::new()), |b| decode(board, b))
            .map_err(side_error)?,
        next: serde_json::from_slice(locks).map_err(|e| side_error(e.into()))?,
    };
    if !stamps
        .conflicts(&[board.to_owned(), file.to_owned()])
        .is_empty()
    {
        return Err(side_error(io::Error::other(
            "The board or its distances changed on disk. Reopen before saving.",
        )));
    }
    if pending.before.as_ref() != Some(&pending.after) {
        let journal = serde_json::to_vec(&pending).expect("serializable distances");
        publish(file, &journal, stamps).map_err(side_error)?;
        stamps.note([file]);
        if let Err(error) = staged.commit() {
            let observed = DiskStamps::default();
            observed.note([board]);
            let actual = previous(board).map_err(board_error)?.as_deref().map(hash);
            if actual.as_ref() == Some(&pending.after) {
                stamps.keep_earlier(&observed);
            } else if actual == pending.before && fs::read(file).map_err(side_error)? == journal {
                if let Some(bytes) = original {
                    publish(file, &bytes, stamps).map_err(side_error)?;
                } else {
                    fs::remove_file(file).map_err(side_error)?;
                }
                stamps.note([file]);
            }
            return Err(board_error(error));
        }
        stamps.note([board]);
    }
    publish(file, locks, stamps).map_err(side_error)?;
    stamps.note([file]);
    Ok(())
}
