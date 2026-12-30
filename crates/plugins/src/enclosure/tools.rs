use super::{Error, RELEASE};
use kelvin_engine::{offline, project::backup::sha256_hex};
use std::{
    env::{self, consts::OS},
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
};

pub(super) use crate::python::bundle::PYTHON;
use crate::python::bundle::{self, LOCK, cache};

const INSTALL: &str = include_str!("../../../../tools/case/install.py");

static INSTALLING: Mutex<()> = Mutex::new(());

fn folder() -> String {
    format!("case-{}", &sha256_hex(LOCK.as_bytes())[..8])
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
    fs::File::create_new(path)?.write_all(&bundle::download(url, digest, None)?)?;
    Ok(())
}

fn run(stage: &Path, mut cmd: Command) -> Result<(), Error> {
    bundle::isolated(stage, &mut cmd);
    cmd.stdout(Stdio::null()).stderr(Stdio::null()).env("CAD_NO_UPDATE", "1").env("DO_NOT_TRACK", "1");
    if !cmd.status()?.success() {
        return Err(Error::Tool(
            "Case tool setup failed. Check disk space and system libraries.",
        ));
    }
    Ok(())
}

fn prepare(stage: &Path) -> Result<(), Error> {
    let lock: bundle::Lock = serde_json::from_str(LOCK).expect("the tool lock is valid");
    let python = &lock[OS];
    let wheels = bundle::wheels(&lock);
    download(&stage.join("python.tar.gz"), &python[0], &python[1])?;
    run(stage, bundle::unpack_python())?;
    download(
        &stage.join("cad.zip"),
        "https://codeload.github.com/earthtojake/text-to-cad/zip/505e299a1bfe506a31c20a655f677c1bed951533",
        "a2ca2ec17429bbf7faef1fa6222d66ae4c9996b343acc126dd8f78a10e44dd1a",
    )?;
    let root = stage.join("python");
    let mut setup = bundle::command(root.join(PYTHON));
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

pub fn install_tools() -> Result<(), Error> {
    let _one_at_a_time = INSTALLING.lock();
    if tools_ready() {
        return Ok(());
    }
    if cfg!(test) || offline::network_is_forbidden() {
        offline::record_refusal("case tool installation");
        return Err(Error::Tool(offline::REFUSAL));
    }
    if !bundle::SUPPORTED {
        return Err(Error::Tool(
            "This platform needs a bundled copy of the case tools.",
        ));
    }
    if !bundle::compatible((2, 28)) {
        return Err(Error::Tool("Installing case tools requires macOS 12 or later, or Linux with glibc 2.28 or later."));
    }
    let parent = cache().ok_or(Error::Tool("Cannot locate the user cache."))?;
    let dest = parent.join(folder());
    if dest.symlink_metadata().is_ok() {
        return Err(Error::Tool(
            "An incomplete case bundle exists. Move it aside before installing.",
        ));
    }
    let stage = bundle::staging(&parent, "case")?;
    let result = prepare(&stage).and_then(|()| {
        match fs::rename(stage.join("python"), dest) {
            Err(error) if !tools_ready() => Err(error.into()),
            _ => Ok(()),
        }
    });
    fs::remove_dir_all(stage)?;
    result
}
