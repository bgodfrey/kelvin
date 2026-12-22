use super::*;
use kelvin_engine::project::lockfile::lock_path;

const RESERVED: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];
const NAME_BYTES: usize = 100;

pub(super) fn target(project: &Path, name: &str) -> io::Result<PathBuf> {
    let name = name.trim();
    let refuse = |message: &str| Err(io::Error::other(message.to_owned()));
    if name.is_empty() {
        return refuse("Enter a name.");
    }
    if name.starts_with(['.', '~']) || name.ends_with('.') || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        || name.chars().any(char::is_control) || name.to_ascii_lowercase().contains(".kicad_") {
        return refuse("Use a plain name, without slashes, : * ? \" < > | or a file extension.");
    }
    if RESERVED.contains(&name.split('.').next().unwrap_or_default().trim_end().to_ascii_lowercase().as_str()) {
        return refuse("Windows keeps that name for itself. Choose another name.");
    }
    if name.len() > NAME_BYTES {
        return refuse("Use a shorter name.");
    }
    let wanted = name.to_lowercase();
    let taken = project.parent().and_then(|dir| fs::read_dir(dir).ok()).into_iter().flatten().flatten().any(|entry| {
        let path = entry.path();
        path.extension().is_some_and(|ext| ["kicad_pcb", "kicad_pro", "kicad_sch", "kicad_prl", "kicad_dru"].iter().any(|own| ext.eq_ignore_ascii_case(own)))
            && menu::name(&path).to_lowercase() == wanted
    });
    if taken {
        return refuse("That name is already in use. Choose another name.");
    }
    Ok(project.with_file_name(format!("{name}.kicad_pcb")))
}

fn archive(project: &Path, root: &Path) -> io::Result<PathBuf> {
    let folder = project.with_file_name(RECOVERY_FOLDER);
    if folder.is_symlink() {
        return Err(io::Error::other("The recovery folder is a symbolic link."));
    }
    fs::create_dir_all(&folder)?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let dest = folder.join(format!("{}-{stamp}", menu::name(project)));
    fs::create_dir(&dest)?;
    let mut moved = Vec::new();
    let result = (|| {
        for ext in ["kicad_pro", "kicad_pcb", "kicad_dru", "kicad_prl"].into_iter().chain(compatible().then_some("kicad_plan")) {
            if ext == "kicad_pro" && project.with_extension("kicad_sch") == root {
                continue;
            }
            let old = project.with_extension(ext);
            if ext != "kicad_pro" && !old.try_exists()? {
                continue;
            }
            if !old.symlink_metadata()?.is_file() {
                return Err(io::Error::other("Only regular layout files can be moved."));
            }
            let new = dest.join(old.file_name().unwrap_or_default());
            kelvin_engine::fs_retry::rename(&old, &new)?;
            moved.push((old, new));
        }
        Ok(dest.clone())
    })();
    if result.is_err() {
        for (old, new) in moved.into_iter().rev() {
            if !old.try_exists()? { kelvin_engine::fs_retry::rename(&new, &old)?; }
        }
        let _ = fs::remove_dir(dest);
    }
    result
}

pub(super) fn locked(file: &Path) -> bool {
    [file.to_owned(), file.with_extension("kicad_pcb")].iter().any(|path| lock_path(path).exists())
}

pub(super) fn run(s: &mut State, action: Action, project: &Path, new_name: &str) -> io::Result<()> {
    let fail = |message: &str| Err(io::Error::other(message.to_owned()));
    if let Some(reason) = busy(s) {
        return fail(reason);
    }
    s.finish_saving();
    if s.unsaved_project() && !(s.save_now() && !s.unsaved_project()) {
        return fail("Kelvin could not save your changes, so nothing was changed.");
    }
    let Some((current, root)) = source(s).map(|(current, root)| (current.to_owned(), root.to_owned())) else { return fail("Open a saved board and schematic first.") };
    let active = current == project;
    if !s.engine.as_ref().is_some_and(|engine| engine.disk_changes().is_empty()) {
        return fail("The project changed on disk. Reload it first.");
    }
    if project.parent() != current.parent() || !shares_sheets(&current, project) {
        return fail("This layout no longer points at the shared schematic. Reopen the project.");
    }
    if !active && (workspace::tab_of(s, project).is_some() || locked(project)) {
        return fail("Close that layout in its other tab or window first.");
    }
    let next = if action == Action::Delete {
        let other = siblings(s).into_iter().find(|p| p != project && has_board(p) && (*p == current || (!locked(p) && workspace::tab_of(s, p).is_none())));
        let Some(other) = other else { return fail("This is the only layout with a board that Kelvin can open. Close other windows of this project, or create another layout first.") };
        if active {
            kelvin_engine::core::Engine::open(&other).map_err(|error| io::Error::other(error.to_string()))?;
        }
        other
    } else {
        let board = target(project, new_name)?;
        if locked(&board.with_extension("kicad_pro")) {
            return fail("That name is locked by another window.");
        }
        create(&current, project, &board, action)?
    };
    if action == Action::Rename {
        crate::shell::agentbar::carry_conversation(s, project, &next);
    }
    s.wait_for_the_history();
    if matches!(action, Action::Delete | Action::Rename)
        && let Err(error) = archive(project, &root) {
        if action == Action::Rename {
            let _ = archive(&next, &root);
        }
        return Err(error);
    }
    if active && matches!(action, Action::Delete | Action::Rename) {
        s.forget_work_beside_the_frame();
        s.close_autosave(false);
        s.keep_view = Some(View::Board);
        crate::project_manager::open_in_place(s, next, false);
    } else {
        s.pcb_layouts = siblings(s).into();
        if matches!(action, Action::Blank | Action::Duplicate) {
            switch(s, next);
        } else {
            menu::manage(s);
        }
    }
    Ok(())
}
