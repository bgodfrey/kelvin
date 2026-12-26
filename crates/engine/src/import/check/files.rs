use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::gerber::{Circuit, ExcellonDefaults, is_drill_text, is_fabrication_set, read_circuit_with};

const DEPTH: usize = 4;
const FOLDERS: usize = 400;

pub(super) fn walk(root: &Path, depth: usize, seen: &mut usize, visit: &mut impl FnMut(&Path)) {
    let Ok(entries) = fs::read_dir(root) else { return };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        let hidden = path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.'));
        if hidden || path.is_symlink() {
            continue;
        }
        if path.is_dir() {
            *seen += 1;
            if *seen <= FOLDERS {
                visit(&path);
                if depth > 1 {
                    walk(&path, depth - 1, seen, visit);
                }
            }
        } else if path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("zip")) {
            visit(&path);
        }
    }
}

fn inside(path: &Path, limit: Option<&Path>) -> bool {
    limit.is_none_or(|limit| limit.canonicalize().is_ok_and(|root| path.canonicalize().is_ok_and(|real| real.starts_with(root))))
}

fn holds_no_way_out(path: &Path, limit: Option<&Path>) -> bool {
    limit.is_none() || inside(path, limit) && (!path.is_dir() || fs::read_dir(path).is_ok_and(|entries| entries.flatten().all(|entry| !entry.path().is_symlink() || inside(&entry.path(), limit))))
}

pub(super) fn candidates(root: &Path, limit: Option<&Path>) -> Vec<PathBuf> {
    let mut found = BTreeSet::new();
    if !inside(root, limit) {
        return Vec::new();
    }
    let mut look = |path: &Path| {
        if holds_no_way_out(path, limit) && (is_fabrication_set(path) || looks_like_old_plots(path)) {
            found.insert(path.to_path_buf());
        }
    };
    look(root);
    walk(root, DEPTH, &mut 0, &mut look);
    found.into_iter().collect()
}

fn looks_like_old_plots(path: &Path) -> bool {
    let Ok(entries) = fs::read_dir(path) else { return false };
    entries.flatten().any(|entry| {
        let extension = entry.path().extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        matches!(extension.as_str(), "gtl" | "gbl" | "cmp" | "sol")
    })
}

pub(super) fn beside(source: &Path) -> Vec<PathBuf> {
    let Some(folder) = source.parent().map(|folder| if folder.as_os_str().is_empty() { Path::new(".") } else { folder }) else { return Vec::new() };
    let found = candidates(folder, None);
    let Some(parent) = std::path::absolute(folder).ok().and_then(|folder| folder.parent().map(Path::to_path_buf)).filter(|_| found.is_empty()) else { return found };
    let Ok(entries) = fs::read_dir(parent) else { return found };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.file_name().is_some_and(|name| {
            let name = name.to_string_lossy().to_ascii_lowercase();
            ["gerber", "cam", "fab", "manufactur", "output", "production", "plot"].iter().any(|word| name.contains(word))
        }))
        .flat_map(|path| candidates(&path, None))
        .collect()
}

fn of_one_board(folder: &Path, board: &str) -> Option<Vec<PathBuf>> {
    let files: Vec<PathBuf> = fs::read_dir(folder).ok()?.flatten().map(|entry| entry.path()).filter(|path| path.is_file() && !path.is_symlink()).collect();
    let name = |path: &Path| path.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    let own = |path: &Path| name(path).strip_prefix(board).is_some_and(|rest| rest.starts_with(['.', '-', '_']));
    let top = |path: &Path| [".gtl", ".cmp", "front.gtl"].iter().any(|end| name(path).ends_with(end));
    let shared = files.iter().any(|path| top(path) && own(path)) && files.iter().any(|path| top(path) && !own(path));
    shared.then(|| files.iter().filter(|path| own(path)).cloned().collect())
}

pub(super) fn read(path: &Path, board: &str, limit: Option<&Path>) -> Option<Circuit> {
    if path.is_dir()
        && let Some(files) = of_one_board(path, &board.to_ascii_lowercase())
    {
        return read_together(files.into_iter());
    }
    let circuit = fitted(path)?;
    if !circuit.holes.is_empty() || !path.is_dir() {
        return Some(circuit);
    }
    Some(with_drills_beside(path, &circuit, limit).unwrap_or(circuit))
}

fn fitted(path: &Path) -> Option<Circuit> {
    let usual = ExcellonDefaults::default();
    let mut best = read_circuit_with(path, usual).ok().filter(|circuit| !circuit.copper.is_empty())?;
    let unstated = [
        ExcellonDefaults { leading_zero: false, ..usual },
        ExcellonDefaults { leading_zero: false, inch_mantissa_len: 5, mm_mantissa_len: 4, ..usual },
        ExcellonDefaults { leading_zero: false, inch_mantissa_len: 3, mm_mantissa_len: 2, ..usual },
        ExcellonDefaults { inch_mantissa_len: 5, mm_mantissa_len: 4, ..usual },
        ExcellonDefaults { leading_zero: false, metric: true, ..usual },
    ];
    for defaults in unstated {
        if best.holes_on_lands() * 10 >= best.holes.len() * 9 {
            break;
        }
        if let Ok(other) = read_circuit_with(path, defaults)
            && other.holes_on_lands() > best.holes_on_lands()
        {
            best = other;
        }
    }
    Some(best)
}

fn stem(name: &str) -> String {
    name.rsplit_once('.').map_or(name, |(stem, _)| stem).to_ascii_lowercase()
}

fn with_drills_beside(folder: &Path, circuit: &Circuit, limit: Option<&Path>) -> Option<Circuit> {
    let parent = std::path::absolute(folder).ok()?.parent()?.to_path_buf();
    if !inside(&parent, limit) {
        return None;
    }
    let boards: Vec<String> = circuit.copper.iter().map(|file| stem(&file.name)).collect();
    let mut drills = Vec::new();
    let mut take = |folder: &Path| {
        let Ok(entries) = fs::read_dir(folder) else { return };
        for path in entries.flatten().map(|entry| entry.path()).filter(|path| path.is_file() && !path.is_symlink()) {
            let Some(name) = path.file_name().map(|name| name.to_string_lossy().into_owned()) else { continue };
            let stem = stem(&name);
            if (stem.starts_with("drill") || boards.iter().any(|board| stem.starts_with(board))) && fs::read(&path).is_ok_and(|bytes| is_drill_text(&name, &bytes)) {
                drills.push(path);
            }
        }
    };
    take(&parent);
    walk(&parent, DEPTH - 1, &mut 0, &mut take);
    if drills.is_empty() {
        return None;
    }
    let own = fs::read_dir(folder).ok()?.flatten().map(|entry| entry.path()).filter(|path| path.is_file() && !path.is_symlink());
    read_together(own.chain(drills))
}

fn read_together(files: impl Iterator<Item = PathBuf>) -> Option<Circuit> {
    let joined = std::env::temp_dir().join(format!("kelvin-old-files-{}", crate::kiid::Kiid::random()));
    let copied = fs::create_dir(&joined).and_then(|()| {
        for file in files {
            fs::copy(&file, joined.join(file.file_name().unwrap_or_default()))?;
        }
        Ok(())
    });
    let read = copied.ok().and_then(|()| fitted(&joined));
    let _ = fs::remove_dir_all(&joined);
    read

}
