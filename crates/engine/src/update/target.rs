use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use kelvin_launcher::layout;
use kelvin_launcher::version::valid_version;

use super::trust;

pub const BUNDLE_ID: &str = "dev.kelvin.Kelvin";
pub const MARKER: &str = "KELVIN-PACKAGE";
pub const INVENTORY: &str = "KELVIN-FILES";
const SHARED: [&str; 19] = [".local", "usr", "local", "opt", "bin", "sbin", "lib", "etc", "var", "home", "Users", "Applications", "Library", "AppData", "Program Files", "Program Files (x86)", "ProgramData", "Windows", "System32"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Install {
    pub root: PathBuf,
    pub unit: PathBuf,
    pub state: PathBuf,
}

pub(super) fn app_program(unit: &Path) -> PathBuf {
    program_folder(unit).join(if cfg!(windows) { "kelvin-app.exe" } else { "kelvin-app" })
}

pub(super) fn cli_program(unit: &Path) -> PathBuf {
    program_folder(unit).join(if cfg!(windows) { "kelvin.exe" } else { "kelvin" })
}

fn program_folder(unit: &Path) -> PathBuf {
    if cfg!(target_os = "macos") { unit.join("Contents").join("MacOS") } else { unit.join("bin") }
}

fn home() -> Option<PathBuf> {
    ["HOME", "USERPROFILE"].iter().find_map(|name| std::env::var_os(name).filter(|value| !value.is_empty())).map(PathBuf::from)
}

pub(super) fn install_key(root: &Path) -> String {
    let hash = root.to_string_lossy().bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3));
    format!("{hash:016x}")
}

pub(super) fn bundle_state(root: &Path) -> Result<PathBuf, String> {
    let home = home().ok_or("there is no home folder for the update state")?;
    Ok(home.join("Library").join("Caches").join("kelvin").join("updates").join(install_key(root)))
}

pub(super) fn lock_beside(root: &Path) -> PathBuf {
    sibling(root, ".", ".lock").unwrap_or_default()
}

pub(super) fn previous_folder() -> Result<PathBuf, String> {
    let home = home().ok_or("there is no home folder to keep the previous version in")?;
    Ok(home.join("Library").join("Application Support").join("Kelvin").join("previous"))
}

pub(super) fn shape(root: &Path, home: Option<&Path>) -> Result<(), String> {
    if !root.is_absolute() || root.components().count() < 3 || root.components().any(|part| matches!(part, Component::ParentDir | Component::CurDir)) {
        return Err("it does not run from an installed package".to_owned());
    }
    let name = root.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    if SHARED.iter().any(|shared| shared.eq_ignore_ascii_case(&name)) || home.is_some_and(|home| home.starts_with(root)) {
        return Err(format!("it sits in a folder that other programs use ({})", root.display()));
    }
    Ok(())
}

fn bundle_text(root: &Path, key: &str) -> Result<String, String> {
    let plist = root.join("Contents").join("Info.plist");
    let budget = super::unpack::Budget { deadline: Duration::from_secs(20), output: 64 << 10, grow: None };
    super::unpack::run_with(Command::new("/usr/libexec/PlistBuddy").arg("-c").arg(format!("Print :{key}")).arg(&plist), "reading Info.plist", &budget).map(|text| text.trim().to_owned()).map_err(|fault| format!("{}: {fault}", plist.display()))
}

pub(super) fn bundle_identifier(root: &Path) -> Result<String, String> {
    bundle_text(root, "CFBundleIdentifier")
}

pub(super) fn installed_version(unit: &Path) -> Result<String, String> {
    let version = if cfg!(target_os = "macos") {
        bundle_text(unit, "CFBundleShortVersionString")?
    } else {
        std::fs::read_to_string(unit.join("VERSION")).map(|text| text.trim().to_owned()).map_err(|_| "the package does not say which version it is".to_owned())?
    };
    if valid_version(&version) { Ok(version) } else { Err(format!("{version:?} is not a version")) }
}

fn is_regular(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file())
}

pub(super) fn validate_unit(unit: &Path) -> Result<(), String> {
    let not_a_package = || "it does not run from an installed package".to_owned();
    if cfg!(target_os = "macos") {
        if !unit.extension().is_some_and(|extension| extension == "app") {
            return Err("it does not run from an app bundle".to_owned());
        }
        if !bundle_identifier(unit).is_ok_and(|identifier| identifier == BUNDLE_ID) {
            return Err(not_a_package());
        }
    } else {
        let marker = std::fs::read_to_string(unit.join(MARKER)).map_err(|_| not_a_package())?;
        if marker.trim() != BUNDLE_ID || !is_regular(&unit.join("VERSION")) || !is_regular(&unit.join(INVENTORY)) {
            return Err(not_a_package());
        }
    }
    if is_regular(&app_program(unit)) && is_regular(&cli_program(unit)) { Ok(()) } else { Err(not_a_package()) }
}

pub(super) fn detect(exe: &Path) -> Result<Install, String> {
    let program_folder = exe.parent().ok_or("the program has no folder")?;
    let unit = if cfg!(target_os = "macos") { program_folder.parent().and_then(Path::parent) } else { program_folder.parent() }.ok_or("the program is not inside an installed package")?;
    if cfg!(target_os = "macos") {
        if !unit.extension().is_some_and(|extension| extension == "app") || program_folder.file_name().is_none_or(|name| name != "MacOS") {
            return Err("it does not run from an app bundle".to_owned());
        }
        if unit.components().any(|part| part.as_os_str() == "AppTranslocation") {
            return Err("macOS opened it from a read-only place; move Kelvin to the Applications folder and open it from there".to_owned());
        }
        shape(unit, home().as_deref())?;
        validate_unit(unit)?;
        return Ok(Install { root: unit.to_path_buf(), unit: unit.to_path_buf(), state: bundle_state(unit)? });
    }
    if program_folder.file_name().is_none_or(|name| name != "bin") {
        return Err("it does not run from an installed package".to_owned());
    }
    let folder = unit.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let named = layout::version_of_folder(&folder).ok_or("it does not run from an installed package")?;
    let root = unit.parent().ok_or("the package has no folder")?;
    shape(root, home().as_deref())?;
    validate_unit(unit)?;
    if installed_version(unit)? != named {
        return Err("the folder of this version names another version".to_owned());
    }
    if !is_regular(&layout::gui_launcher(root)) || !is_regular(&layout::cli_launcher(root)) {
        return Err("it does not run from an installed package".to_owned());
    }
    Ok(Install { root: root.to_path_buf(), unit: unit.to_path_buf(), state: root.join(layout::STATE) })
}

pub(super) fn writable(install: &Install) -> Result<(), String> {
    writable_in(if cfg!(target_os = "macos") { install.root.parent().ok_or("the install folder has no parent")? } else { install.root.as_path() })
}

pub(super) fn writable_in(folder: &Path) -> Result<(), String> {
    let unwritable = |_| format!("the folder {} is not writable", folder.display());
    let probe = folder.join(format!(".kelvin-write-test-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos())));
    std::fs::OpenOptions::new().write(true).create_new(true).open(&probe).map_err(unwritable)?;
    std::fs::remove_file(&probe).map_err(unwritable)
}

pub(super) fn sibling(root: &Path, prefix: &str, suffix: &str) -> Result<PathBuf, String> {
    let parent = root.parent().ok_or("the install folder has no parent")?;
    let name = root.file_name().ok_or("the install folder has no name")?.to_string_lossy();
    Ok(parent.join(format!("{prefix}{name}{suffix}")))
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Entry {
    Folder,
    File { size: u64, digest: String },
}

fn is_compiled(name: &str) -> bool {
    name.ends_with(".pyc") || name.ends_with(".pyo")
}

fn walk(unit: &Path, digests: bool, listed: &std::collections::BTreeMap<String, Entry>) -> std::io::Result<Vec<String>> {
    let (mut found, mut stack) = (Vec::new(), vec![(unit.to_path_buf(), String::new(), false)]);
    while let Some((directory, prefix, in_cache)) = stack.pop() {
        for entry in std::fs::read_dir(&directory)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let relative = format!("{prefix}{name}");
            if relative == INVENTORY {
                continue;
            }
            let meta = std::fs::symlink_metadata(entry.path())?;
            let cache = name == "__pycache__" && !in_cache && !listed.contains_key(&relative);
            if meta.is_dir() {
                if !cache && !matches!(listed.get(&relative), Some(Entry::Folder)) {
                    found.push(format!("{relative}/"));
                }
                stack.push((entry.path(), format!("{relative}/"), cache));
            } else if meta.is_file() {
                let expected = listed.get(&relative);
                let same = match expected {
                    Some(Entry::File { size, digest }) => *size == meta.len() && (!digests || trust::hash_of(&entry.path()).is_ok_and(|actual| actual == *digest)),
                    _ => in_cache && is_compiled(&name),
                };
                if !same {
                    found.push(relative);
                }
            } else {
                found.push(relative);
            }
        }
    }
    Ok(found)
}

fn parse_inventory(text: &str) -> Result<std::collections::BTreeMap<String, Entry>, String> {
    let mut lines = text.lines();
    if lines.next() != Some("kelvin-files 2") {
        return Err("the file list is not the one that this Kelvin reads".to_owned());
    }
    let mut listed = std::collections::BTreeMap::new();
    for line in lines {
        let parts: Vec<&str> = line.split('\t').collect();
        let (name, entry) = match parts.as_slice() {
            ["d", name] => (*name, Entry::Folder),
            ["f", size, digest, name] => (*name, Entry::File { size: size.parse().map_err(|_| "the file list is damaged")?, digest: (*digest).to_owned() }),
            _ => return Err("the file list is damaged".to_owned()),
        };
        if listed.insert(name.to_owned(), entry).is_some() {
            return Err("the file list names a file twice".to_owned());
        }
    }
    Ok(listed)
}

pub fn write_inventory(unit: &Path) -> std::io::Result<()> {
    let (mut lines, mut stack) = (Vec::new(), vec![(unit.to_path_buf(), String::new())]);
    while let Some((directory, prefix)) = stack.pop() {
        for entry in std::fs::read_dir(&directory)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let relative = format!("{prefix}{name}");
            if relative == INVENTORY {
                continue;
            }
            if relative.contains(['\t', '\n', '\r']) {
                return Err(std::io::Error::other(format!("{relative} has a character that the file list cannot hold")));
            }
            let meta = std::fs::symlink_metadata(entry.path())?;
            if meta.is_dir() {
                lines.push((relative.clone(), format!("d\t{relative}")));
                stack.push((entry.path(), format!("{relative}/")));
            } else if meta.is_file() {
                let digest = trust::hash_of(&entry.path()).map_err(std::io::Error::other)?;
                lines.push((relative.clone(), format!("f\t{}\t{digest}\t{relative}", meta.len())));
            } else {
                return Err(std::io::Error::other(format!("{relative} is neither a file nor a folder")));
            }
        }
    }
    lines.sort();
    let mut text = String::from("kelvin-files 2\n");
    for (_, line) in lines {
        text.push_str(&line);
        text.push('\n');
    }
    std::fs::write(unit.join(INVENTORY), text)
}

pub(super) fn differences(unit: &Path, digests: bool) -> Result<Vec<String>, String> {
    let path = unit.join(INVENTORY);
    let text = std::fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let listed = parse_inventory(&text)?;
    let mut found = walk(unit, digests, &listed).map_err(|error| format!("{}: {error}", unit.display()))?;
    for name in listed.keys() {
        if std::fs::symlink_metadata(unit.join(name)).is_err() {
            found.push(name.clone());
        }
    }
    found.sort();
    found.dedup();
    Ok(found)
}

pub fn foreign(unit: &Path) -> Result<Vec<String>, String> {
    if cfg!(target_os = "macos") { Ok(Vec::new()) } else { differences(unit, true) }
}

#[cfg(test)]
pub(super) fn fake_unit(unit: &Path, version: &str) {
    fake_unit_of(unit, version, BUNDLE_ID);
}

#[cfg(test)]
fn fake_unit_of(unit: &Path, version: &str, identifier: &str) {
    std::fs::create_dir_all(program_folder(unit)).unwrap();
    std::fs::write(app_program(unit), format!("app {version}")).unwrap();
    std::fs::write(cli_program(unit), format!("cli {version}")).unwrap();
    if cfg!(target_os = "macos") {
        std::fs::write(unit.join("Contents").join("Info.plist"), format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>{identifier}</string><key>CFBundleShortVersionString</key><string>{version}</string><key>CFBundleExecutable</key><string>kelvin-app</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>\n")).unwrap();
    } else {
        std::fs::write(unit.join(MARKER), format!("{identifier}\n")).unwrap();
        std::fs::write(unit.join("VERSION"), format!("{version}\n")).unwrap();
        std::fs::create_dir_all(unit.join("share")).unwrap();
        std::fs::write(unit.join("share").join("stock.txt"), format!("stock {version}")).unwrap();
        write_inventory(unit).unwrap();
    }
}

#[cfg(test)]
pub(super) fn fake_install(parent: &Path, version: &str) -> Install {
    if cfg!(target_os = "macos") {
        let root = parent.join("Kelvin.app");
        fake_unit(&root, version);
        return Install { state: bundle_state(&root).unwrap(), unit: root.clone(), root };
    }
    let root = parent.join("Kelvin");
    std::fs::create_dir_all(root.join(layout::STATE)).unwrap();
    std::fs::write(layout::gui_launcher(&root), b"launcher").unwrap();
    std::fs::write(layout::cli_launcher(&root), b"cli launcher").unwrap();
    let unit = root.join(layout::app_folder_name(version));
    fake_unit(&unit, version);
    Install { state: root.join(layout::STATE), unit, root }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parent(name: &str) -> PathBuf {
        let parent = std::env::temp_dir().join(format!("kelvin-target-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&parent);
        std::fs::create_dir_all(&parent).unwrap();
        parent
    }

    #[test]
    fn only_a_marked_package_layout_is_an_install_and_a_build_folder_or_a_decoy_is_not() {
        let parent = parent("layout");
        let install = fake_install(&parent, "0.2.1");
        assert_eq!(detect(&app_program(&install.unit)).unwrap(), install);

        let build = parent.join("target").join("debug");
        std::fs::create_dir_all(&build).unwrap();
        std::fs::write(build.join(if cfg!(windows) { "kelvin-app.exe" } else { "kelvin-app" }), b"app").unwrap();
        assert!(detect(&build.join(if cfg!(windows) { "kelvin-app.exe" } else { "kelvin-app" })).is_err());

        let decoy_folder = if cfg!(target_os = "macos") { install.unit.join("Contents").join("Frameworks") } else { install.unit.join("tools") };
        std::fs::create_dir_all(&decoy_folder).unwrap();
        let decoy = decoy_folder.join(if cfg!(windows) { "kelvin-app.exe" } else { "kelvin-app" });
        std::fs::write(&decoy, b"app").unwrap();
        assert!(detect(&decoy).is_err(), "a program that is not in the program folder of a package does not update that package");

        std::fs::remove_file(cli_program(&install.unit)).unwrap();
        assert!(detect(&app_program(&install.unit)).is_err(), "a package without its command line program is not an install");

        let stranger = parent.join("stranger");
        std::fs::create_dir_all(&stranger).unwrap();
        let other = fake_install(&stranger, "0.2.1");
        fake_unit_of(&other.unit, "0.2.1", "com.example.Other");
        assert!(detect(&app_program(&other.unit)).is_err(), "a package that names another program is not Kelvin's install");
        let _ = std::fs::remove_dir_all(&parent);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_version_folder_without_its_launcher_without_a_file_list_or_with_another_version_inside_is_not_an_install() {
        let parent = parent("units");
        let install = fake_install(&parent, "0.2.1");
        let exe = app_program(&install.unit);
        assert!(detect(&exe).is_ok());

        std::fs::write(install.unit.join("VERSION"), "0.2.2\n").unwrap();
        assert!(detect(&exe).unwrap_err().contains("another version"), "a folder that names one version and holds another is not trusted");
        std::fs::write(install.unit.join("VERSION"), "0.2.1\n").unwrap();

        std::fs::rename(layout::cli_launcher(&install.root), install.root.join("moved")).unwrap();
        assert!(detect(&exe).is_err(), "a folder without its launchers is not an install");
        std::fs::rename(install.root.join("moved"), layout::cli_launcher(&install.root)).unwrap();

        std::fs::remove_file(install.unit.join(INVENTORY)).unwrap();
        assert!(detect(&exe).is_err(), "a package without its file list cannot tell a user's file from Kelvin's, so it is not an install");

        let renamed = install.root.join("app-latest");
        std::fs::rename(&install.unit, &renamed).unwrap();
        assert!(detect(&app_program(&renamed)).is_err(), "only a folder that is named for its version is a version folder");
        let _ = std::fs::remove_dir_all(&parent);
    }

    #[test]
    fn a_shared_prefix_the_home_folder_and_its_parents_are_refused_and_a_folder_of_its_own_is_not() {
        let home = Path::new(if cfg!(windows) { "C:\\Users\\me" } else { "/home/me" });
        let base = if cfg!(windows) { "C:\\" } else { "/" };
        for shared in ["usr", "usr/local", "opt", ".local", "home", "bin"] {
            let root = Path::new(base).join(shared.replace('/', std::path::MAIN_SEPARATOR_STR));
            assert!(shape(&root, Some(home)).is_err(), "{}", root.display());
        }
        assert!(shape(home, Some(home)).is_err());
        assert!(shape(Path::new(base), Some(home)).is_err());
        assert!(shape(&home.join(".local"), Some(home)).is_err());
        assert!(shape(&home.join("apps").join("Kelvin"), Some(home)).is_ok());
        assert!(shape(&Path::new(base).join("opt").join("kelvin"), Some(home)).is_ok());
        assert!(shape(Path::new("Kelvin"), None).is_err(), "a relative folder is not an install");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_translocated_app_is_refused_with_the_reason() {
        let parent = std::env::temp_dir().join(format!("kelvin-translocated-{}", std::process::id())).join("AppTranslocation").join("ABC").join("d");
        let _ = std::fs::remove_dir_all(&parent);
        let root = parent.join("Kelvin.app");
        fake_unit(&root, "0.2.1");
        let error = detect(&app_program(&root)).unwrap_err();
        assert!(error.contains("read-only"), "{error}");
        let _ = std::fs::remove_dir_all(parent.ancestors().nth(3).unwrap());
    }

    #[test]
    fn a_folder_that_cannot_take_new_files_is_not_writable_and_says_which() {
        let parent = parent("readonly");
        let install = fake_install(&parent, "0.2.1");
        assert!(writable(&install).is_ok());
        let folder = if cfg!(target_os = "macos") { parent.clone() } else { install.root.clone() };
        let mut permissions = std::fs::metadata(&folder).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&folder, permissions.clone()).unwrap();
        let outcome = writable(&install);
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        std::fs::set_permissions(&folder, permissions).unwrap();
        if cfg!(unix) && !is_root() {
            let error = outcome.unwrap_err();
            assert!(error.contains(&folder.display().to_string()) && error.contains("not writable"), "{error}");
        }
        let _ = std::fs::remove_dir_all(&parent);
    }

    fn is_root() -> bool {
        std::env::var("USER").is_ok_and(|user| user == "root")
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_file_list_holds_every_folder_and_the_size_and_digest_of_every_file_and_names_what_differs() {
        let parent = parent("inventory");
        let unit = parent.join("app-0.2.1");
        fake_unit(&unit, "0.2.1");
        assert_eq!(differences(&unit, true).unwrap(), Vec::<String>::new());
        let text = std::fs::read_to_string(unit.join(INVENTORY)).unwrap();
        assert!(text.starts_with("kelvin-files 2\n") && text.contains("d\tshare\n") && text.contains("\tshare/stock.txt\n"), "{text}");
        assert!(!text.contains(INVENTORY));
        let stock = unit.join("share").join("stock.txt");
        let original = std::fs::read(&stock).unwrap();

        let mut changed = original.clone();
        changed[0] ^= 1;
        std::fs::write(&stock, &changed).unwrap();
        assert_eq!(differences(&unit, true).unwrap(), ["share/stock.txt"], "the same size with another content is a different file");
        assert_eq!(differences(&unit, false).unwrap(), Vec::<String>::new(), "without digests only the size is compared");
        std::fs::write(&stock, b"longer content than before").unwrap();
        assert_eq!(differences(&unit, false).unwrap(), ["share/stock.txt"]);
        std::fs::write(&stock, &original).unwrap();

        std::fs::write(unit.join("share").join("mine.txt"), b"my file").unwrap();
        std::fs::create_dir_all(unit.join("my folder")).unwrap();
        assert_eq!(differences(&unit, true).unwrap(), ["my folder/", "share/mine.txt"]);
        std::fs::remove_file(unit.join("share").join("mine.txt")).unwrap();
        std::fs::remove_dir(unit.join("my folder")).unwrap();

        std::fs::remove_file(&stock).unwrap();
        assert_eq!(differences(&unit, true).unwrap(), ["share/stock.txt"], "a missing file is a difference too");
        std::fs::write(&stock, &original).unwrap();

        let cache = unit.join("share").join("__pycache__");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join("module.cpython-313.pyc"), b"compiled").unwrap();
        assert_eq!(differences(&unit, true).unwrap(), Vec::<String>::new(), "compiled python files that the program itself makes are not the user's");
        std::fs::write(cache.join("notes.txt"), b"mine").unwrap();
        assert_eq!(differences(&unit, true).unwrap(), ["share/__pycache__/notes.txt"], "anything else in a python cache is the user's");
        let _ = std::fs::remove_dir_all(&parent);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_file_list_in_another_format_or_a_name_that_it_cannot_hold_is_refused() {
        let parent = parent("format");
        let unit = parent.join("app-0.2.1");
        fake_unit(&unit, "0.2.1");
        std::fs::write(unit.join(INVENTORY), "VERSION\nbin/\n").unwrap();
        assert!(differences(&unit, true).unwrap_err().contains("not the one that this Kelvin reads"));
        std::fs::write(unit.join(INVENTORY), "kelvin-files 2\nf\tx\tabc\tVERSION\n").unwrap();
        assert!(differences(&unit, true).unwrap_err().contains("damaged"));
        std::fs::write(unit.join(INVENTORY), "kelvin-files 2\nd\tshare\nd\tshare\n").unwrap();
        assert!(differences(&unit, true).unwrap_err().contains("twice"));
        std::fs::write(unit.join("tab\tname"), b"x").ok();
        if unit.join("tab\tname").exists() {
            assert!(write_inventory(&unit).is_err());
        }
        let _ = std::fs::remove_dir_all(&parent);
    }
}
