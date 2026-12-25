use std::path::{Path, PathBuf};

use crate::project::env_vars::{is_versioned_env_var, Environment};

use super::substitution::is_wrl_extension;

const STEP_EXTENSIONS: [&str; 5] = ["step", "stp", "STEP", "STP", "stpz"];
const VERSIONS: [&str; 4] = ["10.0", "9.0", "8.0", "7.0"];

pub fn installed_model_dirs(environment: &Environment) -> Vec<PathBuf> {
    let mut candidates = configured_dirs(environment);
    candidates.extend(default_dirs());
    let mut found: Vec<PathBuf> = Vec::new();
    for dir in candidates {
        if !found.contains(&dir) && holds_model_libraries(&dir) {
            found.push(dir);
        }
    }
    found
}

fn configured_dirs(environment: &Environment) -> Vec<PathBuf> {
    let mut named: Vec<(u32, &str)> = environment
        .variables
        .iter()
        .filter(|(name, _)| name.as_str() == "KISYS3DMOD" || is_versioned_env_var(name, "3DMODEL_DIR"))
        .map(|(name, value)| (name.trim_start_matches("KICAD").split('_').next().and_then(|version| version.parse().ok()).unwrap_or(0), value.as_str()))
        .collect();
    named.sort_by(|a, b| b.0.cmp(&a.0));
    named.into_iter().filter(|(_, value)| !value.is_empty()).map(|(_, value)| PathBuf::from(value)).collect()
}

fn default_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        let bundle = "KiCad/KiCad.app/Contents/SharedSupport/3dmodels";
        dirs.push(Path::new("/Applications").join(bundle));
        dirs.extend(home.iter().map(|home| home.join("Applications").join(bundle)));
        dirs.push("/Library/Application Support/kicad/3dmodels".into());
        dirs.extend(home.iter().map(|home| home.join("Library/Application Support/kicad/3dmodels")));
    } else if cfg!(windows) {
        for variable in ["ProgramFiles", "LOCALAPPDATA"] {
            let Some(base) = std::env::var_os(variable).map(PathBuf::from) else { continue };
            let base = if variable == "LOCALAPPDATA" { base.join("Programs") } else { base };
            dirs.extend(VERSIONS.iter().map(|version| base.join("KiCad").join(version).join("share").join("kicad").join("3dmodels")));
        }
    } else {
        dirs.extend(["/usr/share/kicad/3dmodels", "/usr/local/share/kicad/3dmodels", "/var/lib/flatpak/runtime/org.kicad.KiCad.Library.Packages3D/x86_64/stable/active/files", "/snap/kicad/current/usr/share/kicad/3dmodels"].map(PathBuf::from));
        dirs.extend(home.iter().map(|home| home.join(".local/share/flatpak/runtime/org.kicad.KiCad.Library.Packages3D/x86_64/stable/active/files")));
    }
    dirs
}

fn holds_model_libraries(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|entries| entries.filter_map(Result::ok).any(|entry| entry.file_name().to_string_lossy().ends_with(".3dshapes")))
}

pub(super) fn library_relative(file_name: &str) -> Option<&str> {
    for (open, close) in [("${", '}'), ("$(", ')')] {
        if let Some(rest) = file_name.strip_prefix(open) {
            let (name, tail) = rest.split_once(close)?;
            let library = name == "KISYS3DMOD" || is_versioned_env_var(name, "3DMODEL_DIR");
            return library.then(|| tail.trim_start_matches(['/', '\\'])).filter(|tail| !tail.is_empty());
        }
    }
    let first = file_name.split(['/', '\\']).next()?;
    (first.ends_with(".3dshapes") && first.len() < file_name.len()).then_some(file_name)
}

pub(super) fn locate(dirs: &[PathBuf], file_name: &str) -> Option<PathBuf> {
    let relative = library_relative(file_name)?.replace('\\', "/");
    if relative.split('/').any(|part| part == "..") {
        return None;
    }
    dirs.iter().find_map(|dir| {
        let exact = dir.join(&relative);
        if exact.is_file() {
            return Some(exact);
        }
        if !is_wrl_extension(&relative) {
            return None;
        }
        STEP_EXTENSIONS.iter().map(|extension| exact.with_extension(extension)).find(|path| path.is_file())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_wrl_finds_the_step_model_of_an_installed_library() {
        let dir = crate::test_ref::scratch("discovery");
        let library = dir.join("A.3dshapes");
        std::fs::create_dir_all(&library).expect("the folder is made");
        std::fs::write(library.join("B.step"), "x").expect("the file is written");
        let mut environment = Environment::new();
        environment.set("KICAD9_3DMODEL_DIR", &dir.to_string_lossy());
        assert_eq!(installed_model_dirs(&environment).first(), Some(&dir));
        let dirs = [dir.clone()];
        assert_eq!(locate(&dirs, "${KICAD6_3DMODEL_DIR}/A.3dshapes/B.wrl"), Some(library.join("B.step")));
        assert_eq!(locate(&dirs, "${KICAD6_3DMODEL_DIR}/A.3dshapes/C.wrl"), None);
        assert_eq!(locate(&dirs, "${KICAD6_3DMODEL_DIR}/A.3dshapes/../A.3dshapes/B.step"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
