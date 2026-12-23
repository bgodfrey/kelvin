use std::path::{Path, PathBuf};

pub fn shown(path: &Path) -> String {
    shown_under(path, home_dir().as_deref())
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .filter(|dir| !dir.as_os_str().is_empty())
}

fn shown_under(path: &Path, home: Option<&Path>) -> String {
    let Some(home) = home.filter(|dir| !dir.as_os_str().is_empty()) else {
        return path.display().to_string();
    };
    if path == home {
        return "~".to_owned();
    }
    match path.strip_prefix(home) {
        Ok(rest) if !rest.as_os_str().is_empty() => format!("~{}{}", std::path::MAIN_SEPARATOR_STR, rest.display()),
        _ => path.display().to_string(),
    }
}
