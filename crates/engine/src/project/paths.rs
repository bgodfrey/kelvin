// Port of KiCad 10.0.8 common/paths.cpp: GetStockDataPath, GetStockEDALibraryPath and the stock folders below them, getWindowsKiCadRoot, getOSXBundleRoot, GetOSXKicadDataDir, getBuildDirectoryRoot and the KICAD_RUN_FROM_BUILD_DIR branches, for the install folder of Kelvin.
// Forced by Kelvin: where KiCad's Linux build uses the compile-time folders KICAD_DATA and KICAD_LIBRARY_DATA, Kelvin uses `share/kicad` beside the program folder, as on Windows.
// Forced by Kelvin: Kelvin is installed apart from KiCad, so on macOS it also looks for the stock data inside an installed KiCad.app.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Platform {
    Mac,
    Windows,
    Unix,
}

pub const CURRENT_PLATFORM: Platform = if cfg!(target_os = "macos") {
    Platform::Mac
} else if cfg!(windows) {
    Platform::Windows
} else {
    Platform::Unix
};

pub struct Sources<'a> {
    pub env: &'a dyn Fn(&str) -> Option<OsString>,
    pub executable_directory: Option<PathBuf>,
    pub platform: Platform,
}

pub fn process_sources<R>(use_sources: impl FnOnce(&Sources) -> R) -> R {
    let executable_directory = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
    use_sources(&Sources { env: &|name| std::env::var_os(name), executable_directory, platform: CURRENT_PLATFORM })
}

fn non_empty(sources: &Sources, name: &str) -> Option<OsString> {
    (sources.env)(name).filter(|value| !value.is_empty())
}

pub fn install_root(sources: &Sources) -> Option<PathBuf> {
    sources.executable_directory.as_deref()?.parent().map(Path::to_path_buf)
}

fn directory_names(path: &Path) -> Vec<OsString> {
    path.components().filter_map(|component| if let std::path::Component::Normal(name) = component { Some(name.to_os_string()) } else { None }).collect()
}

pub fn get_osx_bundle_root(sources: &Sources) -> Option<PathBuf> {
    let mut root = sources.executable_directory.clone()?;
    let names = directory_names(&root);
    if names.len() >= 2 && names.last().is_some_and(|name| name == "MacOS") {
        root.pop();
        root.pop();
    }
    let names = directory_names(&root);
    if names.len() >= 4 && names[names.len() - 2] == "Applications" && names[names.len() - 4].to_string_lossy().to_lowercase().ends_with("app") {
        root.pop();
        root.pop();
        root.pop();
    }
    Some(root)
}

pub fn get_osx_kicad_data_dir(sources: &Sources) -> Option<PathBuf> {
    Some(get_osx_bundle_root(sources)?.join("Contents").join("SharedSupport"))
}

fn looks_like_build_dir(path: &Path) -> bool {
    std::fs::read_dir(path.join("schemas")).is_ok_and(|entries| entries.flatten().any(|entry| entry.path().is_file() && entry.path().extension().is_some_and(|extension| extension == "json")))
}

fn get_build_directory_root(sources: &Sources) -> Option<PathBuf> {
    let mut root = sources.executable_directory.clone()?;
    while !directory_names(&root).is_empty() && !looks_like_build_dir(&root) {
        root.pop();
    }
    Some(root)
}

pub fn get_stock_data_path(sources: &Sources, respect_run_from_build_dir: bool) -> Option<PathBuf> {
    let path;
    if respect_run_from_build_dir && (sources.env)("KICAD_RUN_FROM_BUILD_DIR").is_some() {
        path = match sources.platform {
            Platform::Mac => {
                let mut root = get_osx_bundle_root(sources)?;
                root.pop();
                root.pop();
                root
            }
            Platform::Windows => install_root(sources)?,
            Platform::Unix => get_build_directory_root(sources)?,
        };
    } else if let Some(home) = non_empty(sources, "KICAD_STOCK_DATA_HOME") {
        return Some(PathBuf::from(home));
    } else if sources.platform == Platform::Mac {
        path = get_osx_kicad_data_dir(sources)?;
    } else {
        path = install_root(sources)?.join("share").join("kicad");
    }
    Some(path)
}

pub fn get_stock_eda_library_path(sources: &Sources) -> Option<PathBuf> {
    match sources.platform {
        Platform::Mac => get_osx_kicad_data_dir(sources),
        Platform::Windows => get_stock_data_path(sources, false),
        Platform::Unix => match non_empty(sources, "APPDIR") {
            Some(appdir) => Some(PathBuf::from(appdir).join("share").join("kicad")),
            None => get_stock_data_path(sources, false),
        },
    }
}

fn below(base: Option<PathBuf>, folder: &str) -> Option<PathBuf> {
    base.map(|base| base.join(folder))
}

pub fn get_stock_symbols_path(sources: &Sources) -> Option<PathBuf> {
    below(get_stock_eda_library_path(sources), "symbols")
}

pub fn get_stock_footprints_path(sources: &Sources) -> Option<PathBuf> {
    below(get_stock_eda_library_path(sources), "footprints")
}

pub fn get_stock_design_blocks_path(sources: &Sources) -> Option<PathBuf> {
    below(get_stock_eda_library_path(sources), "blocks")
}

pub fn get_stock_3dmodels_path(sources: &Sources) -> Option<PathBuf> {
    below(get_stock_eda_library_path(sources), "3dmodels")
}

pub fn get_stock_scripting_path(sources: &Sources) -> Option<PathBuf> {
    below(get_stock_data_path(sources, true), "scripting")
}

pub fn get_stock_templates_path(sources: &Sources) -> Option<PathBuf> {
    below(get_stock_eda_library_path(sources), "template")
}

pub fn get_locale_data_path(sources: &Sources) -> Option<PathBuf> {
    below(get_stock_data_path(sources, true), "internat")
}

pub fn get_stock_plugins_path(sources: &Sources) -> Option<PathBuf> {
    let base = if sources.platform == Platform::Windows { sources.executable_directory.clone().map(|directory| directory.join("scripting")) } else { get_stock_data_path(sources, false) };
    below(base, "plugins")
}

pub fn demo_project_in(demos: &Path, name: &str) -> Option<PathBuf> {
    std::fs::read_dir(demos.join(name)).ok()?.flatten().map(|entry| entry.path()).find(|path| crate::vcs::is_project_file(path) && path.is_file() && path.with_extension("kicad_pcb").is_file())
}

fn stock_data_path_of_kicad_cli(sources: &Sources) -> Option<PathBuf> {
    let cli = PathBuf::from((sources.env)(crate::project::env_vars::CLI_ENV)?);
    let root = cli.parent()?.parent()?;
    let beside = Some(root.join("share").join("kicad"));
    let in_bundle = (sources.platform == Platform::Mac).then(|| root.join("SharedSupport"));
    [beside, in_bundle].into_iter().flatten().find(|path| path.is_dir())
}

fn stock_data_path_of_kicad_app(sources: &Sources) -> Option<PathBuf> {
    if sources.platform != Platform::Mac || non_empty(sources, "KICAD_STOCK_DATA_HOME").is_some() || (sources.env)("KICAD_RUN_FROM_BUILD_DIR").is_some() {
        return None;
    }
    let of_user = non_empty(sources, "HOME").map(|home| PathBuf::from(home).join("Applications"));
    of_user
        .into_iter()
        .chain([PathBuf::from("/Applications")])
        .flat_map(|applications| [applications.join("KiCad").join("KiCad.app"), applications.join("KiCad.app")])
        .map(|app| app.join("Contents").join("SharedSupport"))
        .find(|path| path.is_dir())
}

pub fn find_stock_data_path(sources: &Sources) -> Option<PathBuf> {
    get_stock_data_path(sources, true)
        .filter(|path| path.is_dir())
        .or_else(|| stock_data_path_of_kicad_cli(sources))
        .or_else(|| stock_data_path_of_kicad_app(sources))
}

pub fn installed_stock_data_path() -> Option<PathBuf> {
    let stock = process_sources(|sources| get_stock_data_path(sources, true))?;
    stock.is_dir().then_some(stock)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn with_sources<R>(platform: Platform, environment: &[(&str, &str)], executable_directory: Option<&str>, check: impl FnOnce(&Sources) -> R) -> R {
        let variables: BTreeMap<String, OsString> = environment.iter().map(|(name, value)| ((*name).to_owned(), OsString::from(value))).collect();
        check(&Sources { env: &|name| variables.get(name).cloned(), executable_directory: executable_directory.map(PathBuf::from), platform })
    }

    fn resolved(platform: Platform, environment: &[(&str, &str)], executable_directory: Option<&str>) -> Vec<Option<PathBuf>> {
        with_sources(platform, environment, executable_directory, |sources| {
            vec![
                get_stock_data_path(sources, true),
                get_stock_symbols_path(sources),
                get_stock_footprints_path(sources),
                get_stock_design_blocks_path(sources),
                get_stock_3dmodels_path(sources),
                get_stock_scripting_path(sources),
                get_stock_templates_path(sources),
                get_locale_data_path(sources),
            ]
        })
    }

    fn paths(base: &str, folders: [&str; 7]) -> Vec<Option<PathBuf>> {
        std::iter::once(base.to_owned()).chain(folders.iter().map(|folder| format!("{base}/{folder}"))).map(|path| Some(PathBuf::from(path))).collect()
    }

    const FOLDERS: [&str; 7] = ["symbols", "footprints", "blocks", "3dmodels", "scripting", "template", "internat"];

    #[test]
    fn the_stock_folders_lie_below_the_install_folder_of_the_program_and_do_not_need_a_kicad_install() {
        for platform in [Platform::Unix, Platform::Windows] {
            assert_eq!(resolved(platform, &[], Some("/opt/kelvin/bin")), paths("/opt/kelvin/share/kicad", FOLDERS));
        }
    }

    #[test]
    fn the_stock_plugins_lie_below_the_scripting_folder_of_the_program_on_windows_and_below_the_stock_data_elsewhere() {
        for (platform, expected) in [
            (Platform::Windows, "/opt/kelvin/bin/scripting/plugins"),
            (Platform::Unix, "/opt/kelvin/share/kicad/plugins"),
            (Platform::Mac, "/Applications/Kelvin.app/Contents/SharedSupport/plugins"),
        ] {
            let directory = if platform == Platform::Mac { "/Applications/Kelvin.app/Contents/MacOS" } else { "/opt/kelvin/bin" };
            assert_eq!(with_sources(platform, &[], Some(directory), get_stock_plugins_path), Some(PathBuf::from(expected)));
        }
    }

    #[test]
    fn the_stock_data_home_variable_and_the_appdir_variable_move_the_folders_as_in_kicad() {
        assert_eq!(resolved(Platform::Unix, &[("KICAD_STOCK_DATA_HOME", "/data/stock")], Some("/opt/kelvin/bin")), paths("/data/stock", FOLDERS));
        let moved = resolved(Platform::Unix, &[("APPDIR", "/tmp/image")], Some("/opt/kelvin/bin"));
        assert_eq!(moved[0], Some(PathBuf::from("/opt/kelvin/share/kicad")));
        assert_eq!(moved[1], Some(PathBuf::from("/tmp/image/share/kicad/symbols")));
        assert_eq!(moved[5], Some(PathBuf::from("/opt/kelvin/share/kicad/scripting")));
        assert_eq!(resolved(Platform::Unix, &[("KICAD_STOCK_DATA_HOME", "")], None), vec![None; 8]);
        let windows = resolved(Platform::Windows, &[("APPDIR", "/tmp/image")], Some("/opt/kelvin/bin"));
        assert_eq!(windows[1], Some(PathBuf::from("/opt/kelvin/share/kicad/symbols")));
    }

    #[test]
    fn a_mac_without_variables_finds_the_stock_data_of_an_installed_kicad_and_an_override_stops_that_search() {
        let root = crate::test_ref::scratch("paths-mac-kicad");
        let stock = |app: &str| {
            let folder = root.join(app).join("Contents").join("SharedSupport");
            std::fs::create_dir_all(&folder).unwrap();
            folder
        };
        let of_user = stock("home/Applications/KiCad/KiCad.app");
        let of_cli = stock("tools/KiCad.app");
        let own = stock("Kelvin.app");
        let text = |path: &str| root.join(path).to_string_lossy().into_owned();
        let (home, cli, missing) = (text("home"), text("tools/KiCad.app/Contents/MacOS/kicad-cli"), text("missing"));
        let found = |platform, environment: &[(&str, &str)], program: &str| with_sources(platform, environment, Some(program), find_stock_data_path);
        let plain = "/opt/kelvin/bin";
        let results = [
            found(Platform::Mac, &[("HOME", &home)], plain),
            found(Platform::Mac, &[("HOME", &home), (crate::project::env_vars::CLI_ENV, &cli)], plain),
            found(Platform::Mac, &[("HOME", &home), (crate::project::env_vars::CLI_ENV, &cli)], &text("Kelvin.app/Contents/MacOS")),
            found(Platform::Mac, &[("HOME", &home), ("KICAD_STOCK_DATA_HOME", &missing)], plain),
            found(Platform::Unix, &[("HOME", &home)], plain),
        ];
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(results, [Some(of_user), Some(of_cli), Some(own), None, None]);
    }

    #[test]
    fn a_macos_bundle_keeps_the_stock_data_in_contents_shared_support() {
        let bundle = "/Applications/Kelvin.app/Contents/SharedSupport";
        assert_eq!(resolved(Platform::Mac, &[], Some("/Applications/Kelvin.app/Contents/MacOS")), paths(bundle, FOLDERS));
        let appdir = resolved(Platform::Mac, &[("APPDIR", "/tmp/image")], Some("/Applications/Kelvin.app/Contents/MacOS"));
        assert_eq!(appdir[1], Some(PathBuf::from(format!("{bundle}/symbols"))));
        let moved = resolved(Platform::Mac, &[("KICAD_STOCK_DATA_HOME", "/data/stock")], Some("/Applications/Kelvin.app/Contents/MacOS"));
        assert_eq!(moved[0], Some(PathBuf::from("/data/stock")));
        assert_eq!(moved[1], Some(PathBuf::from(format!("{bundle}/symbols"))));
    }

    #[test]
    fn the_bundle_root_of_an_auxiliary_program_is_the_main_bundle() {
        let nested = "/Applications/Kelvin/Kelvin.app/Contents/Applications/Pcb.app/Contents/MacOS";
        let root = with_sources(Platform::Mac, &[], Some(nested), get_osx_bundle_root);
        assert_eq!(root, Some(PathBuf::from("/Applications/Kelvin/Kelvin.app")));
        let plain = with_sources(Platform::Mac, &[], Some("/opt/kelvin/bin"), get_osx_kicad_data_dir);
        assert_eq!(plain, Some(PathBuf::from("/opt/kelvin/bin/Contents/SharedSupport")));
        let short = with_sources(Platform::Mac, &[], Some("/MacOS"), get_osx_bundle_root);
        assert_eq!(short, Some(PathBuf::from("/MacOS")));
    }

    #[test]
    fn the_run_from_build_dir_variable_moves_the_stock_data_to_the_build_root_but_not_the_libraries_of_a_bundle() {
        let environment = [("KICAD_RUN_FROM_BUILD_DIR", "")];
        let mac = with_sources(Platform::Mac, &environment, Some("/work/build/pcbnew/Kelvin.app/Contents/MacOS"), |sources| {
            (get_stock_data_path(sources, true), get_stock_data_path(sources, false), get_stock_symbols_path(sources), get_stock_scripting_path(sources))
        });
        assert_eq!(mac.0, Some(PathBuf::from("/work/build")));
        assert_eq!(mac.1, Some(PathBuf::from("/work/build/pcbnew/Kelvin.app/Contents/SharedSupport")));
        assert_eq!(mac.2, Some(PathBuf::from("/work/build/pcbnew/Kelvin.app/Contents/SharedSupport/symbols")));
        assert_eq!(mac.3, Some(PathBuf::from("/work/build/scripting")));
        let windows = with_sources(Platform::Windows, &environment, Some("/opt/kelvin/bin"), |sources| get_stock_data_path(sources, true));
        assert_eq!(windows, Some(PathBuf::from("/opt/kelvin")));
    }

    #[test]
    fn on_other_systems_the_build_root_is_the_nearest_folder_above_the_program_with_json_schemas() {
        let root = crate::test_ref::scratch("paths-build");
        let program = root.join("eeschema").join("deep");
        std::fs::create_dir_all(&program).unwrap();
        std::fs::create_dir_all(root.join("schemas")).unwrap();
        std::fs::write(root.join("schemas").join("project.schema.json"), "{}").unwrap();
        let found = with_sources(Platform::Unix, &[("KICAD_RUN_FROM_BUILD_DIR", "1")], Some(&program.to_string_lossy()), |sources| get_stock_data_path(sources, true));
        let ignored = with_sources(Platform::Unix, &[("KICAD_RUN_FROM_BUILD_DIR", "1")], Some(&program.to_string_lossy()), |sources| get_stock_data_path(sources, false));
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(found, Some(root));
        assert_eq!(ignored, Some(program.parent().unwrap().join("share").join("kicad")));
    }
}
