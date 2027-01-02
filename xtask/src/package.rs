use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::{env, fs};

use kelvin_engine::project::paths::demo_project_in;
use kelvin_engine::sch::netlist::spice;
use kelvin_launcher::layout;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::fs_util::kicad_ref;

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod appimage;
#[cfg(target_os = "linux")]
mod flatpak;

const STOCK_FOLDERS: [&str; 7] = ["symbols", "footprints", "blocks", "template", "scripting", "schemas", "internat"];
const DEMO_BOARDS: [&str; 2] = ["pic_programmer", "stickhub"];
const OPTIONAL_STOCK_FOLDERS: [&str; 3] = ["3dmodels", "colors", "plugins"];
const BUNDLE: &str = "Kelvin.app";
const BUNDLE_ICON: &[u8] = include_bytes!("../../assets/Kelvin.icns");
const INTRO_FILM: (&str, &str) = ("intro", "kelvin-intro.mp4");
const PCBNEW_ENTRIES: [&str; 3] = ["__init__", "_console", "_runner"];

#[derive(Clone)]
struct Options {
    folder: PathBuf,
    stock_source: PathBuf,
    ngspice_from: Option<PathBuf>,
    with_3dmodels: bool,
    flatpak: bool,
}

fn parse(args: &[&str]) -> Result<Options, String> {
    let mut folder = None;
    let mut stock_source = None;
    let mut ngspice_from = None;
    let mut with_3dmodels = false;
    let mut flatpak = false;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match *arg {
            "--stock-from" => stock_source = Some(PathBuf::from(rest.next().ok_or("--stock-from takes a folder")?)),
            "--ngspice-from" => ngspice_from = Some(PathBuf::from(rest.next().ok_or("--ngspice-from takes a folder")?)),
            "--with-3dmodels" => with_3dmodels = true,
            "--flatpak" if cfg!(target_os = "linux") => flatpak = true,
            other if folder.is_none() => folder = Some(PathBuf::from(other)),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(Options {
        folder: folder.ok_or("usage: cargo xtask package <folder> [--stock-from <share/kicad folder>] [--ngspice-from <folder of libngspice>] [--with-3dmodels] [--flatpak]")?,
        stock_source: stock_source.unwrap_or_else(|| crate::kicad_cli::install().join("share").join("kicad")),
        ngspice_from,
        with_3dmodels,
        flatpak,
    })
}

const NGSPICE_NAMES: &[&str] = if cfg!(target_os = "macos") { &["libngspice.dylib"] } else if cfg!(windows) { &["ngspice.dll"] } else { &["libngspice.so.0", "libngspice.so"] };

const NGSPICE_WINDOWS_RUNTIME: &[&str] = &["sndfile.dll", "samplerate.dll", "vorbisenc.dll", "FLAC.dll", "opus.dll", "mpg123.dll", "libmp3lame.DLL", "vorbis.dll", "ogg.dll", "vcruntime140.dll", "vcruntime140_1.dll"];

fn ngspice_files(install: &Path, from: Option<&Path>) -> Option<(PathBuf, Option<PathBuf>)> {
    let own = if cfg!(target_os = "macos") { "lib" } else if cfg!(windows) { "bin" } else { "lib/x86_64-linux-gnu" };
    let system = if cfg!(target_os = "linux") { ["/usr/lib/x86_64-linux-gnu", "/usr/lib64", "/usr/local/lib", "/usr/lib"].map(PathBuf::from).to_vec() } else { Vec::new() };
    let folders = from.map(Path::to_path_buf).into_iter().chain([install.join(own), install.join("lib")]).chain(system);
    let (folder, library) = folders.flat_map(|folder| NGSPICE_NAMES.iter().map(move |name| (folder.clone(), folder.join(name)))).find(|(_, library)| library.is_file())?;
    let code_models = [folder.join("ngspice"), install.join("lib").join("ngspice")].into_iter().find(|models| models.join("spice2poly.cm").is_file());
    Some((library, code_models))
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<u64> {
    copy_tree_without(from, to, |_| false)
}

fn copy_tree_without(from: &Path, to: &Path, skip: fn(&std::ffi::OsStr) -> bool) -> std::io::Result<u64> {
    fs::create_dir_all(to)?;
    let mut bytes = 0;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        if skip(&entry.file_name()) {
            continue;
        }
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            bytes += copy_tree_without(&entry.path(), &target, skip)?;
        } else {
            bytes += fs::copy(entry.path(), &target)?;
        }
    }
    Ok(bytes)
}

fn program_name(name: &str) -> String {
    if cfg!(windows) { format!("{name}.exe") } else { name.to_string() }
}

fn program_folder(folder: &Path) -> PathBuf {
    if cfg!(target_os = "macos") { folder.join(BUNDLE).join("Contents").join("MacOS") } else { folder.join("bin") }
}

fn stock_folder(folder: &Path) -> PathBuf {
    if cfg!(target_os = "macos") { folder.join(BUNDLE).join("Contents").join("SharedSupport") } else { folder.join("share").join("kicad") }
}

fn license_folder(folder: &Path) -> PathBuf {
    if cfg!(target_os = "macos") { folder.join(BUNDLE).join("Contents").join("Resources").join("licenses") } else { folder.join("share").join("doc").join("kelvin").join("licenses") }
}

fn info_plist() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n\t<key>CFBundleDocumentTypes</key>\n\t<array>\n\t\t<dict>\n\t\t\t<key>CFBundleTypeRole</key>\n\t\t\t<string>Editor</string>\n\t\t\t<key>CFBundleTypeExtensions</key>\n\t\t\t<array>\n\t\t\t\t<string>pro</string>\n\t\t\t\t<string>kicad_pro</string>\n\t\t\t</array>\n\t\t\t<key>CFBundleTypeName</key>\n\t\t\t<string>KiCad project file</string>\n\t\t\t<key>LSHandlerRank</key>\n\t\t\t<string>Owner</string>\n\t\t</dict>\n\t\t<dict>\n\t\t\t<key>CFBundleTypeRole</key>\n\t\t\t<string>Editor</string>\n\t\t\t<key>CFBundleTypeExtensions</key>\n\t\t\t<array>\n\t\t\t\t<string>kicad_pcb</string>\n\t\t\t</array>\n\t\t\t<key>CFBundleTypeName</key>\n\t\t\t<string>KiCad board file</string>\n\t\t\t<key>LSHandlerRank</key>\n\t\t\t<string>Alternate</string>\n\t\t</dict>\n\t\t<dict>\n\t\t\t<key>CFBundleTypeRole</key>\n\t\t\t<string>Editor</string>\n\t\t\t<key>CFBundleTypeExtensions</key>\n\t\t\t<array>\n\t\t\t\t<string>kicad_sch</string>\n\t\t\t</array>\n\t\t\t<key>CFBundleTypeName</key>\n\t\t\t<string>KiCad schematic file</string>\n\t\t\t<key>LSHandlerRank</key>\n\t\t\t<string>Alternate</string>\n\t\t</dict>\n\t\t<dict>\n\t\t\t<key>CFBundleTypeRole</key>\n\t\t\t<string>Editor</string>\n\t\t\t<key>CFBundleTypeExtensions</key>\n\t\t\t<array>\n\t\t\t\t<string>kelvin-assembly</string>\n\t\t\t</array>\n\t\t\t<key>CFBundleTypeName</key>\n\t\t\t<string>Kelvin assembly</string>\n\t\t\t<key>LSHandlerRank</key>\n\t\t\t<string>Owner</string>\n\t\t</dict>\n\t</array>\n\t<key>CFBundleName</key>\n\t<string>Kelvin</string>\n\t<key>CFBundleDisplayName</key>\n\t<string>Kelvin</string>\n\t<key>CFBundleIdentifier</key>\n\t<string>dev.kelvin.Kelvin</string>\n\t<key>CFBundleIconFile</key>\n\t<string>Kelvin</string>\n\t<key>CFBundleExecutable</key>\n\t<string>kelvin-app</string>\n\t<key>CFBundlePackageType</key>\n\t<string>APPL</string>\n\t<key>CFBundleVersion</key>\n\t<string>{version}</string>\n\t<key>CFBundleShortVersionString</key>\n\t<string>{version}</string>\n\t<key>LSMinimumSystemVersion</key>\n\t<string>11.0</string>\n\t<key>LSEnvironment</key>\n\t<dict>\n\t\t<key>PYTHONDONTWRITEBYTECODE</key>\n\t\t<string>1</string>\n\t</dict>\n\t<key>NSHighResolutionCapable</key>\n\t<true/>\n\t<key>NSPrincipalClass</key>\n\t<string>NSApplication</string>\n</dict>\n</plist>\n",
        version = env!("CARGO_PKG_VERSION")
    )
}

pub fn run(args: &[&str]) -> ExitCode {
    let options = match parse(args) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::FAILURE;
        }
    };
    match stage(&options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("package: {message}");
            ExitCode::FAILURE
        }
    }
}

fn io(what: &str) -> impl FnOnce(std::io::Error) -> String {
    move |error| format!("{what}: {error}")
}

fn stage(options: &Options) -> Result<(), String> {
    if cfg!(target_os = "macos") {
        return stage_unit(options);
    }
    #[cfg(target_os = "linux")]
    if options.flatpak {
        stage_unit(options)?;
        return flatpak::write(&options.folder);
    }
    stage_unit(&Options { folder: options.folder.join(layout::app_folder_name(env!("CARGO_PKG_VERSION"))), ..options.clone() })?;
    let built = env::current_exe().map_err(io("current exe"))?.parent().ok_or("the program has no folder")?.to_path_buf();
    for (name, target) in [("kelvin-launcher", layout::gui_launcher(&options.folder)), ("kelvin-cli-launcher", layout::cli_launcher(&options.folder))] {
        let source = built.join(program_name(name));
        fs::copy(&source, &target).map_err(|error| format!("{}: {error}; build the launchers first", source.display()))?;
        println!("launcher {}", target.display());
    }
    fs::create_dir_all(options.folder.join(layout::STATE)).map_err(io("create the state folder"))?;
    println!("install folder staged in {}", options.folder.display());
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    appimage::write(&options.folder.join(layout::app_folder_name(env!("CARGO_PKG_VERSION"))), options.folder.parent().ok_or("the install folder has no parent")?)?;
    Ok(())
}

fn check_root(root: &Path) -> Result<(), String> {
    let version = env!("CARGO_PKG_VERSION");
    let expected = [layout::gui_launcher(root), layout::cli_launcher(root)];
    for launcher in &expected {
        if !fs::symlink_metadata(launcher).is_ok_and(|meta| meta.is_file() && meta.len() > 0) {
            return Err(format!("{} lacks the launcher {}", root.display(), launcher.display()));
        }
    }
    if !fs::symlink_metadata(root.join(layout::STATE)).is_ok_and(|meta| meta.is_dir()) || fs::read_dir(root.join(layout::STATE)).map_err(io("read the state folder"))?.next().is_some() {
        return Err(format!("{} needs an empty {} folder", root.display(), layout::STATE));
    }
    let mut names: Vec<String> = fs::read_dir(root).map_err(io("read the install folder"))?.flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    let mut wanted: Vec<String> = expected.iter().filter_map(|path| path.file_name()).map(|name| name.to_string_lossy().into_owned()).chain([layout::STATE.to_owned(), layout::app_folder_name(version)]).collect();
    wanted.sort();
    if names != wanted {
        return Err(format!("{} holds {names:?} and not exactly {wanted:?}", root.display()));
    }
    Ok(())
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn stage_x11(folder: &Path, licenses: &Path) -> Result<(), String> {
    let prefix = env::var_os("KELVIN_X11_PREFIX").map_or_else(|| PathBuf::from("/usr"), PathBuf::from);
    let libraries = prefix.join("lib/x86_64-linux-gnu");
    let destination = folder.join("lib/x11");
    fs::create_dir_all(&destination).map_err(io("create the X11 library folder"))?;
    for (library, package) in [("libxkbcommon-x11.so.0", "libxkbcommon-x11-0"), ("libxcb-xkb.so.1", "libxcb-xkb1")] {
        let from = libraries.join(library);
        fs::copy(&from, destination.join(library))
            .map_err(|e| format!("{}: {e}. Set KELVIN_X11_PREFIX to the usr folder containing {package}.", from.display()))?;
        let copyright = prefix.join("share/doc").join(package).join("copyright");
        fs::copy(&copyright, licenses.join(format!("{package}.txt")))
            .map_err(|e| format!("{}: {e}", copyright.display()))?;
    }
    Ok(())
}

fn stage_unit(options: &Options) -> Result<(), String> {
    let built = env::current_exe().map_err(io("current exe"))?.parent().ok_or("the program has no folder")?.to_path_buf();
    let bin = program_folder(&options.folder);
    fs::create_dir_all(&bin).map_err(io("create bin"))?;
    for name in ["kelvin", "kelvin-app"] {
        let source = built.join(program_name(name));
        fs::copy(&source, bin.join(program_name(name))).map_err(|error| format!("{}: {error}; build the program first", source.display()))?;
        println!("program {}", program_name(name));
    }
    let has_file_list = !cfg!(target_os = "macos") && !options.flatpak;
    if has_file_list {
        fs::write(options.folder.join("VERSION"), format!("{}\n", env!("CARGO_PKG_VERSION"))).map_err(io("write VERSION"))?;
        fs::write(options.folder.join(kelvin_engine::update::PACKAGE_MARKER), format!("{}\n", kelvin_engine::update::BUNDLE_ID)).map_err(io("write the package marker"))?;
    }
    let share = stock_folder(&options.folder);
    let mut missing = Vec::new();
    let wanted = STOCK_FOLDERS.iter().chain(OPTIONAL_STOCK_FOLDERS.iter().filter(|name| **name != "3dmodels" || options.with_3dmodels));
    for name in wanted {
        let source = options.stock_source.join(name);
        if !source.is_dir() {
            missing.push(*name);
            continue;
        }
        let bytes = copy_tree(&source, &share.join(name)).map_err(io(name))?;
        println!("stock {name}: {} MB", bytes / 1_000_000);
    }
    if !missing.is_empty() {
        println!("stock folders not in the source: {}", missing.join(", "));
    }
    let plugin_source = options.stock_source.parent().and_then(Path::parent).map(|root| root.join("bin").join("scripting")).filter(|path| path.is_dir());
    match plugin_source {
        Some(source) if cfg!(windows) => {
            let bytes = copy_tree(&source, &bin.join("scripting")).map_err(io("scripting plugins"))?;
            println!("plugins beside the programs: {} MB", bytes / 1_000_000);
        }
        _ => println!("plugins beside the programs: none"),
    }
    let install = options.stock_source.parent().and_then(Path::parent).ok_or("the stock source has no install folder")?;
    if let Some((library, code_models)) = ngspice_files(install, options.ngspice_from.as_deref()) {
        fs::copy(&library, bin.join(library.file_name().ok_or("no library name")?)).map_err(io("copy ngspice"))?;
        let bytes = match &code_models {
            Some(models) => copy_tree(models, &bin.parent().ok_or("the program folder has no parent")?.join("lib").join("ngspice")).map_err(io("copy code models"))?,
            None => 0,
        };
        if cfg!(target_os = "linux") {
            if let Some(runtime) = library.parent().map(|folder| folder.join("libgomp.so.1")).filter(|file| file.is_file()) {
                fs::copy(&runtime, bin.join("libgomp.so.1")).map_err(io("copy libgomp"))?;
            }
        }
        if cfg!(windows) {
            if let Some(folder) = library.parent() {
                for name in NGSPICE_WINDOWS_RUNTIME {
                    let source = folder.join(name);
                    if source.is_file() {
                        fs::copy(&source, bin.join(name)).map_err(io("copy ngspice runtime"))?;
                    }
                }
            }
        }
        println!("ngspice library {} and {} KB of code models", library.display(), bytes / 1000);
    } else {
        println!("ngspice not packaged: no {} in the install folder", NGSPICE_NAMES.join(" or "));
    }
    stage_python(install, &bin)?;
    let repository = &repository()?;
    stage_pcbnew(&pcbnew_source(repository), &pcbnew_folder(&options.folder))?;
    let licenses = license_folder(&options.folder);
    fs::create_dir_all(&licenses).map_err(io("create licenses"))?;
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    if !options.flatpak {
        stage_x11(&options.folder, &licenses)?;
    }
    fs::copy(repository.join("LICENSE"), licenses.join("Kelvin-LICENSE.txt")).map_err(io("copy LICENSE"))?;
    fs::copy(repository.join("NOTICE"), licenses.join("Kelvin-NOTICE.txt")).map_err(io("copy NOTICE"))?;
    fs::copy(repository.join("docs").join("credits").join("KICAD-AUTHORS.txt"), licenses.join("KiCad-AUTHORS.txt")).map_err(io("copy KiCad authors"))?;
    stage_demos(&share, &licenses)?;
    fs::copy(repository.join("docs").join("credits").join("kicad-demos.md"), licenses.join("KiCad-Demos.md")).map_err(io("copy demo credits"))?;
    let film = share.join(INTRO_FILM.0);
    fs::create_dir_all(&film).map_err(io("create intro"))?;
    let bytes = fs::copy(repository.join("assets").join("brand").join("film").join(INTRO_FILM.1), film.join(INTRO_FILM.1)).map_err(io("copy the intro film"))?;
    println!("intro film: {} KB", bytes / 1000);
    if let Some(copyright) = options.stock_source.parent().and_then(Path::parent).map(|root| root.join("COPYRIGHT.txt")).filter(|path| path.is_file()) {
        fs::copy(copyright, licenses.join("KiCad-COPYRIGHT.txt")).map_err(io("copy COPYRIGHT"))?;
    }
    if cfg!(target_os = "macos") {
        let bundle = options.folder.join(BUNDLE);
        fs::write(bundle.join("Contents").join("Info.plist"), info_plist()).map_err(io("write Info.plist"))?;
        fs::write(bundle.join("Contents").join("Resources").join("Kelvin.icns"), BUNDLE_ICON).map_err(io("write icon"))?;
        let signed = Command::new("codesign").args(["--force", "--deep", "--sign", "-"]).arg(&bundle).output().map_err(io("start codesign"))?;
        if !signed.status.success() {
            return Err(format!("codesign: {}", String::from_utf8_lossy(&signed.stderr)));
        }
        println!("bundle {} signed ad hoc", bundle.display());
    }
    if has_file_list {
        kelvin_engine::update::write_inventory(&options.folder).map_err(io("write the file list"))?;
    }
    println!("package staged in {}", options.folder.display());
    Ok(())
}

fn demo_skipped(name: &std::ffi::OsStr) -> bool {
    let text = name.to_string_lossy();
    text == ".history" || text == "fp-info-cache" || text.ends_with("-backups") || text.ends_with(".lck") || text.ends_with(".lock") || text.starts_with('~') || text.starts_with("._")
}

fn stage_demos(share: &Path, licenses: &Path) -> Result<(), String> {
    let source = PathBuf::from(env::var_os("KELVIN_REF").ok_or("KELVIN_REF must name the KiCad reference directory")?).join("kicad");
    fs::copy(source.join("LICENSE.CC-BY-SA-4.0"), licenses.join("LICENSE.CC-BY-SA-4.0")).map_err(io("copy KiCad demo licence"))?;
    for name in DEMO_BOARDS {
        let from = source.join("demos").join(name);
        let bytes = copy_tree_without(&from, &share.join("demos").join(name), demo_skipped).map_err(io(name))?;
        println!("demo {name}: {bytes} bytes");
    }
    Ok(())
}

const PYTHON_SKIPPED: [&str; 9] = ["site-packages", "test", "idlelib", "tkinter", "turtledemo", "ensurepip", "lib2to3", "pydoc_data", "__pycache__"];

fn stage_python(install: &Path, bin: &Path) -> Result<(), String> {
    let source = install.join("bin");
    if !cfg!(windows) || !source.join("python.exe").is_file() || !source.join("Lib").is_dir() {
        println!("python runtime not packaged: {} has no python.exe and Lib", source.display());
        return Ok(());
    }
    let runtime = bin.join("python-runtime");
    fs::create_dir_all(&runtime).map_err(io("create python-runtime"))?;
    let mut bytes = 0;
    for entry in fs::read_dir(&source).map_err(io("read the KiCad bin folder"))?.flatten() {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        let wanted = name == "python.exe" || name == "python3.dll" || name.starts_with("python3") && name.ends_with(".dll") || name.starts_with("vcruntime") || name.starts_with("api-ms-win-") || name == "ucrtbase.dll" || name == "zlib1.dll" || name == "z.dll";
        if wanted && entry.path().is_file() {
            bytes += fs::copy(entry.path(), runtime.join(entry.file_name())).map_err(io("copy python"))?;
        }
    }
    for folder in ["Lib", "DLLs"] {
        bytes += copy_tree_without(&source.join(folder), &runtime.join(folder), |file| PYTHON_SKIPPED.iter().any(|name| file == *name)).map_err(io("copy python libraries"))?;
    }
    println!("python runtime for the BOM scripts: {} MB", bytes / 1_000_000);
    Ok(())
}

fn pcbnew_source(repository: &Path) -> PathBuf {
    repository.join("crates").join("api").join("python").join("pcbnew")
}

fn pcbnew_folder(folder: &Path) -> PathBuf {
    let root = if cfg!(target_os = "macos") { folder.join(BUNDLE).join("Contents/Resources") } else { program_folder(folder) };
    root.join("python/pcbnew")
}

fn pcbnew_modules(source: &Path) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut modules = BTreeMap::new();
    let mut wanted: Vec<String> = PCBNEW_ENTRIES.map(String::from).to_vec();
    while let Some(module) = wanted.pop() {
        let name = format!("{module}.py");
        if modules.contains_key(&name) {
            continue;
        }
        let path = source.join(&name);
        if !fs::symlink_metadata(&path).map_err(io(&name))?.is_file() {
            return Err(format!("pcbnew {name} is not a regular file"));
        }
        let text = fs::read_to_string(&path).map_err(io(&name))?;
        for line in text.lines() {
            let Some(import) = line.trim_start().strip_prefix("from .") else { continue };
            let import = import.split('#').next().unwrap_or("").trim_end();
            if let Some(names) = import.strip_prefix(" import ") {
                if names.starts_with('(') || names.ends_with('\\') {
                    return Err(format!("pcbnew {name}: write `from . import` on one line"));
                }
                let names = names.split(',').filter_map(|part| part.split_whitespace().next());
                wanted.extend(names.filter(|part| part.starts_with('_') || source.join(format!("{part}.py")).exists()).map(String::from));
            } else {
                wanted.extend(import.split([' ', '.']).next().map(String::from));
            }
        }
        modules.insert(name, text.into_bytes());
    }
    Ok(modules)
}

fn stage_pcbnew(source: &Path, target: &Path) -> Result<(), String> {
    let modules = pcbnew_modules(source)?;
    match fs::remove_dir_all(target) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(format!("remove the old pcbnew: {error}")),
        _ => {}
    }
    fs::create_dir_all(target).map_err(io("create pcbnew"))?;
    for (name, bytes) in &modules {
        fs::write(target.join(name), bytes).map_err(io(name))?;
    }
    println!("pcbnew adapter: {} modules", modules.len());
    Ok(())
}

fn pcbnew_files_match(source: &Path, shipped: &Path) -> Result<usize, String> {
    let wanted = pcbnew_modules(source)?;
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(shipped).map_err(|error| format!("read {}: {error}", shipped.display()))? {
        let entry = entry.map_err(|error| error.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !entry.file_type().map_err(io(&name))?.is_file() {
            return Err(format!("{name} in the packaged pcbnew is not a regular file"));
        }
        let bytes = fs::read(entry.path()).map_err(io(&name))?;
        found.insert(name, bytes);
    }
    let differing: Vec<&str> = wanted.keys().chain(found.keys().filter(|name| !wanted.contains_key(*name))).filter(|name| wanted.get(*name) != found.get(*name)).map(String::as_str).collect();
    if !differing.is_empty() {
        return Err(format!("the packaged pcbnew is not the source package: {}", differing.join(", ")));
    }
    Ok(found.len())
}

fn isolated(program: PathBuf, scratch: &Path) -> Command {
    let mut command = Command::new(program);
    command.env_clear().envs(["SystemRoot", "SYSTEMROOT", "WINDIR"].iter().filter_map(|name| env::var_os(name).map(|value| (*name, value))));
    command.env("HOME", scratch).env("USERPROFILE", scratch).env("APPDATA", scratch).env("LOCALAPPDATA", scratch).env("TMP", scratch).env("TEMP", scratch).env("XDG_CONFIG_HOME", scratch);
    command
}

fn repository() -> Result<PathBuf, String> {
    let built_in = Path::new(env!("CARGO_MANIFEST_DIR")).parent().ok_or("no repository folder")?;
    Ok(std::env::var_os("KELVIN_REPOSITORY").map_or_else(|| built_in.to_path_buf(), PathBuf::from))
}

fn pcbnew_run(folder: &Path, scratch: &Path) -> Result<String, String> {
    let repository = &repository()?;
    let shipped = pcbnew_folder(folder);
    let count = pcbnew_files_match(&pcbnew_source(repository), &shipped)?;
    let plugin = scratch.join("pcbnew-probe");
    fs::create_dir_all(&plugin).map_err(io("create the probe plugin"))?;
    fs::write(plugin.join("kelvin-plugin.toml"), "id='p'\nname='P'\nversion='1'\nruntime='python'\nentry='p.py'\n").map_err(io("write the probe manifest"))?;
    fs::write(plugin.join("p.py"), "import importlib.util\ndef run(kelvin, params):\n    return importlib.util.find_spec('pcbnew').origin\n").map_err(io("write the probe"))?;
    let run = |args: &[&std::ffi::OsStr]| -> Result<Vec<u8>, String> {
        let mut command = isolated(program_folder(folder).join(program_name("kelvin")), scratch);
        command.arg("plugin").args(args).env("KELVIN_OFFLINE", "1");
        let runtime = program_folder(folder).join("python-runtime").join("python.exe");
        if runtime.is_file() {
            command.env("KELVIN_PYTHON", runtime);
        }
        let ran = command.output().map_err(|error| format!("start kelvin: {error}"))?;
        if !ran.status.success() {
            return Err(format!("kelvin plugin exit {:?}: {}{}", ran.status.code(), String::from_utf8_lossy(&ran.stdout), String::from_utf8_lossy(&ran.stderr)));
        }
        Ok(ran.stdout)
    };
    let board = scratch.join("pic_programmer").join("pic_programmer.kicad_pcb");
    run(&["trust".as_ref(), plugin.as_os_str()])?;
    let report = run(&["test".as_ref(), plugin.as_os_str(), "--board".as_ref(), board.as_os_str()])?;
    let report: Value = serde_json::from_slice(&report).map_err(|error| format!("the probe report: {error}"))?;
    let origin = report["result"].as_str().ok_or_else(|| format!("the CLI found no pcbnew: {report}"))?;
    let expected = shipped.join("__init__.py").canonicalize().map_err(io("the packaged __init__.py"))?;
    if Path::new(origin).canonicalize().map_err(io(origin))? != expected {
        return Err(format!("the CLI took pcbnew from {origin}, not from the package"));
    }
    Ok(format!("{count} modules match the source, and a plugin of the packaged CLI finds them"))
}

fn query(folder: &Path, scratch: &Path, calls: &[(&str, Value)]) -> Result<Vec<Value>, String> {
    let mut command = isolated(program_folder(folder).join(program_name("kelvin")), scratch);
    command.args(["mcp", "--full-tools"]);
    if calls.iter().any(|(name, _)| matches!(*name, "sim_ngspice" | "sim_run")) {
        command.args(["--level", "all"]);
    }
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|error| format!("start kelvin: {error}"))?;
    let input = child.stdin.take().ok_or("no stdin")?;
    let output = BufReader::new(child.stdout.take().ok_or("no stdout")?);
    let result = replies(input, output, calls);
    let status = child.wait().map_err(|error| format!("wait for kelvin: {error}"))?;
    if !status.success() {
        return Err(format!("kelvin mcp exited with {status}"));
    }
    result
}

fn replies(mut input: impl Write, output: impl BufRead, calls: &[(&str, Value)]) -> Result<Vec<Value>, String> {
    writeln!(input, "{}", json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-03-26"}})).map_err(|e| e.to_string())?;
    let mut input = (!calls.is_empty()).then_some(input);
    let mut answers = Vec::with_capacity(calls.len());
    let mut expected = 0;
    for line in output.lines() {
        let value: Value = serde_json::from_str(&line.map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        if value.get("id").is_none() && value["method"].is_string() {
            continue;
        }
        let id = value["id"].as_u64().and_then(|id| usize::try_from(id).ok()).filter(|id| *id <= calls.len())
            .ok_or_else(|| format!("unexpected reply id: {}", value["id"]))?;
        let name = if id == 0 { "initialize" } else { calls[id - 1].0 };
        if id != expected {
            return Err(format!("expected reply {expected}, got {id} for {name}"));
        }
        if value.get("error").is_some() || !value["result"].is_object() || (value["result"]["isError"] == true && name != "sim_run") {
            return Err(format!("{name} failed: {value}"));
        }
        if id != 0 && value["result"]["content"][0]["text"].as_str().is_none_or(str::is_empty) {
            return Err(format!("{name} returned no text"));
        }
        if id != 0 {
            answers.push(value);
        }
        expected += 1;
        if let Some((name, arguments)) = calls.get(id) {
            let request = json!({"jsonrpc": "2.0", "id": id + 1, "method": "tools/call", "params": {"name": name, "arguments": arguments}});
            writeln!(input.as_mut().ok_or("unexpected reply after last request")?, "{request}").map_err(|e| e.to_string())?;
            if id + 1 == calls.len() {
                input = None;
            }
        }
    }
    if expected <= calls.len() {
        return Err(format!("missing reply {expected}"));
    }
    Ok(answers)
}

fn packaged_ngspice(folder: &Path, text: &str) -> bool {
    let Ok(result) = serde_json::from_str::<Value>(text) else { return false };
    let Some(path) = result["path"].as_str() else { return false };
    let (Ok(root), Ok(library)) = (folder.canonicalize(), Path::new(path).canonicalize()) else { return false };
    result["found"] == true && library.is_file() && library.starts_with(program_folder(&root))
}

#[cfg(windows)]
fn bom_script_run(folder: &Path, scratch: &Path) -> Result<String, String> {
    let system: Vec<_> = ["SystemRoot", "SYSTEMROOT", "WINDIR"].iter().filter_map(|name| env::var_os(name).map(|value| (*name, value))).collect();
    let xml = scratch.join("rectifier.xml");
    let schematic = scratch.join("rectifier").join("rectifier.kicad_sch");
    let exported = Command::new(folder.join("bin").join(program_name("kelvin")))
        .args(["sch", "export", "python-bom", "--output"]).arg(&xml).arg(&schematic)
        .env_clear().envs(system.clone()).env("TEMP", scratch).env("TMP", scratch).output().map_err(|e| format!("start kelvin: {e}"))?;
    if !exported.status.success() || !xml.is_file() {
        return Err(format!("python-bom export failed: {}", String::from_utf8_lossy(&exported.stderr)));
    }
    let runtime = folder.join("bin").join("python-runtime");
    let script = folder.join("bin").join("scripting").join("plugins").join("bom_csv_grouped_by_value.py");
    let csv = scratch.join("rectifier-bom");
    let line = kelvin_engine::sch::bom_plugins::make_command_line(&format!("python \"{}\" \"%I\" \"%O\"", script.display()), &xml, &csv, &scratch.to_string_lossy());
    let path = kelvin_engine::sch::bom_plugins::path_with_runtime(&runtime, None).ok_or("no search path")?;
    let mut command = Command::new("cmd");
    std::os::windows::process::CommandExt::raw_arg(command.arg("/S").arg("/C"), format!("\"{line}\""));
    let ran = command.env_clear().envs(system).env("PATH", path).env("TEMP", scratch).env("TMP", scratch).output().map_err(|e| format!("start cmd: {e}"))?;
    let written = fs::read_to_string(scratch.join("rectifier-bom.csv")).or_else(|_| fs::read_to_string(&csv)).unwrap_or_default();
    if !ran.status.success() || written.lines().count() < 2 {
        return Err(format!("the stock script did not write a BOM (exit {:?}): {}", ran.status.code(), String::from_utf8_lossy(&ran.stderr)));
    }
    Ok(format!("{} lines, {} bytes", written.lines().count(), written.len()))
}

fn model_export_run(folder: &Path, scratch: &Path) -> Result<String, String> {
    if !stock_folder(folder).join("3dmodels").is_dir() {
        return Ok("not checked: the package was staged without --with-3dmodels".into());
    }
    let output = scratch.join("pic_programmer.glb");
    let mut command = isolated(program_folder(folder).join(program_name("kelvin")), scratch);
    command.args(["pcb", "export", "glb", "--output"]).arg(&output).arg(scratch.join("pic_programmer").join("pic_programmer.kicad_pcb"));
    let ran = command.output().map_err(|error| format!("start kelvin: {error}"))?;
    let text = format!("{}{}", String::from_utf8_lossy(&ran.stdout), String::from_utf8_lossy(&ran.stderr));
    let missing = text.matches("Could not add 3D model").count();
    if !ran.status.success() || missing > 0 {
        return Err(format!("exit {:?}, {missing} models not found by the resolver of the package: {}", ran.status.code(), text.lines().take(3).collect::<Vec<_>>().join(" | ")));
    }
    let bytes = fs::metadata(&output).map_err(|error| format!("no GLB written: {error}"))?.len();
    Ok(format!("every stock model of pic_programmer found in the package, {bytes} bytes written"))
}

#[cfg(not(target_os = "macos"))]
fn system_libraries_run(_: &Path) -> Result<String, String> {
    Ok("not checked: macOS only".into())
}

#[cfg(target_os = "macos")]
fn system_libraries_run(folder: &Path) -> Result<String, String> {
    for name in ["kelvin", "kelvin-app"] {
        let listed = Command::new("otool").arg("-L").arg(program_folder(folder).join(name)).output().map_err(|error| format!("start otool: {error}"))?;
        if !listed.status.success() {
            return Err(format!("otool -L {name}: {}", String::from_utf8_lossy(&listed.stderr)));
        }
        let foreign: Vec<_> = String::from_utf8_lossy(&listed.stdout).lines().skip(1).filter_map(|line| line.split_whitespace().next()).filter(|path| !path.starts_with("/usr/lib/") && !path.starts_with("/System/")).map(str::to_string).collect();
        if !foreign.is_empty() {
            return Err(format!("{name} needs {}, which another Mac does not have", foreign.join(", ")));
        }
    }
    Ok("the programs load system libraries only".into())
}

#[cfg(not(target_os = "macos"))]
fn minimum_system_run(_: &Path) -> Result<String, String> {
    Ok("not checked: macOS only".into())
}

#[cfg(target_os = "macos")]
fn minimum_system_run(folder: &Path) -> Result<String, String> {
    let version = |text: &str| {
        let mut parts = text.split('.').map(|part| part.parse::<u32>().unwrap_or(0));
        (parts.next().unwrap_or(0), parts.next().unwrap_or(0))
    };
    let contents = folder.join(BUNDLE).join("Contents");
    let plist = fs::read_to_string(contents.join("Info.plist")).map_err(|error| format!("read Info.plist: {error}"))?;
    let declared = plist.split("<key>LSMinimumSystemVersion</key>").nth(1).and_then(|rest| rest.split("<string>").nth(1)).and_then(|rest| rest.split("</string>").next()).ok_or("Info.plist has no LSMinimumSystemVersion")?;
    let mut checked = 0;
    let mut newer = Vec::new();
    for path in files_under(&contents)? {
        let mut magic = [0u8; 4];
        let read = fs::File::open(&path).and_then(|mut file| file.read_exact(&mut magic));
        if read.is_err() || !matches!(magic, [0xcf, 0xfa, 0xed, 0xfe] | [0xca, 0xfe, 0xba, 0xbe]) {
            continue;
        }
        let listed = Command::new("otool").arg("-l").arg(&path).output().map_err(|error| format!("start otool: {error}"))?;
        let text = String::from_utf8_lossy(&listed.stdout);
        let mut command = "";
        let mut needs = Vec::new();
        for line in text.lines() {
            let mut words = line.split_whitespace();
            match (words.next(), words.next()) {
                (Some("cmd"), Some(name)) => command = name,
                (Some("minos"), Some(value)) if command == "LC_BUILD_VERSION" => needs.push(value),
                (Some("version"), Some(value)) if command == "LC_VERSION_MIN_MACOSX" => needs.push(value),
                _ => {}
            }
        }
        checked += 1;
        let name = path.strip_prefix(&contents).unwrap_or(&path).display().to_string();
        match needs.iter().max_by_key(|value| version(value)) {
            None => newer.push(format!("{name} declares no version")),
            Some(highest) if version(highest) > version(declared) => newer.push(format!("{name} needs {highest}")),
            Some(_) => {}
        }
    }
    if !newer.is_empty() {
        return Err(format!("Info.plist says {declared}, but {}", newer.join(", ")));
    }
    Ok(format!("all {checked} programs and libraries run on {declared}"))
}

fn files_under(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let mut folders = vec![folder.to_path_buf()];
    let mut files = Vec::new();
    while let Some(next) = folders.pop() {
        for entry in fs::read_dir(&next).map_err(|error| format!("read {}: {error}", next.display()))? {
            let path = entry.map_err(|error| error.to_string())?.path();
            if path.is_dir() { folders.push(path) } else { files.push(path) }
        }
    }
    Ok(files)
}

fn user_folder_run(folder: &Path) -> Result<String, String> {
    let home = env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).ok_or("the home folder is not set")?;
    let name = home.file_name().and_then(|name| name.to_str()).ok_or("the home folder has no name")?;
    let parent = home.parent().and_then(Path::file_name).and_then(|parent| parent.to_str()).unwrap_or("");
    let needle = regex::bytes::Regex::new(&format!(r"{}[/\\]{}", regex::escape(parent), regex::escape(name))).map_err(|error| error.to_string())?;
    let overlap = parent.len() + name.len();
    let programs = program_folder(folder);
    let libraries = programs.parent().ok_or("the program folder has no parent")?.join("lib");
    let mut files = files_under(&programs)?;
    if libraries.is_dir() {
        files.extend(files_under(&libraries)?);
    }
    let mut naming = Vec::new();
    let mut bytes = Vec::with_capacity(64 * 1024 + overlap);
    for path in &files {
        let read = |error| format!("read {}: {error}", path.display());
        let file = fs::File::open(path).map_err(read)?;
        bytes.clear();
        while (&file).take(64 * 1024).read_to_end(&mut bytes).map_err(read)? != 0 {
            if needle.is_match(&bytes) {
                naming.push(path.strip_prefix(folder).unwrap_or(path).display().to_string());
                break;
            }
            bytes.drain(..bytes.len().saturating_sub(overlap));
        }
    }
    if !naming.is_empty() {
        return Err(format!("the user folder of this machine is named in {}", naming.join(", ")));
    }
    Ok(format!("none of {} program files names it", files.len()))
}

fn demos_run(folder: &Path, scratch: &Path) -> Result<String, String> {
    let demos = stock_folder(folder).join("demos");
    for file in [demos.join("stickhub/LICENSE.md"), license_folder(folder).join("KiCad-Demos.md"), license_folder(folder).join("LICENSE.CC-BY-SA-4.0")] {
        if !file.is_file() {
            return Err(format!("missing {}", file.display()));
        }
    }
    for name in DEMO_BOARDS {
        let project = demo_project_in(&demos, name).ok_or_else(|| format!("no project with its board in {}", demos.join(name).display()))?;
        if name == "pic_programmer" && project != demos.join("pic_programmer/pic_programmer.kicad_pro") {
            return Err(format!("unexpected project {}", project.display()));
        }
    }
    let copy = scratch.join("pic_programmer");
    copy_tree(&demos.join("pic_programmer"), &copy).map_err(io("copy the packaged PIC programmer"))?;
    query(folder, scratch, &[("open", json!({"path": copy.join("pic_programmer.kicad_pro")}))])?;
    Ok("both demo boards found, packaged pic_programmer opened".into())
}

// Forced by ngspice 47: it refuses `.probe alli` in a circuit with digital nodes, so the counter runs without the current probes.
const XSPICE_OPTIONS: u32 = spice::OPTION_DEFAULT_FLAGS & !spice::OPTION_SAVE_ALL_CURRENTS;

fn xspice_run(folder: &Path, scratch: &Path) -> Result<String, String> {
    let demo = PathBuf::from(env::var("KELVIN_REF").map_err(|_| "KELVIN_REF is not set")?).join("kicad/demos/simulation/up-down-counter");
    let copy = scratch.join("up-down-counter");
    copy_tree(&demo, &copy).map_err(io("copy the up-down counter"))?;
    let library = copy.join("state-machine-3b-count.lib");
    let text = fs::read_to_string(&library).map_err(io("read the counter library"))?;
    fs::write(&library, text.replace("state_file = \"", &format!("state_file = \"{}/", copy.to_string_lossy().replace('\\', "/")))).map_err(io("write the counter library"))?;
    let calls = [("open", json!({"path": copy.join("up-down-c.kicad_pro")})), ("sim_run", json!({"command": ".tran 100n 200u", "options": XSPICE_OPTIONS}))];
    let answers = query(folder, scratch, &calls)?;
    let reply = answers[1]["result"]["content"][0]["text"].as_str().unwrap_or("");
    let log = serde_json::from_str::<Value>(reply).ok().and_then(|value| value["log"].as_str().map(str::to_owned)).unwrap_or_default();
    if answers[1]["result"]["isError"] == true || !log.contains("xspice") || log.lines().any(|line| line.contains("MIF-ERROR") || line.trim() == "ERROR") {
        return Err(format!("the digital counter did not run on code models: {reply}"));
    }
    Ok(format!("a circuit of d_state, adc_bridge and dac_bridge code models ran ({} bytes of log)", log.len()))
}

fn archives_match_notes(dir: &Path) -> Result<(), String> {
    let (sizes, notes) = crate::readme_claims::release_documents(Path::new("."))?;
    let sums = fs::read_to_string(dir.join("SHA256SUMS")).map_err(io("read SHA256SUMS"))?;
    let records = crate::readme_claims::archive_records(&sizes, &notes)?;
    if sums.lines().count() != records.len() {
        return Err("SHA256SUMS must contain one line per release archive".into());
    }
    for (name, count, expected) in records {
        let mut archive = fs::File::open(dir.join(name)).map_err(|e| format!("{name}: {e}"))?;
        let mut digest = Sha256::new();
        let bytes = std::io::copy(&mut archive, &mut digest).map_err(|e| format!("{name}: {e}"))?;
        if bytes != count {
            return Err(format!("{name}: recorded {count} bytes, archive has {bytes}"));
        }
        let hash = format!("{:x}", digest.finalize());
        let line = format!("{hash}  {name}");
        if hash != expected || !sums.lines().any(|entry| entry == line) {
            return Err(format!("SHA-256 differs from the notes or SHA256SUMS: {line}"));
        }
        println!("{line}");
    }
    Ok(())
}

pub fn check(folder: &str, archives: Option<&str>) -> ExitCode {
    let root = PathBuf::from(folder);
    let folder = if cfg!(target_os = "macos") { root.clone() } else { root.join(layout::app_folder_name(env!("CARGO_PKG_VERSION"))) };
    if !cfg!(target_os = "macos") {
        if let Err(error) = check_root(&root) {
            eprintln!("package-check: {error}");
            return ExitCode::FAILURE;
        }
        let marker = fs::read_to_string(folder.join(kelvin_engine::update::PACKAGE_MARKER)).unwrap_or_default();
        let version = fs::read_to_string(folder.join("VERSION")).unwrap_or_default();
        if marker.trim() != kelvin_engine::update::BUNDLE_ID || version.trim() != env!("CARGO_PKG_VERSION") {
            eprintln!("package-check: {} lacks the package marker or the VERSION file that automatic updates need", folder.display());
            return ExitCode::FAILURE;
        }
        match kelvin_engine::update::unlisted_entries(&folder) {
            Ok(found) if found.is_empty() => {}
            Ok(found) => {
                eprintln!("package-check: {} holds files that KELVIN-FILES does not list, so an update would take them for a user's: {}", folder.display(), found.iter().take(5).cloned().collect::<Vec<_>>().join(", "));
                return ExitCode::FAILURE;
            }
            Err(error) => {
                eprintln!("package-check: the file list that automatic updates need is missing or unreadable: {error}");
                return ExitCode::FAILURE;
            }
        }
    }
    let stock = stock_folder(&folder);
    let film = stock.join(INTRO_FILM.0).join(INTRO_FILM.1);
    if !film.metadata().is_ok_and(|m| m.is_file() && m.len() > 0) {
        eprintln!("package-check: missing or empty {}", film.display());
        return ExitCode::FAILURE;
    }
    if let Some(dir) = archives {
        if let Err(error) = archives_match_notes(Path::new(dir)) {
            eprintln!("package-check: {error}");
            return ExitCode::FAILURE;
        }
    } else {
        println!("package-check: archive sizes and hashes unchecked. Use --archives DIR to finish G6.");
    }
    let scratch = env::temp_dir().join(format!("kelvin-package-check-{}", std::process::id()));
    if fs::create_dir_all(&scratch).is_err() {
        eprintln!("package-check: cannot create {}", scratch.display());
        return ExitCode::FAILURE;
    }
    let demo = kicad_ref().join("demos").join("simulation").join("rectifier");
    if copy_tree(&demo, &scratch.join("rectifier")).is_err() {
        eprintln!("package-check: cannot copy {}", demo.display());
        return ExitCode::FAILURE;
    }
    let project = scratch.join("rectifier").join("rectifier.kicad_pro");
    let calls = [
        ("open", json!({"path": project.to_string_lossy()})),
        ("library_list", json!({"kind": "symbol"})),
        ("library_list", json!({"kind": "footprint"})),
        ("sim_ngspice", json!({})),
        ("sim_run", json!({})),
        ("sim_run", json!({"command": ".op"})),
    ];
    let answers = query(&folder, &scratch, &calls);
    #[cfg(windows)]
    let bom = bom_script_run(&folder, &scratch);
    let demos = demos_run(&folder, &scratch);
    let models = model_export_run(&folder, &scratch);
    let xspice = xspice_run(&folder, &scratch);
    let pcbnew = pcbnew_run(&folder, &scratch);
    let _ = fs::remove_dir_all(&scratch);
    let answers = match answers {
        Ok(answers) => answers,
        Err(message) => {
            eprintln!("package-check: {message}");
            return ExitCode::FAILURE;
        }
    };
    let mut failed = false;
    for (subject, outcome) in [("system libraries", system_libraries_run(&folder)), ("macOS version", minimum_system_run(&folder)), ("user folder", user_folder_run(&folder)), ("demos", demos), ("xspice", xspice), ("pcbnew", pcbnew)] {
        match outcome {
            Ok(text) => println!("{subject}: {text}"),
            Err(message) => {
                println!("{subject}: failed: {message}");
                failed = true;
            }
        }
    }
    for ((name, _), answer) in calls.iter().zip(&answers) {
        let text = answer["result"]["content"][0]["text"].as_str().unwrap_or("");
        let error = answer["result"]["isError"] == true;
        let (verdict, ok) = match *name {
            "open" => ("opened", true),
            "sim_run" if error => ("failed", false),
            "sim_run" if text.contains("MIF-ERROR") => ("ran with MIF-ERROR", false),
            "sim_run" => ("ran", true),
            "sim_ngspice" if packaged_ngspice(&folder, text) => ("found in the package", true),
            "sim_ngspice" => ("not in the package", false),
            _ if text.replace('\\', "/").replace("//", "/").contains(&folder.to_string_lossy().replace('\\', "/")) => ("libraries in the package", true),
            _ => ("libraries not in the package", false),
        };
        println!("{name}: {verdict} ({} bytes){}", text.len(), if error { format!(": {answer}") } else { String::new() });
        failed |= !ok;
    }
    #[cfg(not(windows))]
    println!("bom script: skipped (Windows only)");
    #[cfg(windows)]
    match bom {
        Ok(text) => println!("bom script: ran with the python runtime of the package ({text})"),
        Err(message) => {
            println!("bom script: failed: {message}");
            failed = true;
        }
    }
    match models {
        Ok(text) => println!("3d models: {text}"),
        Err(message) => {
            println!("3d models: failed: {message}");
            failed = true;
        }
    }
    if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

#[cfg(test)]
#[test]
fn package_replies_follow_request_ids_and_reject_missing_duplicate_or_failed_opens() {
    let calls = [("open", Value::Null), ("library_list", Value::Null)];
    let init = json!({"id": 0, "result": {"protocolVersion": "2025-03-26"}});
    let open = json!({"id": 1, "result": {"content": [{"text": "rectifier"}]}});
    let list = json!({"id": 2, "result": {"content": [{"text": "Device"}]}});
    let read = |lines: String| replies(Vec::new(), lines.as_bytes(), &calls);
    assert_eq!(read(format!("{init}\n{open}\n{list}")).unwrap(), [open.clone(), list.clone()]);
    for bad in [
        format!("{init}\n{list}\n{open}"),
        format!("{init}\n{open}"),
        format!("{init}\n{open}\n{open}\n{list}"),
        format!("{init}\n{open}\n{list}\n{list}"),
        format!("{init}\n{}\n{list}", json!({"id": 1, "error": {"code": -32602}})),
        format!("{init}\n{}\n{list}", json!({"id": 1, "result": {"isError": true, "content": [{"text": "missing board"}]}})),
    ] {
        assert!(read(bad).is_err());
    }
}

#[cfg(test)]
#[test]
fn contract_a_package_takes_only_the_pcbnew_modules_it_imports() {
    let root = env::temp_dir().join(format!("kelvin-pcbnew-stage-{}", std::process::id()));
    let (source, target) = (root.join("source"), root.join("target"));
    fs::create_dir_all(source.join("__pycache__")).unwrap();
    fs::create_dir_all(&target).unwrap();
    let files = [
        ("__init__.py", "from . import plugins as _plugins, PCB_TABLE\nfrom ._a import *\n"),
        ("_a.py", "def f():\n    from . import _b  # late\n"),
        ("_b.py", ""),
        ("plugins.py", ""),
        ("_console.py", ""),
        ("_runner.py", ""),
        ("scratch.py", "/Users/someone\n"),
        ("__pycache__/_a.pyc", ""),
    ];
    for (name, text) in files {
        fs::write(source.join(name), text).unwrap();
    }
    fs::write(target.join("_stale.py"), "").unwrap();
    stage_pcbnew(&source, &target).unwrap();
    let mut staged: Vec<_> = fs::read_dir(&target).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    staged.sort();
    assert_eq!(staged, ["__init__.py", "_a.py", "_b.py", "_console.py", "_runner.py", "plugins.py"]);
    assert_eq!(pcbnew_files_match(&source, &target), Ok(6));
    fs::write(target.join("scratch.py"), "").unwrap();
    assert!(pcbnew_files_match(&source, &target).is_err());
    #[cfg(unix)]
    {
        fs::remove_file(source.join("_b.py")).unwrap();
        std::os::unix::fs::symlink(source.join("scratch.py"), source.join("_b.py")).unwrap();
        assert!(stage_pcbnew(&source, &target).is_err());
    }
    fs::remove_dir_all(&root).unwrap();
}

#[cfg(test)]
#[test]
fn contract_the_package_takes_ngspice_from_the_named_folder_before_the_install_and_finds_its_code_models() {
    let root = env::temp_dir().join(format!("kelvin-ngspice-stage-{}", std::process::id()));
    let (named, install) = (root.join("named"), root.join("install"));
    let write = |folder: &Path, models: bool| {
        fs::create_dir_all(folder).unwrap();
        fs::write(folder.join(NGSPICE_NAMES[0]), "").unwrap();
        if models {
            fs::create_dir_all(folder.join("ngspice")).unwrap();
            fs::write(folder.join("ngspice").join("spice2poly.cm"), "").unwrap();
        }
    };
    write(&install.join("lib"), true);
    write(&install.join("bin"), false);
    write(&install.join("lib/x86_64-linux-gnu"), false);
    assert_eq!(ngspice_files(&install, None).unwrap().1, Some(install.join("lib").join("ngspice")));
    write(&named, true);
    assert_eq!(ngspice_files(&install, Some(&named)), Some((named.join(NGSPICE_NAMES[0]), Some(named.join("ngspice")))));
    fs::remove_dir_all(named.join("ngspice")).unwrap();
    assert_eq!(ngspice_files(&install, Some(&named)), Some((named.join(NGSPICE_NAMES[0]), Some(install.join("lib").join("ngspice")))));
    fs::remove_file(named.join(NGSPICE_NAMES[0])).unwrap();
    assert_ne!(ngspice_files(&install, Some(&named)).unwrap().0.parent(), Some(named.as_path()));
    fs::remove_dir_all(&root).unwrap();
}
