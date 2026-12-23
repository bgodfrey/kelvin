use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, PoisonError};

static COPIES: LazyLock<Mutex<HashMap<String, PathBuf>>> = LazyLock::new(Mutex::default);

#[cfg(test)]
pub fn scratch(name: &str) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let folder = std::env::temp_dir().join(format!("kelvin-{name}-{}-{}", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

#[cfg(test)]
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

pub fn reference(relative: &str) -> PathBuf {
    let root = std::env::var_os("KELVIN_REF").expect("KELVIN_REF names the KiCad reference directory");
    present(PathBuf::from(root).join(relative))
}

pub fn demo(file: &str) -> &'static str {
    demo_for("shared", file)
}

pub fn demo_for(owner: &str, file: &str) -> &'static str {
    let (project, rest) = file.split_once('/').unwrap_or((file, ""));
    let copy = private(&format!("{owner}/{project}"), |to| copy_all(&reference(&format!("kicad/demos/{project}")), to));
    text(present(if rest.is_empty() { copy } else { copy.join(rest) }))
}

pub fn corpus(relative: &str) -> &'static str {
    let source = reference(relative);
    let design = source.extension().is_some_and(|extension| ["kicad_pro", "kicad_pcb", "kicad_sch"].iter().any(|known| extension == *known));
    if !design {
        return text(source);
    }
    let (parent, stem, name) = (source.parent().expect("a file has a folder"), source.file_stem().expect("a file has a name"), source.file_name().expect("a file has a name"));
    let copy = private(&format!("corpus/{}", relative.replace(['/', '.'], "-")), |to| {
        std::fs::create_dir_all(to).expect("the copy folder is made");
        for entry in std::fs::read_dir(parent).expect("the reference folder is read").flatten() {
            if entry.path().file_stem() == Some(stem) {
                copy_writable(&entry.path(), &to.join(entry.file_name()));
            }
        }
    });
    text(copy.join(name))
}

#[cfg(test)]
pub fn pic_project() -> &'static str {
    demo("pic_programmer/pic_programmer.kicad_pro")
}

#[cfg(test)]
pub fn installed_pic() -> crate::shell::State {
    let path = Path::new(pic_project());
    let mut s = crate::shell::State::blank();
    s.install(crate::shell::open::open(path, s.look(), None).unwrap());
    s
}

#[cfg(test)]
pub fn pic_board() -> crate::shell::State {
    let mut s = installed_pic();
    s.set_view(crate::shell::View::Board);
    s
}

#[cfg(test)]
pub fn pic_schematic() -> crate::shell::State {
    let mut s = installed_pic();
    s.set_view(crate::shell::View::Schematic);
    s
}

fn private(key: &str, fill: impl FnOnce(&Path)) -> PathBuf {
    COPIES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(key.to_owned())
        .or_insert_with(|| {
            remove_at_exit();
            let to = copies_of_this_process().join(key);
            let _ = std::fs::remove_dir_all(&to);
            fill(&to);
            to
        })
        .clone()
}

fn copy_all(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("the copy folder is made");
    for entry in std::fs::read_dir(from).expect("the reference folder is read").flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_all(&entry.path(), &target);
        } else {
            copy_writable(&entry.path(), &target);
        }
    }
}

pub(crate) fn copy_writable(from: &Path, to: &Path) {
    std::fs::copy(from, to).expect("the reference file is copied");
    let mut permissions = std::fs::metadata(to).expect("the copy exists").permissions();
    if permissions.readonly() {
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        std::fs::set_permissions(to, permissions).expect("the copy is made writable");
    }
}

pub(crate) fn demo_copies() -> PathBuf {
    remove_at_exit();
    copies_of_this_process().join("demo-copies")
}

fn copies_of_this_process() -> PathBuf {
    std::env::temp_dir().join(format!("kelvin-reference-{}", std::process::id()))
}

extern "C" fn remove_copies() {
    let _ = std::fs::remove_dir_all(copies_of_this_process());
    #[cfg(test)]
    {
        let suffix = format!("-{}", std::process::id());
        let middle = format!("-{}-", std::process::id());
        for entry in std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("kelvin") && (name.ends_with(&suffix) || name.contains(&middle)) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
}

fn remove_at_exit() {
    static ASKED: std::sync::Once = std::sync::Once::new();
    ASKED.call_once(|| {
        // Forced by Rust: a static is never dropped and the test harness has no teardown, so the C exit hook is the one place that runs after the last test, also after a failed one.
        unsafe extern "C" {
            fn atexit(callback: extern "C" fn()) -> std::ffi::c_int;
        }
        unsafe { atexit(remove_copies) };
    });
}

fn present(path: PathBuf) -> PathBuf {
    assert!(path.exists(), "the reference {} is missing", path.display());
    path
}

fn text(path: PathBuf) -> &'static str {
    path.into_os_string().into_string().expect("a reference path is UTF-8").leak()
}
