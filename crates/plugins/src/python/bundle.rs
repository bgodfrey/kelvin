use std::{
    collections::BTreeMap, env::{self, consts::OS}, fs, io,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
};

use kelvin_engine::{http_lib::transport, project::backup::sha256_hex};

pub(crate) const PYTHON: &str = if cfg!(windows) {
    "python.exe"
} else {
    "bin/python3"
};
pub(crate) const LOCK: &str = include_str!("../../../../tools/case/lock.json");

pub(crate) type Lock = BTreeMap<String, Vec<String>>;

pub(crate) fn wheels(lock: &Lock) -> Vec<(&str, &str, &str)> {
    lock.iter().filter(|(_, spec)| spec[1..].iter().any(|target| target == OS))
        .map(|(url, spec)| (url.rsplit('/').next().expect("locked wheel filename"), url.as_str(), spec[0].as_str())).collect()
}

pub(crate) fn cache() -> Option<PathBuf> {
    let (key, suffix) = match OS {
        "windows" => ("LOCALAPPDATA", "Kelvin/Cache"),
        "macos" => ("HOME", "Library/Caches/Kelvin"),
        _ => ("HOME", ".cache/kelvin"),
    };
    let home = PathBuf::from(env::var_os(key)?);
    home.is_absolute().then(|| home.join(suffix).join("tools"))
}

pub(crate) fn staging(parent: &Path, name: &str) -> io::Result<PathBuf> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(parent)?;
    loop {
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let path = parent.join(format!(".{name}-{}-{id}", std::process::id()));
        match builder.recursive(false).create(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
}

pub(crate) fn download(url: &str, digest: &str, cancel: Option<&AtomicBool>) -> io::Result<Vec<u8>> {
    let (status, bytes) = transport::get_bytes_with_progress(url, &[], 256 << 20, cancel, &mut |_, _| {})
        .map_err(|err| io::Error::other(err.message().to_owned()))?;
    if status != 200 {
        return Err(io::Error::other(format!("Download failed (HTTP {status}). Try again later.")));
    }
    if sha256_hex(&bytes) != digest {
        return Err(io::Error::other("The download failed its SHA-256 check."));
    }
    Ok(bytes)
}

pub(crate) fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    kelvin_engine::command_line::without_a_window(&mut command);
    command
}

pub(crate) fn unpack_python() -> Command {
    let mut tar = command(if cfg!(windows) { r"C:\Windows\System32\tar.exe" } else { "/usr/bin/tar" });
    tar.args(["-xzf", "python.tar.gz"]);
    tar
}

pub(crate) fn isolated(stage: &Path, cmd: &mut Command) {
    cmd.current_dir(stage).env_clear().stdin(std::process::Stdio::null());
    for name in ["HOME", "USERPROFILE", "LOCALAPPDATA", "APPDATA", "TMPDIR", "TEMP", "TMP"] {
        cmd.env(name, stage);
    }
    #[cfg(windows)]
    cmd.env("SystemRoot", r"C:\Windows").env("PATH", r"C:\Windows\System32");
    #[cfg(unix)]
    cmd.env("PATH", "/usr/bin:/bin");
}

pub(crate) const SUPPORTED: bool = cfg!(any(
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64"),
));

pub(crate) fn compatible(glibc: (u32, u32)) -> bool {
    let (program, arg, minimum) = match OS {
        "linux" if Path::new("/usr/bin/getconf").is_file() => ("/usr/bin/getconf", "GNU_LIBC_VERSION", glibc),
        "linux" => ("/lib64/ld-linux-x86-64.so.2", "--version", glibc),
        "macos" => ("/usr/bin/sw_vers", "-productVersion", (12, 0)),
        _ => return true,
    };
    let Ok(output) = command(program).arg(arg).env_clear().output() else { return false };
    let text = String::from_utf8_lossy(&output.stdout);
    let Some(version) = text.lines().next().and_then(|line| line.split_whitespace().last()) else { return false };
    let mut values = version.trim_end_matches('.').split('.').map(str::parse::<u32>);
    matches!((values.next(), values.next()), (Some(Ok(major)), Some(Ok(minor))) if output.status.success() && (major, minor) >= minimum)
}
