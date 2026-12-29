use std::ffi::OsStr;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::target::{BUNDLE_ID, INVENTORY, MARKER, app_program, cli_program, differences, installed_version};
use kelvin_launcher::layout;

#[cfg(any(target_os = "macos", test))]
const TEAM: &str = "DV6NC6KRYL";
const MAX_ENTRIES: usize = 200_000;
const MAX_DEPTH: usize = 64;

#[cfg(target_os = "macos")]
pub(super) const ASSET: Option<&str> = if cfg!(target_arch = "aarch64") { Some("Kelvin-macos-arm64.dmg") } else { None };
#[cfg(target_os = "windows")]
pub(super) const ASSET: Option<&str> = if cfg!(target_arch = "x86_64") { Some("Kelvin-windows-x64.zip") } else { None };
#[cfg(target_os = "linux")]
pub(super) const ASSET: Option<&str> = if cfg!(target_arch = "x86_64") { Some("Kelvin-linux-x86_64.tar.xz") } else { None };

#[derive(Debug)]
pub(super) enum Fault {
    Bad(String),
    Io(String),
    Said(String),
}

impl Fault {
    pub fn refuses(&self) -> bool {
        matches!(self, Fault::Bad(_))
    }

    #[cfg(target_os = "macos")]
    fn verdict(self) -> Fault {
        match self {
            Fault::Said(text) => Fault::Bad(text),
            other => other,
        }
    }
}

impl std::fmt::Display for Fault {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Fault::Bad(text) | Fault::Io(text) | Fault::Said(text)) = self;
        formatter.write_str(text)
    }
}

fn bad<T>(text: impl Into<String>) -> Result<T, Fault> {
    Err(Fault::Bad(text.into()))
}

pub(super) struct Budget {
    pub deadline: Duration,
    pub output: usize,
    pub grow: Option<(PathBuf, u64)>,
}

#[cfg(target_os = "macos")]
const QUICK: Budget = Budget { deadline: Duration::from_secs(120), output: 1 << 20, grow: None };
const LISTING: Budget = Budget { deadline: Duration::from_secs(300), output: 64 << 20, grow: None };
const EXPANDED: u64 = 6 << 30;

fn size_of(folder: &Path) -> u64 {
    let (mut total, mut stack) = (0u64, vec![folder.to_path_buf()]);
    while let Some(directory) = stack.pop() {
        for entry in std::fs::read_dir(&directory).into_iter().flatten().flatten() {
            match entry.metadata() {
                Ok(meta) if meta.is_dir() => stack.push(entry.path()),
                Ok(meta) => total += meta.len(),
                Err(_) => {}
            }
        }
    }
    total
}

fn read_up_to(source: impl Read + Send + 'static, limit: usize) -> std::thread::JoinHandle<(Vec<u8>, bool)> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let mut taken = source.take(limit as u64 + 1);
        let _ = taken.read_to_end(&mut bytes);
        let over = bytes.len() > limit;
        bytes.truncate(limit);
        (bytes, over)
    })
}

pub(super) fn run_with(command: &mut Command, what: &str, budget: &Budget) -> Result<String, Fault> {
    let mut child = crate::command_line::without_a_window(command).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|error| Fault::Io(format!("{what} could not start: {error}")))?;
    let out = read_up_to(child.stdout.take().ok_or_else(|| Fault::Io(format!("{what} has no output")))?, budget.output);
    let err = read_up_to(child.stderr.take().ok_or_else(|| Fault::Io(format!("{what} has no output")))?, 8192);
    let started = Instant::now();
    let mut checked = Instant::now();
    let stopped = |child: &mut std::process::Child, fault: Fault| {
        let _ = child.kill();
        let _ = child.wait();
        fault
    };
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() >= budget.deadline => return Err(stopped(&mut child, Fault::Io(format!("{what} did not finish in {} seconds", budget.deadline.as_secs())))),
            Ok(None) => {}
            Err(error) => return Err(stopped(&mut child, Fault::Io(format!("{what} cannot be watched: {error}")))),
        }
        if let Some((folder, limit)) = &budget.grow
            && checked.elapsed() >= Duration::from_millis(500)
        {
            checked = Instant::now();
            if size_of(folder) > *limit {
                return Err(stopped(&mut child, Fault::Bad(format!("{what} would unpack more than {} GiB", limit >> 30))));
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    if let Some((folder, limit)) = &budget.grow
        && size_of(folder) > *limit
    {
        return Err(Fault::Bad(format!("{what} would unpack more than {} GiB", limit >> 30)));
    }
    let ((bytes, over), (said, _)) = (out.join().map_err(|_| Fault::Io(format!("{what} output was lost")))?, err.join().map_err(|_| Fault::Io(format!("{what} output was lost")))?);
    if over {
        return bad(format!("{what} printed more than {} MiB", budget.output >> 20));
    }
    if status.success() {
        return Ok(String::from_utf8_lossy(&bytes).into_owned());
    }
    let said = String::from_utf8_lossy(&said);
    Err(Fault::Said(format!("{what} failed ({status}): {}", said.trim().lines().last().unwrap_or(""))))
}

#[cfg(target_os = "macos")]
fn run(command: &mut Command, what: &str) -> Result<String, Fault> {
    run_with(command, what, &QUICK)
}

pub(super) fn entry_name_is_safe(name: &str) -> bool {
    let name = name.strip_prefix("./").unwrap_or(name);
    !name.is_empty() && !name.starts_with(['/', '\\']) && !name.contains(['\\', ':', '\0']) && name.trim_end_matches('/').split('/').all(|part| !part.is_empty() && part != "." && part != "..")
}

fn check_listing(names: &str, long: &str) -> Result<String, Fault> {
    let names: Vec<&str> = names.lines().collect();
    let kinds: Vec<char> = long.lines().filter_map(|line| line.chars().next()).collect();
    if names.is_empty() || names.len() > MAX_ENTRIES || names.len() != kinds.len() {
        return bad("the package listing is not understood");
    }
    let mut top: Option<&str> = None;
    for (name, kind) in names.iter().zip(&kinds) {
        if *kind != '-' && *kind != 'd' {
            return bad(format!("the package holds a link or a special file: {name}"));
        }
        if !entry_name_is_safe(name) {
            return bad(format!("the package holds a path that leaves its folder: {name}"));
        }
        let first = name.strip_prefix("./").unwrap_or(name).split('/').next().unwrap_or("");
        if top.is_some_and(|top| top != first) {
            return bad("the package does not hold exactly one program folder");
        }
        top = Some(first);
    }
    top.map(str::to_owned).ok_or_else(|| Fault::Bad("the package is empty".to_owned()))
}

fn lexical_inside(root: &Path, link: &Path, target: &Path) -> bool {
    if target.is_absolute() {
        return false;
    }
    let mut at: Vec<_> = link.parent().unwrap_or(root).strip_prefix(root).map(|relative| relative.components().collect()).unwrap_or_default();
    for part in target.components() {
        match part {
            Component::Normal(name) => at.push(Component::Normal(name)),
            Component::ParentDir => {
                if at.pop().is_none() {
                    return false;
                }
            }
            Component::CurDir => {}
            _ => return false,
        }
    }
    true
}

pub(super) fn check_tree(root: &Path, links_inside: bool) -> Result<(), Fault> {
    let io = |text: String| Fault::Io(text);
    let (mut stack, mut seen) = (vec![(root.to_path_buf(), 0usize)], 0usize);
    while let Some((directory, depth)) = stack.pop() {
        if depth > MAX_DEPTH {
            return bad("the package nests folders too deep");
        }
        for entry in std::fs::read_dir(&directory).map_err(|error| io(format!("{}: {error}", directory.display())))? {
            let path = entry.map_err(|error| io(error.to_string()))?.path();
            seen += 1;
            if seen > MAX_ENTRIES {
                return bad("the package holds too many files");
            }
            let meta = std::fs::symlink_metadata(&path).map_err(|error| io(format!("{}: {error}", path.display())))?;
            let name = path.strip_prefix(root).unwrap_or(&path).display().to_string();
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if meta.file_attributes() & 0x400 != 0 {
                    return bad(format!("the package holds a link: {name}"));
                }
            }
            let kind = meta.file_type();
            if kind.is_symlink() {
                let target = std::fs::read_link(&path).map_err(|error| io(format!("{}: {error}", path.display())))?;
                if !links_inside || !lexical_inside(root, &path, &target) {
                    return bad(format!("the package holds a link that leads out of it: {name}"));
                }
            } else if kind.is_dir() {
                stack.push((path, depth + 1));
            } else if kind.is_file() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt;
                    if !links_inside && meta.nlink() > 1 {
                        return bad(format!("the package holds a hard link: {name}"));
                    }
                }
            } else {
                return bad(format!("the package holds a special file: {name}"));
            }
        }
    }
    Ok(())
}

fn is_regular(path: &Path) -> Result<bool, Fault> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => Ok(meta.is_file()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(Fault::Io(format!("{}: {error}", path.display()))),
    }
}

pub(super) fn check_package(root: &Path) -> Result<(), Fault> {
    let mut needed = vec![app_program(root), cli_program(root)];
    if cfg!(target_os = "macos") {
        needed.push(root.join("Contents").join("Info.plist"));
    } else {
        needed.extend([root.join("VERSION"), root.join(MARKER), root.join(INVENTORY)]);
    }
    for path in &needed {
        if !is_regular(path)? {
            return bad(format!("the package lacks {}", path.strip_prefix(root).unwrap_or(path).display()));
        }
    }
    if !cfg!(target_os = "macos") && std::fs::read_to_string(root.join(MARKER)).is_ok_and(|text| text.trim() != BUNDLE_ID) {
        return bad("the package is not Kelvin's");
    }
    Ok(())
}

#[cfg(any(not(target_os = "macos"), test))]
fn tar() -> PathBuf {
    if cfg!(windows) {
        std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from).join("System32").join("tar.exe")
    } else {
        PathBuf::from("tar")
    }
}

#[cfg(any(not(target_os = "macos"), test))]
fn list(archive: &Path) -> Result<String, Fault> {
    let names = run_with(Command::new(tar()).arg("-tf").arg(archive), "listing the archive", &LISTING)?;
    let long = run_with(Command::new(tar()).arg("-tvf").arg(archive), "listing the archive", &LISTING)?;
    check_listing(&names, &long)
}

#[cfg(not(target_os = "macos"))]
pub(super) fn extract(archive: &Path, container: &Path, _root: &OsStr, version: &str, _scratch: &Path) -> Result<PathBuf, Fault> {
    let top = list(archive)?;
    let budget = Budget { deadline: Duration::from_secs(1800), output: 1 << 20, grow: Some((container.to_path_buf(), EXPANDED)) };
    run_with(Command::new(tar()).arg("-xf").arg(archive).arg("-C").arg(container), "unpacking the archive", &budget)?;
    let unpacked = container.join(&top);
    check_tree(&unpacked, false)?;
    let unit = unpacked.join(layout::app_folder_name(version));
    if !std::fs::symlink_metadata(&unit).is_ok_and(|meta| meta.is_dir()) {
        return bad(format!("the package does not hold {}", layout::app_folder_name(version)));
    }
    check_package(&unit)?;
    let listed = differences(&unit, true).map_err(Fault::Io)?;
    if let Some(first) = listed.first() {
        return bad(format!("the package does not match its own file list ({first})"));
    }
    Ok(unit)
}

#[cfg(target_os = "macos")]
fn mounted<T>(archive: &Path, scratch: &Path, work: impl FnOnce(&Path) -> Result<T, Fault>) -> Result<T, Fault> {
    let mount = scratch.join(format!("mount-{}", std::process::id()));
    let _ = std::fs::remove_dir(&mount);
    std::fs::create_dir_all(scratch).and_then(|()| std::fs::create_dir(&mount)).map_err(|error| Fault::Io(format!("{}: {error}", mount.display())))?;
    let attached = run_with(Command::new("hdiutil").args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"]).arg(&mount).arg(archive), "attaching the disk image", &Budget { deadline: Duration::from_secs(300), output: 1 << 20, grow: None });
    let outcome = attached.and_then(|_| work(&mount));
    let detached = run(Command::new("hdiutil").arg("detach").arg(&mount), "detaching the disk image").or_else(|_| run(Command::new("hdiutil").args(["detach", "-force"]).arg(&mount), "detaching the disk image"));
    let _ = std::fs::remove_dir(&mount);
    let done = outcome?;
    detached?;
    Ok(done)
}

#[cfg(target_os = "macos")]
fn the_app(mount: &Path) -> Result<PathBuf, Fault> {
    let apps: Vec<PathBuf> = std::fs::read_dir(mount).map_err(|error| Fault::Io(error.to_string()))?.filter_map(Result::ok).map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|extension| extension == "app")).collect();
    match apps.as_slice() {
        [app] => Ok(app.clone()),
        _ => bad("the disk image does not hold exactly one app"),
    }
}

#[cfg(target_os = "macos")]
pub(super) fn inspect(archive: &Path, scratch: &Path) -> Result<String, Fault> {
    mounted(archive, scratch, |mount| {
        let app = the_app(mount)?;
        check_tree(&app, true)?;
        check_package(&app)?;
        check_signature(&app)?;
        staged_version(&app)
    })
}

#[cfg(target_os = "macos")]
pub(super) fn extract(archive: &Path, container: &Path, name: &OsStr, _version: &str, scratch: &Path) -> Result<PathBuf, Fault> {
    let staged = container.join(name);
    mounted(archive, scratch, |mount| {
        let app = the_app(mount)?;
        run_with(Command::new("ditto").arg(&app).arg(&staged), "copying the app", &Budget { deadline: Duration::from_secs(1800), output: 1 << 20, grow: Some((container.to_path_buf(), EXPANDED)) }).map(|_| ())
    })?;
    check_tree(&staged, true)?;
    check_package(&staged)?;
    Ok(staged)
}

pub(super) fn staged_version(root: &Path) -> Result<String, Fault> {
    #[cfg(not(target_os = "macos"))]
    if let Err(error) = std::fs::read(root.join("VERSION"))
        && error.kind() != std::io::ErrorKind::NotFound
    {
        return Err(Fault::Io(format!("{}: {error}", root.join("VERSION").display())));
    }
    #[cfg(target_os = "macos")]
    {
        let identifier = super::target::bundle_identifier(root).or_else(|error| bad(error))?;
        if identifier != BUNDLE_ID {
            return bad(format!("the app is {identifier}, not Kelvin"));
        }
    }
    installed_version(root).or_else(bad)
}

#[cfg(any(target_os = "macos", test))]
fn requirement() -> String {
    format!("anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] /* exists */ and certificate leaf[field.1.2.840.113635.100.6.1.13] /* exists */ and certificate leaf[subject.OU] = \"{TEAM}\"")
}

#[cfg(target_os = "macos")]
pub(super) fn check_signature(app: &Path) -> Result<(), Fault> {
    let slow = Budget { deadline: Duration::from_secs(300), output: 1 << 20, grow: None };
    run_with(Command::new("codesign").args(["--verify", "--deep", "--strict"]).arg(app), "the code signature check", &slow).map_err(Fault::verdict)?;
    run_with(Command::new("codesign").args(["--verify", "--strict"]).arg(format!("-R={}", requirement())).arg(app), "the check for Kelvin's team", &slow)
        .map(|_| ())
        .map_err(|fault| match fault {
            Fault::Said(error) => Fault::Bad(format!("the app is not signed by Kelvin's developer team {TEAM}: {error}")),
            other => other,
        })
}

#[cfg(not(target_os = "macos"))]
pub(super) fn check_signature(_root: &Path) -> Result<(), Fault> {
    Ok(())
}

pub(super) fn verify_bundle(app: &Path) -> Result<(), Fault> {
    if !cfg!(target_os = "macos") {
        return Ok(());
    }
    let slow = Budget { deadline: Duration::from_secs(300), output: 1 << 20, grow: None };
    run_with(Command::new("codesign").args(["--verify", "--deep", "--strict"]).arg(app), "the code signature check", &slow).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::target::fake_unit;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("kelvin-unpack-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn the_requirement_names_the_team_and_the_developer_id_certificates_and_nothing_looser() {
        let text = requirement();
        assert!(text.starts_with("anchor apple generic and "), "{text}");
        assert!(text.contains("certificate leaf[subject.OU] = \"DV6NC6KRYL\""), "{text}");
        assert!(text.contains("1.2.840.113635.100.6.2.6") && text.contains("1.2.840.113635.100.6.1.13"), "{text}");
    }

    #[test]
    fn a_path_in_an_archive_must_stay_inside_the_folder_it_is_unpacked_to() {
        for good in ["Kelvin/", "Kelvin/bin/kelvin", "./Kelvin/VERSION", "Kelvin/a b/c.txt"] {
            assert!(entry_name_is_safe(good), "{good}");
        }
        for bad in ["", "/etc/passwd", "../x", "Kelvin/../../x", "Kelvin/./x", "Kelvin//x", "\\x", "c:/x", "Kelvin\\..\\x", "Kelvin/x\0"] {
            assert!(!entry_name_is_safe(bad), "{bad:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_tree_with_a_link_or_a_second_name_for_a_file_is_refused_except_a_link_that_stays_inside_where_the_system_allows_links() {
        let directory = folder("tree");
        let root = directory.join("Kelvin");
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::write(root.join("bin").join("kelvin"), "x").unwrap();
        check_tree(&root, false).unwrap();
        std::os::unix::fs::symlink("kelvin", root.join("bin").join("inside")).unwrap();
        assert!(check_tree(&root, false).unwrap_err().to_string().contains("link"));
        check_tree(&root, true).unwrap();
        std::os::unix::fs::symlink("../../outside", root.join("bin").join("out")).unwrap();
        assert!(check_tree(&root, true).unwrap_err().to_string().contains("leads out"));
        std::fs::remove_file(root.join("bin").join("out")).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", root.join("bin").join("absolute")).unwrap();
        assert!(check_tree(&root, true).unwrap_err().to_string().contains("leads out"));
        std::fs::remove_file(root.join("bin").join("absolute")).unwrap();
        std::fs::remove_file(root.join("bin").join("inside")).unwrap();
        std::fs::hard_link(root.join("bin").join("kelvin"), root.join("bin").join("twin")).unwrap();
        assert!(check_tree(&root, false).unwrap_err().to_string().contains("hard link"));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_package_whose_programs_or_marker_are_not_plain_files_is_refused() {
        let directory = folder("package");
        let root = directory.join("Kelvin");
        fake_unit(&root, "0.3.0");
        check_package(&root).unwrap();
        if !cfg!(target_os = "macos") {
            std::fs::remove_file(root.join(INVENTORY)).unwrap();
            assert!(check_package(&root).unwrap_err().to_string().contains(INVENTORY), "a package without its list of files is refused, so the next update could not tell a user's file from Kelvin's");
            crate::update::target::write_inventory(&root).unwrap();
        }
        std::fs::remove_file(cli_program(&root)).unwrap();
        assert!(check_package(&root).unwrap_err().to_string().contains("lacks"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/bin/sh", cli_program(&root)).unwrap();
            assert!(check_package(&root).unwrap_err().to_string().contains("lacks"), "a link is not a program file");
        }
        let _ = std::fs::remove_dir_all(&directory);
    }

    fn make(directory: &Path, args: &[&str], names: &[&str]) -> PathBuf {
        let archive = directory.join(format!("{}.tar.xz", names.join("-").replace(['/', '.'], "_")));
        let status = Command::new(tar()).arg("-cJf").arg(&archive).args(args).args(names).current_dir(directory.join("source")).status().unwrap();
        assert!(status.success());
        archive
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn an_archive_with_one_program_folder_is_unpacked_to_the_unit_of_its_version_and_loose_files_links_or_a_list_that_differs_are_refused_before_anything_is_trusted() {
        let directory = folder("archive");
        let source = directory.join("source");
        fake_unit(&source.join("Kelvin").join("app-9.9.9"), "9.9.9");
        std::fs::write(source.join("loose.txt"), b"x").unwrap();
        let good = make(&directory, &[], &["Kelvin"]);
        std::fs::create_dir(directory.join("stage")).unwrap();
        let unit = extract(&good, &directory.join("stage"), OsStr::new(""), "9.9.9", &directory).unwrap();
        assert_eq!(unit, directory.join("stage").join("Kelvin").join("app-9.9.9"));
        assert_eq!(std::fs::read(app_program(&unit)).unwrap(), b"app 9.9.9");
        assert_eq!(staged_version(&unit).unwrap(), "9.9.9");
        let missing_stage = extract(&good, &directory.join("absent"), OsStr::new(""), "9.9.9", &directory).unwrap_err();
        assert!(!missing_stage.refuses() && !directory.join("absent").exists(), "a folder that is not there is the caller's fault and is not made: {missing_stage}");

        std::fs::create_dir(directory.join("stage1")).unwrap();
        let wrong = extract(&good, &directory.join("stage1"), OsStr::new(""), "9.9.8", &directory).unwrap_err();
        assert!(wrong.refuses() && wrong.to_string().contains("does not hold app-9.9.8"), "{wrong}");

        let loose = make(&directory, &[], &["Kelvin", "loose.txt"]);
        std::fs::create_dir(directory.join("stage2")).unwrap();
        let refused = extract(&loose, &directory.join("stage2"), OsStr::new(""), "9.9.9", &directory).unwrap_err();
        assert!(refused.to_string().contains("one program folder") && refused.refuses());
        assert_eq!(std::fs::read_dir(directory.join("stage2")).unwrap().count(), 0, "nothing was unpacked");
        let unreadable = extract(&directory.join("missing.tar.xz"), &directory.join("stage2"), OsStr::new(""), "9.9.9", &directory).unwrap_err();
        assert!(!unreadable.refuses(), "an archive that cannot be read is a passing fault, not a verdict on the release: {unreadable}");

        std::fs::write(source.join("Kelvin").join("app-9.9.9").join("share").join("stock.txt"), b"changed after the list was made").unwrap();
        let altered = make(&directory, &[], &["Kelvin"]);
        std::fs::create_dir(directory.join("stage3")).unwrap();
        let refused = extract(&altered, &directory.join("stage3"), OsStr::new(""), "9.9.9", &directory).unwrap_err();
        assert!(refused.refuses() && refused.to_string().contains("stock.txt"), "{refused}");

        std::fs::write(directory.join("escaped"), b"x").unwrap();
        let outside = make(&directory, &["-P"], &["../escaped"]);
        std::fs::create_dir(directory.join("stage4")).unwrap();
        assert!(extract(&outside, &directory.join("stage4"), OsStr::new(""), "9.9.9", &directory).unwrap_err().to_string().contains("leaves its folder"));
        assert_eq!(std::fs::read_dir(directory.join("stage4")).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_version_file_that_cannot_be_read_is_a_fault_of_this_computer_and_a_missing_one_is_a_verdict_on_the_package() {
        let directory = folder("version-file");
        let root = directory.join("Kelvin");
        fake_unit(&root, "0.3.0");
        assert_eq!(staged_version(&root).unwrap(), "0.3.0");
        std::fs::remove_file(root.join("VERSION")).unwrap();
        assert!(staged_version(&root).unwrap_err().refuses(), "a package without a VERSION file does not say which version it is");
        std::fs::create_dir(root.join("VERSION")).unwrap();
        assert!(!staged_version(&root).unwrap_err().refuses(), "a VERSION that cannot be read is not a verdict on the release");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[cfg(unix)]
    #[test]
    fn a_package_folder_that_cannot_be_read_is_a_fault_of_this_computer_and_not_a_verdict_on_the_release() {
        use std::os::unix::fs::PermissionsExt;
        let directory = folder("unreadable-package");
        let root = directory.join("Kelvin");
        fake_unit(&root, "0.3.0");
        let programs = app_program(&root).parent().unwrap().to_path_buf();
        std::fs::set_permissions(&programs, std::fs::Permissions::from_mode(0o000)).unwrap();
        let fault = check_package(&root).unwrap_err();
        std::fs::set_permissions(&programs, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!fault.refuses(), "a read error is not a verdict: {fault}");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[cfg(not(target_os = "macos"))]
    fn waits() -> Command {
        if cfg!(windows) {
            let mut command = Command::new("ping");
            command.args(["-n", "30", "127.0.0.1"]);
            command
        } else {
            let mut command = Command::new("sleep");
            command.arg("30");
            command
        }
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_program_that_hangs_is_stopped_at_its_deadline_and_one_that_prints_too_much_is_stopped_at_its_limit_and_neither_is_a_verdict_on_the_release_except_the_flood() {
        let started = Instant::now();
        let hung = run_with(&mut waits(), "a test program", &Budget { deadline: Duration::from_millis(300), output: 1 << 20, grow: None }).unwrap_err();
        assert!(!hung.refuses() && hung.to_string().contains("did not finish"), "{hung}");
        assert!(started.elapsed() < Duration::from_secs(10), "the hung program was killed and not waited for");

        let directory = folder("flood");
        let source = directory.join("source").join("Kelvin");
        std::fs::create_dir_all(&source).unwrap();
        for index in 0..300 {
            std::fs::write(source.join(format!("a-long-name-for-a-file-number-{index}.txt")), b"x").unwrap();
        }
        let archive = make(&directory, &[], &["Kelvin"]);
        let flood = run_with(Command::new(tar()).arg("-tf").arg(&archive), "listing the archive", &Budget { deadline: Duration::from_secs(60), output: 2000, grow: None }).unwrap_err();
        assert!(flood.refuses() && flood.to_string().contains("printed more than"), "{flood}");
        let all = run_with(Command::new(tar()).arg("-tf").arg(&archive), "listing the archive", &LISTING).unwrap();
        assert_eq!(all.lines().count(), 301, "the same listing within its limit is read whole");
        let failed = run_with(Command::new(tar()).arg("-tf").arg(directory.join("missing")), "listing the archive", &LISTING).unwrap_err();
        assert!(!failed.refuses() && matches!(failed, Fault::Said(_)), "{failed}");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_unpacks_more_than_its_budget_is_stopped_while_it_writes() {
        let directory = folder("grow");
        let container = directory.join("out");
        std::fs::create_dir(&container).unwrap();
        let mut writer = Command::new("sh");
        writer.arg("-c").arg(format!("for i in 1 2 3 4 5 6 7 8 9 10; do head -c 5000 /dev/zero > '{}'/f$i; sleep 0.3; done", container.display()));
        let started = Instant::now();
        let stopped = run_with(&mut writer, "unpacking the archive", &Budget { deadline: Duration::from_secs(60), output: 1 << 20, grow: Some((container.clone(), 12_000)) }).unwrap_err();
        assert!(stopped.refuses() && stopped.to_string().contains("would unpack more than"), "{stopped}");
        assert!(started.elapsed() < Duration::from_millis(2900) && std::fs::read_dir(&container).unwrap().count() < 10, "it was stopped before it finished");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[cfg(unix)]
    #[test]
    fn the_listing_of_a_real_archive_with_a_symbolic_or_a_hard_link_is_refused() {
        let directory = folder("links");
        let source = directory.join("source");
        fake_unit(&source.join("Kelvin"), "9.9.9");
        let plain = make(&directory, &[], &["Kelvin"]);
        assert_eq!(list(&plain).unwrap(), "Kelvin");
        std::os::unix::fs::symlink("/etc/passwd", source.join("Kelvin").join("soft")).unwrap();
        let soft = make(&directory, &[], &["Kelvin"]);
        assert!(list(&soft).unwrap_err().to_string().contains("link"), "{:?}", list(&soft));
        std::fs::remove_file(source.join("Kelvin").join("soft")).unwrap();
        std::fs::hard_link(app_program(&source.join("Kelvin")), source.join("Kelvin").join("hard")).unwrap();
        let hard = make(&directory, &[], &["Kelvin"]);
        assert!(list(&hard).unwrap_err().to_string().contains("link"), "{:?}", list(&hard));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[cfg(target_os = "macos")]
    fn app(directory: &Path, version: &str, identifier: &str) -> PathBuf {
        let app = directory.join("Kelvin.app");
        fake_unit(&app, version);
        for program in [app_program(&app), cli_program(&app)] {
            std::fs::copy("/usr/bin/true", program).unwrap();
        }
        if identifier != BUNDLE_ID {
            let plist = app.join("Contents").join("Info.plist");
            std::fs::write(&plist, std::fs::read_to_string(&plist).unwrap().replace(BUNDLE_ID, identifier)).unwrap();
        }
        app
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_disk_image_is_inspected_and_unpacked_to_the_app_and_the_version_and_identity_are_read_from_it() {
        let directory = folder("dmg");
        let source = directory.join("source");
        app(&source, "9.9.9", BUNDLE_ID);
        let image = directory.join("Kelvin.dmg");
        assert!(Command::new("hdiutil").args(["create", "-quiet", "-volname", "Kelvin", "-format", "UDZO", "-srcfolder"]).arg(&source).arg(&image).status().unwrap().success());
        let error = inspect(&image, &directory).unwrap_err().to_string();
        assert!(error.contains("DV6NC6KRYL") || error.contains("signature"), "an unsigned app is refused when the image is inspected: {error}");
        let incomplete = app(&directory.join("incomplete"), "9.9.9", BUNDLE_ID);
        std::fs::remove_file(cli_program(&incomplete)).unwrap();
        let broken = directory.join("Broken.dmg");
        assert!(Command::new("hdiutil").args(["create", "-quiet", "-volname", "Kelvin", "-format", "UDZO", "-srcfolder"]).arg(directory.join("incomplete")).arg(&broken).status().unwrap().success());
        assert!(inspect(&broken, &directory).unwrap_err().to_string().contains("lacks"), "an app without its command line program is refused before the signature is looked at");
        std::fs::create_dir(directory.join("stage")).unwrap();
        let staged = extract(&image, &directory.join("stage"), OsStr::new("Kelvin.app"), "9.9.9", &directory).unwrap();
        assert_eq!(staged, directory.join("stage").join("Kelvin.app"));
        assert_eq!(staged_version(&staged).unwrap(), "9.9.9");
        assert!(!directory.join(format!("mount-{}", std::process::id())).exists(), "the image is detached and its mount folder removed");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn an_app_of_another_identity_has_no_version_and_an_ad_hoc_signed_app_is_refused() {
        let directory = folder("adhoc");
        let other = app(&directory.join("other"), "9.9.9", "com.example.Other");
        assert!(staged_version(&other).unwrap_err().to_string().contains("not Kelvin"));
        let kelvin = app(&directory.join("kelvin"), "9.9.9", BUNDLE_ID);
        assert!(Command::new("codesign").args(["--force", "--sign", "-"]).arg(&kelvin).status().unwrap().success());
        let error = check_signature(&kelvin).unwrap_err().to_string();
        assert!(error.contains("DV6NC6KRYL"), "{error}");
        let unsigned = app(&directory.join("unsigned"), "9.9.9", BUNDLE_ID);
        assert!(check_signature(&unsigned).is_err());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "release: needs the signed disk image of a release in KELVIN_UPDATE_REAL_DMG"]
    fn the_signed_and_notarized_disk_image_of_a_release_passes_the_team_check() {
        let image = PathBuf::from(std::env::var_os("KELVIN_UPDATE_REAL_DMG").expect("KELVIN_UPDATE_REAL_DMG names the release disk image"));
        let directory = folder("real");
        let version = inspect(&image, &directory).unwrap();
        assert!(kelvin_launcher::version::valid_version(&version), "the image names a release version, got {version:?}");
        let _ = std::fs::remove_dir_all(&directory);
    }
}
