use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use super::{copy_tree_without, io};

struct Download {
    name: &'static str,
    url: &'static str,
    sha256: &'static str,
}

const TOOL: Download = Download {
    name: "appimagetool-1.9.1",
    url: "https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage",
    sha256: "ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0",
};

const RUNTIME: Download = Download {
    name: "type2-runtime-20251108",
    url: "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64",
    sha256: "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d",
};

const PACKAGE_ONLY: [&str; 3] = ["VERSION", kelvin_engine::update::PACKAGE_MARKER, kelvin_engine::update::PACKAGE_INVENTORY];

const FILES: [(&str, &[u8]); 7] = [
    ("dev.kelvin.Kelvin.desktop", include_bytes!("../../../assets/linux/dev.kelvin.Kelvin.desktop")),
    ("usr/share/applications/dev.kelvin.Kelvin.desktop", include_bytes!("../../../assets/linux/dev.kelvin.Kelvin.desktop")),
    ("usr/share/metainfo/dev.kelvin.Kelvin.appdata.xml", include_bytes!("../../../assets/linux/dev.kelvin.Kelvin.appdata.xml")),
    ("usr/share/mime/packages/dev.kelvin.Kelvin.xml", include_bytes!("../../../assets/linux/dev.kelvin.Kelvin.mime.xml")),
    ("dev.kelvin.Kelvin.svg", include_bytes!("../../../assets/icon.svg")),
    ("usr/share/icons/hicolor/scalable/apps/dev.kelvin.Kelvin.svg", include_bytes!("../../../assets/icon.svg")),
    ("AppRun", include_bytes!("../../../assets/linux/AppRun")),
];

fn download(wanted: &Download, folder: &Path) -> Result<PathBuf, String> {
    let file = folder.join(wanted.name);
    let matches = |path: &Path| fs::read(path).is_ok_and(|bytes| kelvin_engine::project::backup::sha256_hex(&bytes) == wanted.sha256);
    if !matches(&file) {
        fs::create_dir_all(folder).map_err(io("create the tool folder"))?;
        let part = file.with_extension("part");
        let fetched = Command::new("curl").args(["-fsSL", "--proto", "=https", "--max-time", "300", "-o"]).arg(&part).arg(wanted.url).status().map_err(io("start curl"))?;
        if !fetched.success() {
            return Err(format!("could not download {}", wanted.url));
        }
        if !matches(&part) {
            return Err(format!("{} does not have the pinned SHA-256 {}", wanted.url, wanted.sha256));
        }
        fs::rename(&part, &file).map_err(io("keep the download"))?;
    }
    fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).map_err(io("make the download executable"))?;
    Ok(file)
}

pub(super) fn write(unit: &Path, beside: &Path) -> Result<(), String> {
    let tools = env::current_exe().map_err(io("current exe"))?.parent().ok_or("the program has no folder")?.join("appimage-tools");
    let (tool, runtime) = (download(&TOOL, &tools)?, download(&RUNTIME, &tools)?);
    let appdir = beside.join("Kelvin.AppDir");
    match fs::remove_dir_all(&appdir) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(format!("remove the old AppDir: {error}")),
        _ => {}
    }
    copy_tree_without(unit, &appdir, |name| PACKAGE_ONLY.iter().any(|only| name == *only)).map_err(io("fill the AppDir"))?;
    for (name, bytes) in FILES {
        let path = appdir.join(name);
        fs::create_dir_all(path.parent().ok_or("no folder")?).map_err(io(name))?;
        fs::write(&path, bytes).map_err(io(name))?;
    }
    fs::set_permissions(appdir.join("AppRun"), fs::Permissions::from_mode(0o755)).map_err(io("make AppRun executable"))?;
    let image = beside.join("Kelvin-linux-x86_64.AppImage");
    let built = Command::new(tool).env("APPIMAGE_EXTRACT_AND_RUN", "1").env("ARCH", "x86_64").arg("--runtime-file").arg(runtime).arg(&appdir).arg(&image).status().map_err(io("start appimagetool"))?;
    if !built.success() {
        return Err(format!("appimagetool exited with {built}"));
    }
    fs::remove_dir_all(&appdir).map_err(io("remove the AppDir"))?;
    println!("AppImage {}", image.display());
    Ok(())
}
