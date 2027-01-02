use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{State, default_user_projects_path, form_export};
use crate::shell::explain::Explained;

fn copies() -> Option<PathBuf> {
    if crate::dialogs::session_only() {
        return Some(crate::test_ref::scene_dir("demo-copies"));
    }
    Some(default_user_projects_path()?.join("Kelvin demos"))
}

const EXAMPLE: [(&str, &[u8]); 2] = [
    ("rc-low-pass.kicad_pro", include_bytes!("../../assets/examples/rc_filter/rc-low-pass.kicad_pro")),
    ("rc-low-pass.kicad_sch", include_bytes!("../../assets/examples/rc_filter/rc-low-pass.kicad_sch")),
];

pub(crate) fn write_example() -> io::Result<PathBuf> {
    let root = copies().ok_or_else(|| io::Error::other("The projects folder is unavailable."))?;
    fs::create_dir_all(&root)?;
    let mut folder = root.join("rc-low-pass");
    let mut number = 1;
    while let Err(error) = fs::create_dir(&folder) {
        if error.kind() != io::ErrorKind::AlreadyExists {
            return Err(error);
        }
        number += 1;
        folder = root.join(format!("rc-low-pass {number}"));
    }
    for (name, bytes) in EXAMPLE {
        fs::write(folder.join(name), bytes)?;
    }
    Ok(folder.join(EXAMPLE[0].0))
}

pub(crate) fn is_copy(file: &Path) -> bool {
    copies().is_some_and(|root| file.starts_with(root))
}

fn installed(root: &Path, file: &Path) -> io::Result<Option<PathBuf>> {
    let actual = match file.canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let in_stock = actual.starts_with(root);
    if !in_stock && file.is_symlink() && let Some(parent) = std::path::absolute(file)?.parent() && parent.canonicalize()?.starts_with(root) {
        return Err(io::Error::other("The demo link points outside the installation."));
    }
    let project = match actual.extension().and_then(|ext| ext.to_str()) {
        Some("kicad_pro" | "pro") => actual,
        Some("kicad_pcb" | "kicad_sch") => {
            let sibling = actual.with_extension("kicad_pro");
            if !sibling.is_file() && !in_stock {
                return Ok(None);
            }
            sibling.canonicalize()?
        }
        _ if in_stock => return Err(io::Error::other("Select a demo project.")),
        _ => return Ok(None),
    };
    if !project.starts_with(root) {
        if in_stock {
            return Err(io::Error::other("The demo project points outside the installation."));
        }
        return Ok(None);
    }
    if project.parent() == Some(root) || !project.is_file() {
        return Err(io::Error::other("The demo needs its own project folder."));
    }
    Ok(Some(project))
}

fn check_destination(root: &Path, stock: &Path) -> io::Result<()> {
    for parent in root.ancestors() {
        match parent.canonicalize() {
            Ok(path) if path.starts_with(stock) => return Err(io::Error::other("The projects folder is inside the installed demos.")),
            Ok(_) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other("The projects folder is unavailable."))
}

fn copy_files(from: &Path, to: &Path) -> io::Result<()> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if entry.metadata()?.file_attributes() & 0x400 != 0 {
                return Err(io::Error::other(format!("Linked demo entry: {}", entry.path().display())));
            }
        }
        let kind = entry.file_type()?;
        if kind.is_dir() {
            fs::create_dir(&target)?;
            copy_files(&entry.path(), &target)?;
        } else if kind.is_file() {
            let mut source = fs::File::open(entry.path())?;
            let mut dest = fs::File::create_new(target)?;
            io::copy(&mut source, &mut dest)?;
        } else {
            return Err(io::Error::other(format!("Unsupported demo file: {}", entry.path().display())));
        }
    }
    Ok(())
}

pub(super) fn copy_into(file: &Path, root: &Path) -> io::Result<PathBuf> {
    let source = file.parent().ok_or_else(|| io::Error::other("Missing demo folder"))?;
    let filename = file.file_name().ok_or_else(|| io::Error::other("Missing demo filename"))?;
    let name = file.file_stem().ok_or_else(|| io::Error::other("Missing demo name"))?.to_string_lossy();
    check_destination(root, &source.canonicalize()?)?;
    fs::create_dir_all(root)?;
    let mut folder = root.join(&*name);
    let mut number = 1;
    while let Err(error) = fs::create_dir(&folder) {
        if error.kind() != io::ErrorKind::AlreadyExists {
            return Err(error);
        }
        number += 1;
        folder = root.join(format!("{name} {number}"));
    }
    copy_files(source, &folder)?;
    Ok(folder.join(filename))
}

fn working_file(path: &Path, stock: Option<&Path>) -> io::Result<PathBuf> {
    let file = super::project_of(path);
    let Some(stock) = stock else { return Ok(file) };
    let stock = match stock.canonicalize() {
        Ok(root) => root,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(file),
        Err(error) => return Err(error),
    };
    let Some(project) = installed(&stock, &file)? else { return Ok(file) };
    let root = copies().ok_or_else(|| io::Error::other("The projects folder is unavailable."))?;
    check_destination(&root, &stock)?;
    copy_into(&project, &root)
}

pub(crate) fn prepare(s: &mut State, path: PathBuf, ready: impl FnOnce(&mut State, PathBuf) + 'static) {
    resolve(s, path, move |s, file, exists| {
        if exists {
            ready(s, file);
        } else {
            s.manager.prompt = Some(super::Prompt::Missing { file: file.display().to_string() });
        }
    });
}

fn resolve(s: &mut State, path: PathBuf, ready: impl FnOnce(&mut State, PathBuf, bool) + 'static) {
    let stock = s.manager.welcome.demo_root.clone();
    let source = path.clone();
    let work = move || working_file(&source, stock.as_deref()).map(|file| (file.exists(), file));
    let finish = move |s: &mut State, result: io::Result<(bool, PathBuf)>| match result {
        Ok((exists, file)) => ready(s, file, exists),
        Err(error) => s.say_error(Explained {
            title: "Could not open the project".into(),
            cause: "Check that you can read the project. For a demo, choose a writable projects folder outside the installation.".into(),
            next: None,
            details: error.to_string(),
        }),
    };
    if crate::dialogs::session_only() {
        return finish(s, work());
    }
    if let Err(error) = form_export::off_the_frame(s, "Open project", path, work, finish) {
        s.say_error(Explained {
            title: "The project is busy".into(),
            cause: "Wait for the current operation to finish, then open the project again.".into(),
            next: None,
            details: error,
        });
    }
}

pub(crate) fn reopen(s: &mut State, file: PathBuf, reload: impl FnOnce(&mut State, PathBuf) + 'static) {
    let tab = s.workspace.active();
    let original = s.engine.as_ref().map(|engine| engine.stamp());
    let current = s.manager.project().map(Path::to_path_buf);
    resolve(s, file.clone(), move |s, resolved, _| {
        if s.workspace.active() != tab || s.manager.project() != current.as_deref() {
            return;
        }
        if s.engine.as_ref().map(|engine| engine.stamp()) != original {
            s.say(super::Kind::Refusal { near: None }, "Project not reloaded", "The design changed while the file was opening. Reload again to discard those changes.");
            return;
        }
        if resolved == file {
            reload(s, file);
        } else {
            super::release(s, true);
            s.manager.files = None;
            super::open_in_place(s, resolved, false);
        }
    });
}

pub(crate) fn launch_file(s: &mut State, path: PathBuf) -> Option<PathBuf> {
    if kelvin_engine::flatpak::shared_alone(&path) || (kelvin_engine::flatpak::running() && !path.exists()) {
        if s.first_run.is_some() {
            s.manager.shared_file = Some(path);
        } else {
            super::launch(s);
            super::open(s, &path, false);
        }
        return None;
    }
    if crate::shell::os_open::is_altium(&path) {
        super::launch(s);
        super::open(s, &path, false);
        return None;
    }
    match working_file(&path, s.manager.welcome.demo_root.as_deref()) {
        Ok(file) => super::claim_at_launch(s, &file).then_some(file),
        Err(error) => {
            s.opening = crate::shell::open::Opening::Failed { path, message: error.to_string() };
            None
        }
    }
}
