use std::{
    env::consts::OS, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use kelvin_engine::{atomic_file, offline, project::backup::sha256_hex};

use super::bundle::{self, PYTHON};

const WHEELS: &str = include_str!("wheels.json");
const IMPORTS: &str = "import sys, wx, wx.adv, wx.grid, numpy, kipy, pynng\nsys.path.insert(0, sys.argv[1])\nimport pcbnew._runner";

pub fn can_install_plugin_python() -> bool {
    bundle::SUPPORTED && !cfg!(target_os = "macos") && bundle::compatible((2, 39))
}

fn active(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "Setup cancelled."));
    }
    Ok(())
}

fn archive(stage: &Path, name: &str, url: &str, digest: &str, cancel: &AtomicBool) -> io::Result<()> {
    active(cancel)?;
    let cache = stage.parent().expect("staged in the tool cache").join("downloads");
    let file = cache.join(digest);
    let bytes = match fs::read(&file) {
        Ok(bytes) if sha256_hex(&bytes) == digest => bytes,
        _ if cfg!(test) || offline::network_is_forbidden() => {
            return Err(io::Error::other(format!("Connect to the internet to get a verified copy of {name}.")));
        }
        _ => {
            let bytes = bundle::download(url, digest, Some(cancel))?;
            fs::create_dir_all(&cache)?;
            atomic_file::write(&file, &bytes)?;
            bytes
        }
    };
    active(cancel)?;
    fs::File::create_new(stage.join(name))?.write_all(&bytes)
}

fn run(stage: &Path, mut command: Command, cancel: &AtomicBool) -> io::Result<()> {
    active(cancel)?;
    bundle::isolated(stage, &mut command);
    let log = stage.join("setup.log");
    let output = fs::File::create(&log)?;
    command.stdout(output.try_clone()?).stderr(output);
    let mut child = command.spawn()?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            if status.success() { return active(cancel); }
            let details = fs::read_to_string(log)?;
            return Err(io::Error::other(if details.trim().is_empty() {
                format!("{} failed ({status}).", command.get_program().to_string_lossy())
            } else {
                details
            }));
        }
        if cancel.load(Ordering::Relaxed) || start.elapsed() > Duration::from_secs(300) {
            let killed = child.kill();
            child.wait()?;
            killed?;
            active(cancel)?;
            return Err(io::Error::new(io::ErrorKind::TimedOut, "Python setup took longer than five minutes."));
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

fn verify(stage: &Path, python: &Path, cancel: &AtomicBool) -> io::Result<()> {
    let mut check = bundle::command(python);
    let package = super::package_folder().ok_or_else(|| io::Error::other("Reinstall Kelvin to restore its pcbnew package."))?;
    check.args(["-I", "-B", "-c", IMPORTS]).arg(package);
    run(stage, check, cancel)
}

fn prepare(stage: &Path, cancel: &AtomicBool, report: impl Fn(&'static str)) -> io::Result<PathBuf> {
    let mut lock: bundle::Lock = serde_json::from_str(bundle::LOCK)?;
    let python = lock.remove(OS).expect("a Python release for each supported platform");
    lock.retain(|url, _| url.contains("/numpy-"));
    lock.extend(serde_json::from_str::<bundle::Lock>(WHEELS)?);
    let wheels = bundle::wheels(&lock);
    let mut versions = python[1].clone();
    for (_, _, digest) in &wheels { versions.push_str(digest); }
    let key = sha256_hex(versions.as_bytes());
    let parent = stage.parent().expect("staged in the tool cache");
    let mut dest = parent.join(format!("plugin-python-{}", &key[..12]));
    if dest.try_exists()? {
        report("Checking Python…");
        if fs::read_to_string(dest.join("ready")).is_ok_and(|contents| contents == key)
            && verify(stage, &dest.join(PYTHON), cancel).is_ok() {
            return Ok(dest.join(PYTHON));
        }
        dest = stage.with_extension("repaired");
    }
    report("Getting Python…");
    archive(stage, "python.tar.gz", &python[0], &python[1], cancel)?;
    report("Getting plugin packages…");
    let mut pip = bundle::command(stage.join("python").join(PYTHON));
    pip.env("PIP_CONFIG_FILE", if cfg!(windows) { "nul" } else { "/dev/null" })
        .args(["-I", "-B", "-m", "pip", "--disable-pip-version-check", "install", "--no-index",
            "--isolated", "--no-cache-dir", "--no-warn-script-location", "--no-compile", "--no-deps", "--only-binary=:all:"]);
    for (name, url, digest) in wheels {
        archive(stage, name, url, digest, cancel)?;
        pip.arg(name);
    }
    report("Unpacking Python…");
    run(stage, bundle::unpack_python(), cancel)?;
    report("Installing packages…");
    run(stage, pip, cancel)?;
    report("Checking Python…");
    let root = stage.join("python");
    verify(stage, &root.join(PYTHON), cancel)?;
    fs::File::create_new(root.join("ready"))?.write_all(key.as_bytes())?;
    active(cancel)?;
    fs::rename(root, &dest)?;
    Ok(dest.join(PYTHON))
}

pub fn install_plugin_python(cancel: &AtomicBool, report: impl Fn(&'static str)) -> io::Result<PathBuf> {
    if !can_install_plugin_python() {
        return Err(io::Error::other("Choose a Python 3 interpreter in Preferences, Plugins."));
    }
    let parent = bundle::cache().ok_or_else(|| io::Error::other("Cannot locate the user cache."))?;
    let stage = bundle::staging(&parent, "plugin")?;
    let result = prepare(&stage, cancel, report);
    fs::remove_dir_all(stage)?;
    result
}
