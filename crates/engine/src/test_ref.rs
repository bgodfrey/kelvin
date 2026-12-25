use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

pub fn reference(relative: &str) -> PathBuf {
    let root = std::env::var_os("KELVIN_REF").expect("KELVIN_REF names the KiCad reference directory");
    let path = PathBuf::from(root).join(relative);
    assert!(path.exists(), "the reference {} is missing", path.display());
    path
}

pub fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let folder = std::env::temp_dir().join(format!("kelvin-{name}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

pub fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        let text = name.to_string_lossy();
        if text.starts_with('~') || text.ends_with(".lck") {
            continue;
        }
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &to.join(&name));
        } else {
            std::fs::copy(entry.path(), to.join(&name)).unwrap();
        }
    }
}

#[track_caller]
pub fn run_cases(cases: &[(&str, fn())]) {
    for (label, case) in cases {
        if let Err(payload) = std::panic::catch_unwind(case) {
            let message = payload.downcast_ref::<String>().map(String::as_str).or_else(|| payload.downcast_ref::<&str>().copied()).unwrap_or("panic");
            panic!("{label}: {message}");
        }
    }
}

pub fn route_evidence(name: &str, rows: &[serde_json::Value]) {
    use std::io::Write;

    if let Some(dir) = std::env::var_os("KELVIN_ROUTE_EVIDENCE") {
        let path = PathBuf::from(dir).join(format!("{name}.jsonl"));
        let mut file = std::fs::File::create_new(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        for row in rows {
            writeln!(file, "{row}").unwrap();
        }
    }
}
