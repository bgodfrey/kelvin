use std::path::{Path, PathBuf};

use kelvin_engine::vcs::three_way::{Side, Take, errors_neither_had, is_design_file, merge_texts, refilled};
use kelvin_engine::vcs::{Git, Repo};

use crate::cli::Outcome;

pub const USAGE: &str = "usage: kelvin merge BASE OURS THEIRS -o OUT [--take ours|theirs] [--no-check]
       kelvin merge --install [FOLDER] [--yes]

Joins two people's changes to a board, schematic, symbol or footprint file, item by item.
Exit code 0: joined. 1: you both changed the same items; OUT holds your version of those and the rest joined.
2: nothing was written.
--install makes git use this for merges in one repository. Without --yes it only shows what it would change.";

const ATTRIBUTES: [&str; 4] = ["*.kicad_pcb merge=kelvin", "*.kicad_sch merge=kelvin", "*.kicad_sym merge=kelvin", "*.kicad_mod merge=kelvin"];

struct Asked {
    files: Vec<PathBuf>,
    out: PathBuf,
    name: PathBuf,
    shown: PathBuf,
    take: Take,
    check: bool,
}

fn asked(args: &[String]) -> Result<Asked, String> {
    let (mut files, mut out, mut name, mut take, mut check) = (Vec::new(), None, None, Take::default(), true);
    let mut rest = args.iter();
    while let Some(word) = rest.next() {
        let mut value = || rest.next().ok_or_else(|| format!("{word} needs a value\n{USAGE}"));
        match word.as_str() {
            "-o" | "--output" => out = Some(PathBuf::from(value()?)),
            "--path" => name = Some(PathBuf::from(value()?)),
            "--take" => {
                take = Take::all(match value()?.as_str() {
                    "ours" => Side::Ours,
                    "theirs" => Side::Theirs,
                    other => return Err(format!("--take is ours or theirs, not {other}")),
                })
            }
            "--no-check" => check = false,
            flag if flag.starts_with('-') => return Err(format!("unknown option {flag}\n{USAGE}")),
            file => files.push(PathBuf::from(file)),
        }
    }
    if files.len() != 3 {
        return Err(USAGE.to_owned());
    }
    let out = out.ok_or_else(|| USAGE.to_owned())?;
    let shown = name.clone().unwrap_or_else(|| out.clone());
    let name = name.unwrap_or_else(|| if is_design_file(&files[1]) { files[1].clone() } else { out.clone() });
    if !is_design_file(&name) {
        return Err(format!("{} is not a .kicad_pcb, .kicad_sch, .kicad_sym or .kicad_mod file. Name its real path with --path.", name.display()));
    }
    Ok(Asked { files, out, name, shown, take, check })
}

fn join(asked: &Asked) -> Result<(i32, String), String> {
    let read = |path: &Path| std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()));
    let (base, ours, theirs) = (read(&asked.files[0])?, read(&asked.files[1])?, read(&asked.files[2])?);
    let joined = merge_texts(&asked.name, &base, &ours, &theirs, &asked.take)?;
    let mut text = joined.text.clone();
    let mut said = String::new();
    let beside = asked.name.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new(".")).is_dir();
    if beside && asked.name.extension().is_some_and(|extension| extension == "kicad_pcb") && text != ours && text != theirs {
        match refilled(&asked.name, &text) {
            Ok(filled) => text = filled,
            Err(error) => said.push_str(&format!("The zones were not filled, fill them before you make the board: {error}\n")),
        }
    }
    kelvin_engine::atomic_file::write_text(&asked.out, &text).map_err(|error| format!("{}: {error}", asked.out.display()))?;
    let open: Vec<String> = joined.open_clashes().map(|clash| format!("  {}", clash.summary())).collect();
    if asked.check && beside && text != ours && text != theirs {
        match errors_neither_had(&asked.name, &asked.out, &ours, &theirs) {
            Ok(found) => said.extend(found.iter().map(|error| format!("New error, in neither version: {error}\n"))),
            Err(error) => said.push_str(&format!("The joined file was not checked: {error}\n")),
        }
    }
    if open.is_empty() {
        said.push_str(&format!("Joined {}.\n", asked.shown.display()));
        return Ok((0, said));
    }
    said.push_str(&format!("You both changed these, {} has your version of them:\n{}\n", asked.shown.display(), open.join("\n")));
    said.push_str("Run again with --take ours or --take theirs, or choose one by one in Kelvin.\n");
    Ok((1, said))
}

fn install(args: &[String]) -> Result<(i32, String), String> {
    if kelvin_engine::flatpak::running() {
        return Err("Flatpak keeps this command in its sandbox, where git on this computer cannot start it. Nothing was changed.".to_owned());
    }
    let yes = args.iter().any(|word| word == "--yes");
    let folders: Vec<&String> = args.iter().filter(|word| *word != "--yes").collect();
    if folders.len() > 1 {
        return Err(USAGE.to_owned());
    }
    let folder = folders.first().map_or(".", |folder| folder.as_str());
    let repo = Repo::discover(Path::new(folder)).map_err(|error| error.to_string())?;
    let git: &Git = repo.git();
    let found = git.run(&["rev-parse", "--git-path", "info/attributes"]).map_err(|error| error.to_string())?;
    let attributes = repo.workdir().join(found.trim());
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    let program = kelvin_engine::update::stable_cli(&program).to_string_lossy().replace('\\', "/").replace('\'', "'\\''");
    let driver = format!("'{program}' merge %O %A %B -o %A --path %P");
    let present = std::fs::read_to_string(&attributes).unwrap_or_default();
    let missing: Vec<&str> = ATTRIBUTES.into_iter().filter(|line| !present.lines().any(|held| held == *line)).collect();
    let mut said = format!("In {}:\n  git config merge.kelvin.name \"Kelvin design merge\"\n  git config merge.kelvin.driver \"{driver}\"\n", repo.workdir().display());
    said.extend(missing.iter().map(|line| format!("  add to {}: {line}\n", attributes.display())));
    if !yes {
        said.push_str("Nothing changed yet. Run again with --yes to do this.\n");
        return Ok((0, said));
    }
    for (key, value) in [("merge.kelvin.name", "Kelvin design merge"), ("merge.kelvin.driver", driver.as_str())] {
        git.run(&["config", "--local", key, value]).map_err(|error| error.to_string())?;
    }
    if !missing.is_empty() {
        let mut text = present.clone();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.extend(missing.iter().map(|line| format!("{line}\n")));
        if let Some(folder) = attributes.parent() {
            std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
        }
        kelvin_engine::atomic_file::write_text(&attributes, &text).map_err(|error| format!("{}: {error}", attributes.display()))?;
    }
    said.push_str("Done. git merge and git pull now join design files in this repository.\n");
    Ok((0, said))
}

pub fn run(args: &[String]) -> Outcome {
    let result = match args.split_first() {
        Some((first, rest)) if first == "--install" => install(rest),
        _ => asked(args).and_then(|asked| join(&asked)),
    };
    match result {
        Ok((code, stdout)) => Outcome { code, ..Outcome::said(stdout) },
        Err(message) => Outcome::failed(2, message),
    }
}
