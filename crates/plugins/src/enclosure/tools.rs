use super::{Error, RELEASE};
use kelvin_engine::{http_lib::transport, offline, project::backup::sha256_hex};
use std::{
    collections::BTreeMap,
    env::{self, consts::OS},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
};

pub(super) const PYTHON: &str = if cfg!(windows) {
    "python.exe"
} else {
    "bin/python3"
};
const LOCK: &str = include_str!("../../../../tools/case/lock.json");
const INSTALL: &str = include_str!("../../../../tools/case/install.py");

static INSTALLING: Mutex<()> = Mutex::new(());

fn folder() -> String {
    format!("case-{}", &sha256_hex(LOCK.as_bytes())[..8])
}

fn cache() -> Option<PathBuf> {
    let (key, suffix) = match OS {
        "windows" => ("LOCALAPPDATA", "Kelvin/Cache"),
        "macos" => ("HOME", "Library/Caches/Kelvin"),
        _ => ("HOME", ".cache/kelvin"),
    };
    let home = PathBuf::from(env::var_os(key)?);
    home.is_absolute().then(|| home.join(suffix).join("tools"))
}

fn complete(root: &Path) -> bool {
    [
        PYTHON,
        "packages/cad/__init__.py",
        "packages/build123d/__init__.py",
    ]
    .iter()
    .all(|file| root.join(file).is_file())
}

pub(super) fn locate() -> Option<PathBuf> {
    if let Some(exe) = env::current_exe().ok()
        && let Some(parent) = exe.parent()
    {
        let bundle = parent.join("tools").join(RELEASE);
        if complete(&bundle) {
            return Some(bundle);
        }
    }
    let root = cache()?.join(folder());
    let ready = root.join("ready");
    (ready.is_file()
        && fs::read_to_string(ready).ok()? == sha256_hex(LOCK.as_bytes())
        && complete(&root))
    .then_some(root)
}

pub fn tools_ready() -> bool {
    locate().is_some()
}

fn download(path: &Path, url: &str, digest: &str) -> Result<(), Error> {
    let (status, bytes) =
        transport::get_bytes_with_progress(url, &[], 256 << 20, None, &mut |_, _| {})
            .map_err(|e| io::Error::other(e.message().to_owned()))?;
    if status != 200 {
        return Err(Error::Tool(
            "Could not download the case tools. Try again later.",
        ));
    }
    if sha256_hex(&bytes) != digest {
        return Err(Error::Tool("Case tool download failed its SHA-256 check."));
    }
    fs::File::create_new(path)?.write_all(&bytes)?;
    Ok(())
}

fn run(stage: &Path, mut cmd: Command) -> Result<(), Error> {
    cmd.current_dir(stage).env_clear().stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    for name in ["HOME", "USERPROFILE", "LOCALAPPDATA", "APPDATA", "TMPDIR", "TEMP", "TMP"] {
        cmd.env(name, stage);
    }
    cmd
        .env("CAD_NO_UPDATE", "1")
        .env("DO_NOT_TRACK", "1");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.env("SystemRoot", r"C:\Windows").creation_flags(0x0800_0000);
    }
    if !cmd.status()?.success() {
        return Err(Error::Tool(
            "Case tool setup failed. Check disk space and system libraries.",
        ));
    }
    Ok(())
}

fn prepare(stage: &Path) -> Result<(), Error> {
    let lock: BTreeMap<String, Vec<String>> = serde_json::from_str(LOCK).expect("the tool lock is valid");
    let python = &lock[OS];
    let wheels: Vec<(&str, &String, &String)> = lock.iter().filter(|(_, spec)| spec[1..].iter().any(|target| target == OS))
        .map(|(url, spec)| (url.rsplit('/').next().expect("locked wheel filename"), url, &spec[0])).collect();
    download(&stage.join("python.tar.gz"), &python[0], &python[1])?;
    let mut tar = Command::new(if cfg!(windows) {
        r"C:\Windows\System32\tar.exe"
    } else {
        "/usr/bin/tar"
    });
    tar.args(["-xzf", "python.tar.gz"]);
    run(stage, tar)?;
    download(
        &stage.join("cad.zip"),
        "https://codeload.github.com/earthtojake/text-to-cad/zip/505e299a1bfe506a31c20a655f677c1bed951533",
        "a2ca2ec17429bbf7faef1fa6222d66ae4c9996b343acc126dd8f78a10e44dd1a",
    )?;
    let root = stage.join("python");
    let mut setup = Command::new(root.join(PYTHON));
    setup.args(["-I", "-S", "-B", "-c", INSTALL, RELEASE]);
    let waiting = Mutex::new(wheels.iter());
    std::thread::scope(|scope| {
        let hands: Vec<_> = (0..6).map(|_| scope.spawn(|| {
            loop {
                let next = waiting.lock().expect("no download panics").next();
                let Some((name, url, digest)) = next else { return Ok::<(), Error>(()) };
                download(&stage.join(name), url, digest)?;
            }
        })).collect();
        hands.into_iter().try_for_each(|hand| hand.join().expect("no download panics"))
    })?;
    setup.args(wheels.iter().map(|(name, ..)| name));
    run(stage, setup)?;
    if !complete(&root) {
        return Err(Error::Tool(
            "Case tool setup did not produce a complete bundle.",
        ));
    }
    fs::File::create_new(root.join("ready"))?.write_all(sha256_hex(LOCK.as_bytes()).as_bytes())?;
    Ok(())
}

fn compatible() -> bool {
    let (command, arg, minimum) = match OS {
        "linux" => ("/usr/bin/getconf", "GNU_LIBC_VERSION", (2, 28)),
        "macos" => ("/usr/bin/sw_vers", "-productVersion", (12, 0)),
        _ => return true,
    };
    let Ok(output) = Command::new(command).arg(arg).env_clear().output() else { return false };
    let text = String::from_utf8_lossy(&output.stdout);
    let Some(version) = text.split_whitespace().last() else { return false };
    let mut values = version.split('.').map(str::parse::<u32>);
    matches!((values.next(), values.next()), (Some(Ok(major)), Some(Ok(minor))) if output.status.success() && (major, minor) >= minimum)
}

pub fn install_tools() -> Result<(), Error> {
    let _one_at_a_time = INSTALLING.lock();
    if tools_ready() {
        return Ok(());
    }
    if cfg!(test) || offline::network_is_forbidden() {
        offline::record_refusal("case tool installation");
        return Err(Error::Tool(offline::REFUSAL));
    }
    if !cfg!(any(
        all(
            target_os = "linux",
            target_arch = "x86_64",
            target_env = "gnu"
        ),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "windows", target_arch = "x86_64")
    )) {
        return Err(Error::Tool(
            "This platform needs a bundled copy of the case tools.",
        ));
    }
    if !compatible() {
        return Err(Error::Tool("Installing case tools requires macOS 12 or later, or Linux with glibc 2.28 or later."));
    }
    let parent = cache().ok_or(Error::Tool("Cannot locate the user cache."))?;
    let dest = parent.join(folder());
    if dest.symlink_metadata().is_ok() {
        return Err(Error::Tool(
            "An incomplete case bundle exists. Move it aside before installing.",
        ));
    }
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(&parent)?;
    let stage = loop {
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let path = parent.join(format!(".case-{}-{id}", std::process::id()));
        match builder.recursive(false).create(&path) {
            Ok(()) => break path,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    };
    let result = prepare(&stage).and_then(|()| {
        match fs::rename(stage.join("python"), dest) {
            Err(error) if !tools_ready() => Err(error.into()),
            _ => Ok(()),
        }
    });
    fs::remove_dir_all(stage)?;
    result
}
