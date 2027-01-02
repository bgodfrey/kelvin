use std::path::Path;
use std::{env, fs};

use super::io;

const DESKTOP: &str = include_str!("../../../assets/linux/dev.kelvin.Kelvin.desktop");
const METAINFO: &str = include_str!("../../../assets/linux/dev.kelvin.Kelvin.appdata.xml");
const MIME: &str = include_str!("../../../assets/linux/dev.kelvin.Kelvin.mime.xml");
const ICON: &str = include_str!("../../../assets/icon.svg");

fn swapped(text: &str, from: &str, to: &str) -> Result<String, String> {
    if text.matches(from).count() != 1 {
        return Err(format!("expected one {from:?} in the desktop files"));
    }
    Ok(text.replace(from, to))
}

fn releases() -> Result<String, String> {
    let seconds = env::var("SOURCE_DATE_EPOCH").map_err(|_| "SOURCE_DATE_EPOCH must say when this version was committed")?;
    let seconds: u64 = seconds.parse().map_err(|_| format!("SOURCE_DATE_EPOCH is {seconds:?}, not seconds"))?;
    Ok(format!("  <releases>\n    <release version=\"{}\" timestamp=\"{seconds}\"/>\n  </releases>\n</component>", env!("CARGO_PKG_VERSION")))
}

pub(super) fn write(folder: &Path) -> Result<(), String> {
    let files = [
        ("applications/dev.kelvin.Kelvin.desktop", swapped(DESKTOP, "Exec=AppRun ", "Exec=kelvin-app ")?),
        ("metainfo/dev.kelvin.Kelvin.metainfo.xml", swapped(METAINFO, "</component>", &releases()?)?),
        ("mime/packages/dev.kelvin.Kelvin.xml", MIME.to_owned()),
        ("icons/hicolor/scalable/apps/dev.kelvin.Kelvin.svg", ICON.to_owned()),
    ];
    for (name, text) in files {
        let path = folder.join("share").join(name);
        fs::create_dir_all(path.parent().ok_or("no folder")?).map_err(io(name))?;
        fs::write(&path, text).map_err(io(name))?;
    }
    println!("flatpak files in {}", folder.display());
    Ok(())
}
