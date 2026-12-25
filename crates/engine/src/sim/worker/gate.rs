use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use crate::project::env_vars::Environment;
use crate::sch::hierarchy::normalize;

use super::PATH_LIMIT;

const FILE_LIMIT: u64 = 16 << 20;
const TOTAL_LIMIT: u64 = 64 << 20;
const MOST_ASKED: usize = 4096;
const MOST_NAMED: usize = 3;

const FOLDER_VARIABLES: [&str; 6] = ["KICAD10_SYMBOL_DIR", "KICAD10_FOOTPRINT_DIR", "KICAD10_3DMODEL_DIR", "KICAD10_TEMPLATE_DIR", "KICAD10_3RD_PARTY", "SPICE_LIB_DIR"];

struct Root {
    named: PathBuf,
    real: PathBuf,
}

pub struct Gate {
    roots: Vec<Root>,
    asked: usize,
    bytes: u64,
    refused: Vec<String>,
}

fn too_wide(folder: &Path, homes: &[PathBuf]) -> bool {
    folder.parent().is_none() || homes.iter().any(|home| home.starts_with(folder))
}

fn plain(part: Component<'_>) -> Option<&str> {
    let Component::Normal(name) = part else { return None };
    let name = name.to_str()?;
    let hidden = name.starts_with('.');
    let odd = cfg!(windows) && (name.contains(':') || name.ends_with(['.', ' ']));
    (!hidden && !odd).then_some(name)
}

fn below(path: &Path, folder: &Path) -> Option<Vec<String>> {
    let same = |a: Component, b: Component| if cfg!(windows) { a.as_os_str().eq_ignore_ascii_case(b.as_os_str()) } else { a == b };
    let mut parts = path.components();
    for wanted in folder.components() {
        if !same(parts.next()?, wanted) {
            return None;
        }
    }
    let names: Option<Vec<String>> = parts.map(|part| plain(part).map(str::to_owned)).collect();
    names.filter(|names| !names.is_empty())
}

impl Gate {
    pub fn of_project(project: &Path) -> (Gate, Vec<(String, String)>) {
        let environment = Environment::from_process();
        let variables: Vec<(String, String)> = FOLDER_VARIABLES.iter().filter_map(|name| Some((name.to_string(), environment.get(name).filter(|value| !value.is_empty())?.to_string()))).collect();
        let homes: Vec<PathBuf> = ["HOME", "USERPROFILE"].into_iter().filter_map(std::env::var_os).map(PathBuf::from).collect();
        let folders: Vec<PathBuf> = std::iter::once(project.to_path_buf()).chain(variables.iter().map(|(_, value)| PathBuf::from(value))).collect();
        (Gate::new(&folders, &homes), variables)
    }

    pub fn new(folders: &[PathBuf], homes: &[PathBuf]) -> Gate {
        let homes: Vec<PathBuf> = homes.iter().filter_map(|home| home.canonicalize().ok()).collect();
        let roots = folders
            .iter()
            .filter(|folder| folder.is_absolute())
            .filter_map(|folder| Some(Root { named: normalize(folder), real: folder.canonicalize().ok()? }))
            .filter(|root| root.real.is_dir() && !too_wide(&root.real, &homes))
            .collect();
        Gate { roots, asked: 0, bytes: 0, refused: Vec::new() }
    }

    pub(super) fn answer(&mut self, asked: &[u8]) -> Option<Vec<u8>> {
        self.asked += 1;
        let text = std::str::from_utf8(asked).ok().filter(|text| text.len() <= PATH_LIMIT && !text.contains('\0'))?;
        match self.read(Path::new(text)) {
            Ok(found) => found,
            Err(why) => {
                if self.refused.len() < MOST_NAMED {
                    let shown: String = text.chars().filter(|c| !c.is_control()).take(200).collect();
                    self.refused.push(format!("{shown} ({why})"));
                }
                None
            }
        }
    }

    pub fn read(&mut self, path: &Path) -> Result<Option<Vec<u8>>, &'static str> {
        if self.asked > MOST_ASKED {
            return Err("too many files");
        }
        let path = normalize(path);
        let found = self.roots.iter().find_map(|root| Some((&root.real, below(&path, &root.named).or_else(|| below(&path, &root.real))?)));
        let Some((root, names)) = found else { return Err("outside the project and the model libraries, or hidden") };
        let Some(file) = open::plain_file(root, &names)? else { return Ok(None) };
        if open::names_on_disk(&file) != Some(1) {
            return Err(HARD_LINK);
        }
        let left = TOTAL_LIMIT - self.bytes;
        let mut bytes = Vec::new();
        file.take(FILE_LIMIT.min(left) + 1).read_to_end(&mut bytes).map_err(|_| "not readable")?;
        if bytes.len() as u64 > FILE_LIMIT.min(left) {
            return Err("too large");
        }
        self.bytes += bytes.len() as u64;
        Ok(Some(bytes))
    }

    pub(super) fn note(&self) -> String {
        if self.refused.is_empty() {
            return String::new();
        }
        format!("\nKelvin did not give these files to the agent's simulation: {}. Copy the model file into the project folder.", self.refused.join(", "))
    }
}

const LINK: &str = "a link";
const NOT_PLAIN: &str = "not a plain file";
const HARD_LINK: &str = "a hard link, or its links cannot be counted; put a separate copy in its place";

#[cfg(unix)]
mod open {
    use super::*;
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;

    pub(super) fn names_on_disk(file: &File) -> Option<u64> {
        file.metadata().ok().map(|about| about.nlink())
    }

    fn at(folder: libc::c_int, name: &[u8], flags: libc::c_int) -> Result<OwnedFd, std::io::Error> {
        let name = CString::new(name)?;
        let fd = unsafe { libc::openat(folder, name.as_ptr(), flags | libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC | libc::O_NOCTTY) };
        if fd < 0 { Err(std::io::Error::last_os_error()) } else { Ok(unsafe { OwnedFd::from_raw_fd(fd) }) }
    }

    pub(super) fn plain_file(root: &Path, names: &[String]) -> Result<Option<File>, &'static str> {
        let (last, folders) = names.split_last().ok_or(NOT_PLAIN)?;
        let mut folder = at(libc::AT_FDCWD, root.as_os_str().as_bytes(), libc::O_DIRECTORY).map_err(|_| "not readable")?;
        let refused = |folder: &OwnedFd, name: &str, error: std::io::Error| {
            let mut about: libc::stat = unsafe { std::mem::zeroed() };
            let name = CString::new(name).expect("the gate refuses a nul");
            let known = unsafe { libc::fstatat(folder.as_raw_fd(), name.as_ptr(), &raw mut about, libc::AT_SYMLINK_NOFOLLOW) } == 0;
            match (known, error.kind()) {
                (true, _) if about.st_mode & libc::S_IFMT == libc::S_IFLNK => Err(LINK),
                (_, std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => Ok(None),
                _ => Err("not readable"),
            }
        };
        for name in folders {
            folder = match at(folder.as_raw_fd(), name.as_bytes(), libc::O_DIRECTORY) {
                Ok(next) => next,
                Err(error) => return refused(&folder, name, error),
            };
        }
        let file = match at(folder.as_raw_fd(), last.as_bytes(), 0) {
            Ok(file) => File::from(file),
            Err(error) => return refused(&folder, last, error),
        };
        match file.metadata() {
            Ok(about) if about.is_file() => Ok(Some(file)),
            Ok(about) if about.is_dir() => Ok(None),
            _ => Err(NOT_PLAIN),
        }
    }
}

#[cfg(windows)]
mod open {
    use super::*;
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::AsRawHandle;

    use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, FILE_TYPE_DISK, GetFileInformationByHandle, GetFileType, GetFinalPathNameByHandleW};

    pub(super) fn names_on_disk(file: &File) -> Option<u64> {
        let mut about: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        let asked = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut about) };
        (asked != 0).then_some(u64::from(about.nNumberOfLinks))
    }

    fn final_path(file: &File) -> Option<PathBuf> {
        let mut text = vec![0u16; 32768];
        let length = unsafe { GetFinalPathNameByHandleW(file.as_raw_handle(), text.as_mut_ptr(), text.len() as u32, 0) } as usize;
        (length > 0 && length < text.len()).then(|| PathBuf::from(std::ffi::OsString::from_wide(&text[..length])))
    }

    pub(super) fn plain_file(root: &Path, names: &[String]) -> Result<Option<File>, &'static str> {
        let mut path = root.to_path_buf();
        for name in names {
            path.push(name);
            match std::fs::symlink_metadata(&path) {
                Ok(about) if about.file_type().is_symlink() => return Err(LINK),
                Ok(_) => {}
                Err(_) => return Ok(None),
            }
        }
        if path.is_dir() {
            return Ok(None);
        }
        opened(&path, root, names).map(Some)
    }

    pub(super) fn opened(path: &Path, root: &Path, names: &[String]) -> Result<File, &'static str> {
        let file = File::open(path).map_err(|_| "not readable")?;
        if unsafe { GetFileType(file.as_raw_handle()) } != FILE_TYPE_DISK {
            return Err(NOT_PLAIN);
        }
        let inside = final_path(&file).and_then(|real| below(&real, root));
        match inside.is_some_and(|real| real.len() == names.len() && real.iter().zip(names).all(|(a, b)| a.to_lowercase() == b.to_lowercase())) {
            true => Ok(file),
            false => Err(LINK),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folders(name: &str) -> (PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("kelvin-gate-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let home = base.join("home");
        let (project, outside) = (home.join("project"), home.join("outside"));
        std::fs::create_dir_all(project.join("models/.git")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.lib"), "secret").unwrap();
        std::fs::write(project.join("models/own.lib"), "own").unwrap();
        std::fs::write(project.join("models/.git/config"), "hidden").unwrap();
        (project, outside)
    }

    #[cfg(unix)]
    fn link(to: &Path, at: &Path) {
        std::os::unix::fs::symlink(to, at).unwrap();
    }

    #[cfg(windows)]
    fn link(to: &Path, at: &Path) {
        assert!(std::process::Command::new("cmd.exe").args(["/c", "mklink", "/J"]).arg(at).arg(to).output().unwrap().status.success());
    }

    #[test]
    fn contract_the_gate_gives_plain_files_of_the_project_and_nothing_else() {
        let (project, outside) = folders("plain");
        link(&outside, &project.join("linked"));
        let mut gate = Gate::new(std::slice::from_ref(&project), &[]);
        assert_eq!(gate.read(&project.join("models/own.lib")), Ok(Some(b"own".to_vec())));
        assert_eq!(gate.read(&project.join("models/../models/own.lib")), Ok(Some(b"own".to_vec())));
        assert_eq!(gate.read(&project.join("models/none.lib")), Ok(None));
        for asked in [
            outside.join("secret.lib"),
            project.join("../outside/secret.lib"),
            project.join("linked/secret.lib"),
            project.join("models/.git/config"),
            PathBuf::from("models/own.lib"),
        ] {
            assert!(gate.read(&asked).is_err(), "{}", asked.display());
        }

        let (one, two) = (project.join("one.lib"), project.join("two.lib"));
        std::fs::write(&one, "same").unwrap();
        std::fs::write(outside.join("same.lib"), "same").unwrap();
        std::fs::hard_link(outside.join("same.lib"), &two).unwrap();
        assert_eq!(gate.read(&one), Ok(Some(b"same".to_vec())));
        assert_eq!(gate.answer(two.to_str().unwrap().as_bytes()), None);
        assert!(gate.note().contains("two.lib (a hard link") && gate.note().contains("put a separate copy in its place"), "{}", gate.note());

        let home = project.parent().unwrap().to_path_buf();
        for wide in [home.clone(), home.parent().unwrap().to_path_buf(), PathBuf::from(if cfg!(windows) { "C:\\" } else { "/" })] {
            assert!(Gate::new(std::slice::from_ref(&wide), std::slice::from_ref(&home)).read(&outside.join("secret.lib")).is_err(), "{}", wide.display());
        }
        assert!(Gate::new(std::slice::from_ref(&project), &[home]).read(&project.join("models/own.lib")).is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn contract_the_gate_refuses_streams_devices_short_names_and_a_folder_that_became_a_link() {
        let (project, outside) = folders("aliases");
        let own = project.join("models/own.lib");
        std::fs::write(format!("{}:hidden", own.display()), "stream").unwrap();
        std::fs::write(project.join("a long model name.lib"), "long").unwrap();
        let mut gate = Gate::new(std::slice::from_ref(&project), &[]);
        for asked in ["models/own.lib:hidden", "models/own.lib::$DATA", "models/own.lib.", "models/own.lib ", "models::$INDEX_ALLOCATION/own.lib"] {
            assert!(gate.read(&project.join(asked)).is_err(), "{asked}");
        }
        for device in ["NUL", "CON", "COM1", "NUL.lib", "CONIN$"] {
            assert!(!matches!(gate.read(&project.join(device)), Ok(Some(_))), "{device}");
        }
        for device in [r"\\.\NUL", r"\\.\pipe\kelvin", r"\\?\GLOBALROOT\Device\Null", r"\\localhost\C$\Windows\win.ini"] {
            assert!(gate.read(Path::new(device)).is_err(), "{device}");
        }
        assert!(project.join("ALONGM~1.LIB").is_file(), "this disk makes short names");
        assert_eq!(gate.read(&project.join("ALONGM~1.LIB")), Err(LINK));

        std::fs::write(outside.join("own.lib"), "secret").unwrap();
        let root = project.canonicalize().unwrap();
        let (path, names) = (root.join("models/own.lib"), ["models", "own.lib"].map(str::to_owned));
        assert!(open::opened(&path, &root, &names).is_ok());
        std::fs::rename(project.join("models"), project.join("checked")).unwrap();
        link(&outside, &project.join("models"));
        assert_eq!(std::fs::read(&path).unwrap(), b"secret");
        assert_eq!(open::opened(&path, &root, &names).err(), Some(LINK));
    }

    #[cfg(unix)]
    #[test]
    fn contract_the_gate_does_not_follow_a_file_link_or_wait_on_a_pipe() {
        let (project, outside) = folders("odd");
        link(&outside.join("secret.lib"), &project.join("link.lib"));
        let pipe = std::ffi::CString::new(project.join("pipe.lib").to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
        let mut gate = Gate::new(std::slice::from_ref(&project), &[]);
        assert_eq!(gate.read(&project.join("link.lib")), Err(LINK));
        assert_eq!(gate.read(&project.join("pipe.lib")), Err(NOT_PLAIN));
    }

    #[test]
    fn contract_the_gate_stops_at_its_byte_and_question_limits() {
        let (project, _) = folders("limits");
        for (name, size) in [("huge.lib", FILE_LIMIT + 1), ("full.lib", FILE_LIMIT)] {
            std::fs::File::create(project.join(name)).unwrap().set_len(size).unwrap();
        }
        let mut gate = Gate::new(std::slice::from_ref(&project), &[]);
        assert_eq!(gate.read(&project.join("huge.lib")), Err("too large"));
        for _ in 0..TOTAL_LIMIT / FILE_LIMIT {
            assert!(gate.read(&project.join("full.lib")).is_ok());
        }
        assert_eq!(gate.read(&project.join("models/own.lib")), Err("too large"));

        let mut gate = Gate::new(std::slice::from_ref(&project), &[]);
        let asked = project.join("models/own.lib").display().to_string();
        for _ in 0..MOST_ASKED {
            assert!(gate.answer(asked.as_bytes()).is_some());
        }
        assert!(gate.answer(asked.as_bytes()).is_none());
    }
}
