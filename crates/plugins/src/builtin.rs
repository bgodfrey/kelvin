use std::path::PathBuf;

use crate::manifest::{FILE_NAME, Manifest};
use crate::registry::{Plugin, Scope, Stamp};

type Files = &'static [(&'static str, &'static str)];

macro_rules! files {
    ($id:literal: $($file:literal),+) => {
        &[$(($file, include_str!(concat!("../builtin/", $id, "/", $file)))),+]
    };
}

const PLUGINS: &[(&str, Files)] = &[
    ("via-stitch", files!("via-stitch": "kelvin-plugin.toml", "index.js", "preview.js")),
    ("trace-shape", files!("trace-shape": "kelvin-plugin.toml", "index.js", "preview.js")),
    ("fab-bundle", files!("fab-bundle": "kelvin-plugin.toml", "index.js")),
    ("ibom", files!("ibom": "kelvin-plugin.toml", "index.js")),
    ("blender", files!("blender": "kelvin-plugin.toml", "index.js")),
    ("part-import", files!("part-import": "kelvin-plugin.toml", "index.js")),
    ("panelizer", files!("panelizer": "kelvin-plugin.toml", "index.js", "preview.js")),
];

fn load(id: &str, files: Files) -> Plugin {
    let file = |name: &str| files.iter().find(|(own, _)| *own == name).map_or_else(|| panic!("built-in plugin {id} has no {name}"), |(_, text)| text.to_string());
    let manifest = Manifest::parse(&file(FILE_NAME)).unwrap_or_else(|failure| panic!("built-in plugin {id}: {failure}"));
    let source = file(&manifest.entry);
    let preview = manifest.preview.as_deref().map(file);
    Plugin { manifest, dir: PathBuf::from(format!("built-in/{id}")), scope: Scope::BuiltIn, source, preview, stamp: Stamp::default() }
}

pub fn all() -> Vec<Plugin> {
    PLUGINS.iter().map(|&(id, files)| load(id, files)).collect()
}
