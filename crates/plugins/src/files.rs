use std::path::{Path, PathBuf};

use kelvin_engine::project::lockfile::LOCK_FILE_EXTENSION;
use kelvin_engine::core::Engine;
use kelvin_engine::parts::{LibraryText, footprint_text, symbols_text};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::Failure;
use crate::outputs::{self, Outputs, Reach};

const WRITE: &str = "kelvin.write";
const READ: &str = "kelvin.read";
const WRITES: [&str; 8] = ["csv", "tsv", "txt", "json", "md", "html", "xml", "yaml"];
const INSTRUCTIONS: [&str; 4] = ["agents.md", "claude.md", "gemini.md", "package.json"];
const READ_BYTES: u64 = 4 << 20;
const LISTED: usize = 200;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WriteArgs {
    path: String,
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PathOf {
    #[serde(default)]
    path: Option<String>,
}

fn hidden(relative: &Path) -> bool {
    relative.components().any(|part| part.as_os_str().to_string_lossy().starts_with('.') && part.as_os_str() != ".")
}

fn relative(engine: &Engine, op: &str, named: &str) -> Result<String, Failure> {
    let relative = crate::outside::in_project(engine, op, named)?;
    match hidden(Path::new(&relative)) {
        true => Err(Failure::new("hidden file", op, format!("{named:?} is a hidden file or folder"), "name a plain file in the project folder")),
        false => Ok(relative),
    }
}

fn library_text(engine: &Engine, relative: &str, extension: &str, text: &str) -> Result<LibraryText, Failure> {
    let path = Path::new(relative);
    let failed = |cause: String| Failure::new("not a valid library file", WRITE, cause, "correct the text and send it again; nothing was written");
    if extension == "kicad_sym" {
        return symbols_text(text).map_err(|error| failed(error.to_string()));
    }
    if path.parent().and_then(Path::extension).is_none_or(|folder| folder != "pretty") {
        return Err(failed(format!("{relative:?} is not in a .pretty folder")));
    }
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    footprint_text(engine.design(), &name, text).map_err(|error| failed(error.to_string()))
}

fn task_path(engine: &Engine, op: &str, folder: &str, name: &str) -> Result<PathBuf, Failure> {
    let refused = || Failure::new("outside job folder", op, name, format!("choose a file under {folder}/"));
    let relative = Path::new(name);
    let rest = relative.strip_prefix(folder).map_err(|_| refused())?;
    if rest.as_os_str().is_empty() || hidden(rest) || name.contains([':', '\\']) {
        return Err(refused());
    }
    let mut path = outputs::project_dir(engine, op)?;
    for part in relative.components() {
        let std::path::Component::Normal(name) = part else { return Err(refused()) };
        path.push(name);
        match path.symlink_metadata() {
            Ok(meta) if meta.is_symlink() => return Err(refused()),
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(refused()),
            _ => {}
        }
    }
    Ok(path)
}

pub(crate) fn task_write(engine: &Engine, reach: &Reach, out: &mut Outputs, folder: &str, args: WriteArgs) -> Result<Value, Failure> {
    let path = task_path(engine, WRITE, folder, &args.path)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    if INSTRUCTIONS.contains(&name.as_str()) {
        return Err(Failure::new("unsupported job file", WRITE, &args.path, "choose a data file"));
    }
    let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or_default();
    let source = match folder {
        "firmware" => matches!(extension, "c" | "cpp" | "h" | "hpp" | "ino" | "rs" | "toml" | "py" | "ini"),
        "case" => matches!(extension, "scad" | "step" | "stl" | "svg" | "dxf"),
        _ => false,
    };
    if !source && !WRITES.contains(&extension) {
        return Err(Failure::new("unsupported job file", WRITE, &args.path, format!("name a .{} file", WRITES.join(", ."))));
    }
    outputs::replaceable(engine, WRITE, &path, extension)?;
    if !reach.dry {
        out.write(WRITE, &path, args.text.as_bytes())?;
    }
    Ok(json!({"file": args.path, "written": !reach.dry, "lines": args.text.lines().count()}))
}

pub(crate) fn write(engine: &Engine, reach: &Reach, out: &mut Outputs, args: WriteArgs) -> Result<Value, Failure> {
    let relative = relative(engine, WRITE, &args.path)?;
    let name = Path::new(&relative).file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension).to_owned();
    let library = match extension.as_str() {
        "kicad_mod" | "kicad_sym" => Some(library_text(engine, &relative, &extension, &args.text)?),
        _ => None,
    };
    if library.is_none() && !WRITES.contains(&extension.as_str()) || INSTRUCTIONS.contains(&name.as_str()) {
        return Err(Failure::new("not a data file", WRITE, format!("{:?} is not a file this writes", args.path), format!("name a .{} file", WRITES.join(", ."))));
    }
    let (text, summary) = library.map_or((args.text, None), |library| (library.text, Some(library.summary)));
    let path = outputs::target(engine, WRITE, &relative, &extension)?;
    let replaced = path.exists();
    if !reach.dry {
        out.write(WRITE, &path, text.as_bytes())?;
    }
    let mut reply = json!({ "file": relative, "lines": text.lines().count() });
    if let Some(Value::Object(summary)) = summary {
        reply.as_object_mut().expect("the reply is an object").extend(summary);
    }
    if replaced {
        reply["replaced"] = json!(true);
    }
    if reach.dry {
        reply["written"] = json!(false);
    }
    Ok(reply)
}

pub(crate) fn read(engine: &Engine, folder: Option<&str>, args: PathOf) -> Result<Value, Failure> {
    let named = args.path.unwrap_or_default();
    let path = match folder {
        Some(folder) if Path::new(&named).starts_with(folder) => task_path(engine, READ, folder, &named)?,
        _ => outputs::inside(engine, READ, &relative(engine, READ, &named)?)?,
    };
    let failed = |cause: String| Failure::new("cannot read the file", READ, format!("{named:?} {cause}"), "kelvin.files() lists the project's files");
    let size = std::fs::metadata(&path).map_err(|error| failed(error.to_string()))?.len();
    if size > READ_BYTES {
        return Err(failed(format!("has {size} bytes; the limit is {READ_BYTES}")));
    }
    let bytes = std::fs::read(&path).map_err(|error| failed(error.to_string()))?;
    String::from_utf8(bytes).map(|text| Value::String(text.trim_start_matches('\u{feff}').to_owned())).map_err(|_| failed("is not UTF-8 text".to_owned()))
}

pub(crate) fn drawing(engine: &Engine, op: &str, args: &mut Value) -> Result<(), Failure> {
    let Some(file) = args.get_mut("file") else { return Ok(()) };
    let path = outputs::inside(engine, op, &relative(engine, op, file.as_str().unwrap_or_default())?)?;
    *file = json!(path.to_string_lossy());
    Ok(())
}

pub(crate) fn list(engine: &Engine, args: PathOf) -> Result<Value, Failure> {
    let op = "kelvin.files";
    let root = outputs::project_dir(engine, op)?;
    let start = match args.path.as_deref() {
        None | Some("" | ".") => root.clone(),
        Some(named) => outputs::inside(engine, op, &relative(engine, op, named)?)?,
    };
    let mut names = Vec::new();
    let mut folders: Vec<PathBuf> = vec![start];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let (path, kind) = (entry.path(), entry.file_type());
            let shown = path.strip_prefix(&root).unwrap_or(&path);
            if hidden(shown) || path.extension().is_some_and(|extension| extension == LOCK_FILE_EXTENSION) || !kind.is_ok_and(|kind| kind.is_file() || kind.is_dir()) || names.len() >= LISTED {
                continue;
            }
            match path.is_dir() {
                true => folders.push(path),
                false => names.push(shown.to_string_lossy().replace('\\', "/")),
            }
        }
    }
    names.sort();
    Ok(json!(names))
}
