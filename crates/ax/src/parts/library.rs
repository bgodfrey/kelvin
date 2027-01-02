use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use kelvin_engine::component_library::edit::{self, DraftSpec, Edit};
use kelvin_engine::component_library::registry;
use kelvin_engine::component_library::{Category, Component, ComponentLibrary, Status, changes, check, kicad};
use kelvin_engine::core::Engine;
use serde_json::{Value, json};

use crate::cli::Outcome;
use crate::cli::common::{ERR_ARGS, ERR_INVALID_INPUT_FILE, ERR_RC_VIOLATIONS};

pub const LIBRARY_USAGE: &str = "usage: kelvin parts library new DIR --name NAME [--category ID:TITLE[:FIELD,FIELD]]...
       kelvin parts library add DIR
       kelvin parts library remove NAME|DIR
       kelvin parts library list
       kelvin parts library check LIB
       kelvin parts library search LIB [WORDS] [--category C]
       kelvin parts library show LIB ID
       kelvin parts library draft LIB --spec FILE.json
       kelvin parts library draft LIB --from PROJECT --ref U3 --category C --id ID
       kelvin parts library category LIB --spec CATEGORY.json
       kelvin parts library edit LIB ID --spec FIELDS.json
       kelvin parts library references LIB ID --spec REFERENCES.json
       kelvin parts library reopen LIB ID...
       kelvin parts library approve LIB ID...
       kelvin parts library retire LIB ID...
       kelvin parts library changes LIB [--from REV]
       kelvin parts library export-kicad LIB OUT
       kelvin parts library compare PROJECT
       kelvin parts library bom PROJECT [--csv FILE]
LIB is a folder or a listed name. Each command takes --json.";

#[derive(Default)]
struct Args {
    words: Vec<String>,
    flags: BTreeMap<String, Vec<String>>,
    json: bool,
}

fn parse(command: &str, args: &[String]) -> Result<Args, String> {
    let mut out = Args::default();
    let mut at = 0;
    while at < args.len() {
        let word = &args[at];
        if word == "--json" {
            out.json = true;
            at += 1;
        } else if word.starts_with("--") {
            let allowed = match command {
                "new" => matches!(word.as_str(), "--name" | "--category"),
                "search" => word == "--category",
                "draft" => matches!(word.as_str(), "--spec" | "--from" | "--ref" | "--category" | "--id"),
                "category" | "edit" | "references" => word == "--spec",
                "changes" => word == "--from",
                "bom" => word == "--csv",
                _ => false,
            };
            if !allowed { return Err(format!("Unknown option {word} for {command}")); }
            let Some(value) = args.get(at + 1).filter(|value| !value.starts_with("--")) else {
                return Err(format!("{word} needs a value"));
            };
            let values = out.flags.entry(word.clone()).or_default();
            if !values.is_empty() && !(command == "new" && word == "--category") {
                return Err(format!("Use {word} only once"));
            }
            values.push(value.clone());
            at += 2;
        } else {
            out.words.push(word.clone());
            at += 1;
        }
    }
    Ok(out)
}

fn one<'a>(args: &'a Args, name: &str) -> Option<&'a str> {
    args.flags.get(name)?.first().map(String::as_str)
}

fn fail(error: impl ToString) -> Outcome {
    Outcome::failed(ERR_INVALID_INPUT_FILE, error.to_string())
}

fn json(value: &impl serde::Serialize) -> Outcome {
    Outcome::said(serde_json::to_string_pretty(value).expect("plain data serialises") + "\n")
}

fn open(word: &str) -> Result<ComponentLibrary, Outcome> {
    registry::resolve(word).map_err(fail)
}

fn component_json(component: &Component) -> Value {
    json!({
        "id":component.id,"category":component.category,"status":component.status.to_string(),"value":component.value,"description":component.description,
        "symbol":component.symbol,"footprint":component.footprint,"datasheet":component.datasheet,"fields":component.fields,
        "references":component.references.iter().map(|reference| json!({"manufacturer":reference.manufacturer,"mpn":reference.mpn,"suppliers":reference.suppliers.iter().map(|supplier| json!({"supplier":supplier.supplier,"sku":supplier.sku,"url":supplier.url})).collect::<Vec<_>>()})).collect::<Vec<_>>()
    })
}

fn categories(values: &[String]) -> Result<Vec<Category>, String> {
    values.iter().map(|text| {
        let mut parts = text.splitn(3, ':');
        let id = parts.next().unwrap_or_default().to_string();
        let title = parts.next().ok_or_else(|| format!("--category {text:?} is ID:TITLE[:FIELD,FIELD]"))?.to_string();
        let fields = parts.next().map(|fields| fields.split(',').filter(|field| !field.is_empty()).map(str::to_string).collect()).unwrap_or_default();
        Ok(Category { id, title, fields })
    }).collect()
}

fn library_new(args: &Args) -> Outcome {
    let Some(dir) = args.words.first() else { return Outcome::failed(ERR_ARGS, format!("new needs DIR\n{LIBRARY_USAGE}")) };
    let Some(name) = one(args, "--name") else { return Outcome::failed(ERR_ARGS, format!("new needs --name NAME\n{LIBRARY_USAGE}")) };
    let categories = match categories(args.flags.get("--category").unwrap_or(&Vec::new())) {
        Ok(categories) => categories,
        Err(message) => return Outcome::failed(ERR_ARGS, message),
    };
    match registry::create(Path::new(dir), name, &categories) {
        Ok(()) if args.json => json(&json!({"created":dir,"name":name})),
        Ok(()) => Outcome::said(format!("created {name} in {dir}\n")),
        Err(error) => fail(error),
    }
}

fn library_add(args: &Args) -> Outcome {
    let Some(dir) = args.words.first() else { return Outcome::failed(ERR_ARGS, format!("add needs DIR\n{LIBRARY_USAGE}")) };
    match registry::add(Path::new(dir)) {
        Ok(()) if args.json => json(&json!({"added":std::path::absolute(dir).unwrap_or_else(|_| PathBuf::from(dir))})),
        Ok(()) => Outcome::said(format!("added {dir}\n")),
        Err(error) => fail(error),
    }
}

fn library_remove(args: &Args) -> Outcome {
    let Some(name) = args.words.first() else { return Outcome::failed(ERR_ARGS, format!("remove needs NAME|DIR\n{LIBRARY_USAGE}")) };
    match registry::remove(name) {
        Ok(path) if args.json => json(&json!({"removed":path})),
        Ok(path) => Outcome::said(format!("removed {}\n", path.display())),
        Err(error) => fail(error),
    }
}

fn library_list(args: &Args) -> Outcome {
    match registry::listed() {
        Ok(libraries) if args.json => json(&libraries.iter().map(|library| json!({"name":library.name,"path":library.path,"components":library.components.len(),"categories":library.categories.len()})).collect::<Vec<_>>()),
        Ok(libraries) => {
            let mut text = String::new();
            for library in libraries {
                let _ = writeln!(text, "{}  {} components  {}", library.name, library.components.len(), library.path.display());
            }
            Outcome::said(text)
        }
        Err(error) => fail(error),
    }
}

fn library_check(args: &Args) -> Outcome {
    let Some(word) = args.words.first() else { return Outcome::failed(ERR_ARGS, format!("check needs LIB\n{LIBRARY_USAGE}")) };
    let library = match open(word) {
        Ok(library) => library,
        Err(outcome) => return outcome,
    };
    let problems = check::check(&library);
    if args.json {
        let mut outcome = json(&problems);
        outcome.code = if problems.is_empty() { 0 } else { ERR_RC_VIOLATIONS };
        outcome
    } else {
        let mut text = String::new();
        for problem in &problems {
            let _ = writeln!(text, "{}:{}: {}: {}", problem.file.display(), problem.line, problem.component, problem.message);
        }
        if problems.is_empty() {
            text.push_str("PASS\n");
        }
        Outcome { code: if problems.is_empty() { 0 } else { ERR_RC_VIOLATIONS }, stdout: text, stderr: String::new(), jobset_log: Vec::new() }
    }
}

fn library_search(args: &Args) -> Outcome {
    let Some(word) = args.words.first() else { return Outcome::failed(ERR_ARGS, format!("search needs LIB\n{LIBRARY_USAGE}")) };
    let library = match open(word) {
        Ok(library) => library,
        Err(outcome) => return outcome,
    };
    let category = one(args, "--category");
    let words = args.words.iter().skip(1).map(|word| word.to_ascii_lowercase()).collect::<Vec<_>>();
    let rows = library.components.iter().filter(|component| {
        category.is_none_or(|category| category == component.category) && words.iter().all(|word| {
            format!("{} {} {} {} {}", component.id, component.value, component.description, component.category, component.references.iter().map(|reference| reference.mpn.as_str()).collect::<Vec<_>>().join(" ")).to_ascii_lowercase().contains(word)
        })
    }).collect::<Vec<_>>();
    if args.json {
        return json(&rows.iter().map(|component| component_json(component)).collect::<Vec<_>>());
    }
    let mut text = String::new();
    for component in rows {
        let reference = component.preferred().map(|reference| format!(" {} {}", reference.manufacturer, reference.mpn)).unwrap_or_default();
        let _ = writeln!(text, "{:<12} {:<10} {:<18}{}  {}", component.id, component.status.to_string(), component.value, reference, component.description);
    }
    Outcome::said(text)
}

fn library_show(args: &Args) -> Outcome {
    if args.words.len() != 2 {
        return Outcome::failed(ERR_ARGS, format!("show needs LIB ID\n{LIBRARY_USAGE}"));
    }
    let library = match open(&args.words[0]) {
        Ok(library) => library,
        Err(outcome) => return outcome,
    };
    let Some(component) = library.component(&args.words[1]) else { return fail(format!("library {} has no component {:?}", library.name, args.words[1])) };
    if args.json {
        return json(&component_json(component));
    }
    let mut text = format!("{}  {}  {}\n  symbol    {}\n  footprint {}\n", component.id, component.status, component.value, component.symbol, component.footprint);
    if !component.description.is_empty() {
        let _ = writeln!(text, "  {}", component.description);
    }
    for (name, value) in &component.fields {
        if !value.is_empty() {
            let _ = writeln!(text, "  {name}: {value}");
        }
    }
    for reference in &component.references {
        let _ = writeln!(text, "  reference {} {}", reference.manufacturer, reference.mpn);
        for supplier in &reference.suppliers {
            let _ = writeln!(text, "    {} {} {}", supplier.supplier, supplier.sku, supplier.url);
        }
    }
    Outcome::said(text)
}

fn commit_edit(library: &ComponentLibrary, edit: Edit) -> Result<Vec<PathBuf>, kelvin_engine::component_library::LibraryError> {
    let writes = edit::plan(library, edit)?;
    let receipt = edit::commit(library, writes)?;
    Ok(receipt.writes.into_iter().map(|write| write.path).collect())
}

fn library_draft(args: &Args) -> Outcome {
    let Some(word) = args.words.first() else { return Outcome::failed(ERR_ARGS, format!("draft needs LIB\n{LIBRARY_USAGE}")) };
    let library = match open(word) {
        Ok(library) => library,
        Err(outcome) => return outcome,
    };
    let spec: DraftSpec = match (one(args, "--spec"), one(args, "--from")) {
        (Some(path), None) => {
            let text = match std::fs::read_to_string(path) {
                Ok(text) => text,
                Err(error) => return fail(format!("{path}: {error}")),
            };
            match serde_json::from_str(&text) {
                Ok(spec) => spec,
                Err(error) => return fail(format!("{path}: {error}")),
            }
        }
        (None, Some(project)) => {
            let (Some(reference), Some(category), Some(id)) = (one(args, "--ref"), one(args, "--category"), one(args, "--id")) else {
                return Outcome::failed(ERR_ARGS, "Supply --ref, --category and --id with --from");
            };
            let Some(category) = library.category(category) else { return fail(format!("Unknown category {category}")) };
            let engine = match engine(project) {
                Ok(engine) => engine,
                Err(outcome) => return outcome,
            };
            match engine.component_draft(reference, category, id) {
                Ok(spec) => spec,
                Err(error) => return fail(error),
            }
        }
        _ => return Outcome::failed(ERR_ARGS, "Choose either --spec FILE.json or --from PROJECT"),
    };
    match commit_edit(&library, Edit::AddDraft(spec.clone())) {
        Ok(paths) if args.json => json(&json!({"draft":spec.id,"written":paths})),
        Ok(paths) => Outcome::said(format!("draft {} written ({} files)\n", spec.id, paths.len())),
        Err(error) => fail(error),
    }
}

fn edit_library(args: &Args, command: &str) -> Outcome {
    let Some(path) = one(args, "--spec") else { return Outcome::failed(ERR_ARGS, LIBRARY_USAGE) };
    let library = match open(&args.words[0]) {
        Ok(library) => library,
        Err(outcome) => return outcome,
    };
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => return fail(format!("{path}: {error}")),
    };
    let edit = match command {
        "category" => serde_json::from_slice(&bytes).map(Edit::AddCategory),
        "references" => serde_json::from_slice(&bytes).map(|references| Edit::SetReferences { id: args.words[1].clone(), references }),
        _ => serde_json::from_slice(&bytes).map(|values| Edit::SetCells { id: args.words[1].clone(), values }),
    };
    let edit = match edit {
        Ok(edit) => edit,
        Err(error) => return fail(format!("{path}: {error}")),
    };
    match commit_edit(&library, edit) {
        Ok(files) if args.json => json(&json!({"written":files})),
        Ok(files) => Outcome::said(format!("Updated {} files\n", files.len())),
        Err(error) => fail(error),
    }
}

fn status_edit(args: &Args, status: Status) -> Outcome {
    if args.words.len() < 2 {
        return Outcome::failed(ERR_ARGS, format!("a status edit needs LIB ID...\n{LIBRARY_USAGE}"));
    }
    let library = match open(&args.words[0]) {
        Ok(library) => library,
        Err(outcome) => return outcome,
    };
    let writes = match edit::plan(&library, Edit::SetStatus { ids: args.words[1..].to_vec(), status }) {
        Ok(writes) => writes,
        Err(error) => return fail(error),
    };
    match edit::commit(&library, writes) {
        Ok(receipt) if args.json => json(&json!({"status":status.to_string(),"components":args.words[1..],"written":receipt.writes.iter().map(|write| write.path.clone()).collect::<Vec<_>>()})),
        Ok(receipt) => Outcome::said(format!("{} {} components ({} files)\n", status, args.words.len() - 1, receipt.writes.len())),
        Err(error) => fail(error),
    }
}

fn old_checkout(library: &ComponentLibrary, revision: &str) -> Result<ComponentLibrary, String> {
    let git = kelvin_engine::vcs::Git::new(&library.path);
    let run = |args: &[&str]| git.run(args).map_err(|error| error.to_string());
    let commit = run(&["rev-parse", "--verify", "--end-of-options", &format!("{revision}^{{commit}}")])?;
    let names = run(&["ls-tree", "-rz", "--name-only", commit.trim(), "--", "library.json", "parts"])?;
    let dir = std::env::temp_dir().join(format!("kelvin-library-{}", kelvin_engine::kiid::Kiid::random()));
    std::fs::create_dir(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let read = || {
        for name in names.split_terminator('\0') {
            if name != "library.json" && !name.ends_with(".csv") { continue; }
            if Path::new(name).components().any(|part| !matches!(part, std::path::Component::Normal(_))) {
                return Err(format!("Invalid library path {name:?}"));
            }
            let source = format!("{}:./{name}", commit.trim());
            let data = run(&["cat-file", "blob", &source])?;
            let out = dir.join(name);
            if let Some(parent) = out.parent() {
                std::fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
            }
            std::fs::write(&out, data).map_err(|error| format!("{}: {error}", out.display()))?;
        }
        ComponentLibrary::open(&dir).map_err(|error| error.to_string())
    };
    let result = read();
    std::fs::remove_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    result
}

fn library_changes(args: &Args) -> Outcome {
    let Some(word) = args.words.first() else { return Outcome::failed(ERR_ARGS, format!("changes needs LIB\n{LIBRARY_USAGE}")) };
    let library = match open(word) {
        Ok(library) => library,
        Err(outcome) => return outcome,
    };
    let revision = one(args, "--from").unwrap_or("HEAD");
    let old = match old_checkout(&library, revision) {
        Ok(old) => old,
        Err(message) => return fail(message),
    };
    let rows = changes::changes(&old, &library);
    if args.json {
        json(&rows)
    } else {
        let mut text = String::new();
        for row in &rows {
            let _ = writeln!(text, "{} {}", row.state, row.id);
            for change in &row.changes {
                let _ = writeln!(text, "  {}: {:?} -> {:?}", change.field, change.old, change.new);
            }
        }
        Outcome::said(text)
    }
}

fn library_export(args: &Args) -> Outcome {
    if args.words.len() != 2 {
        return Outcome::failed(ERR_ARGS, format!("export-kicad needs LIB OUT\n{LIBRARY_USAGE}"));
    }
    let library = match open(&args.words[0]) {
        Ok(library) => library,
        Err(outcome) => return outcome,
    };
    match kicad::export(&library, Path::new(&args.words[1])) {
        Ok(report) if args.json => json(&report),
        Ok(report) => Outcome::said(format!("wrote {} and {} ({} components)\n", report.database.display(), report.sqlite.display(), report.components)),
        Err(error) => fail(error),
    }
}

fn engine(project: &str) -> Result<Engine, Outcome> {
    Engine::open(Path::new(project)).map_err(|error| Outcome::failed(ERR_INVALID_INPUT_FILE, format!("{project}: {error}")))
}

fn library_compare(args: &Args) -> Outcome {
    let Some(project) = args.words.first() else { return Outcome::failed(ERR_ARGS, format!("compare needs PROJECT\n{LIBRARY_USAGE}")) };
    let engine = match engine(project) {
        Ok(engine) => engine,
        Err(outcome) => return outcome,
    };
    let value = match engine.query("component.differences", &json!({})) {
        Ok(value) => value,
        Err(error) => return fail(error),
    };
    let findings = value["symbols"].as_array().is_some_and(|rows| rows.iter().any(|row| row["state"] != "current")) || value["not_linked"].as_array().is_some_and(|rows| !rows.is_empty());
    let mut outcome = if args.json {
        json(&value)
    } else {
        let mut text = String::new();
        for row in value["symbols"].as_array().into_iter().flatten() {
            if row["state"] != "current" {
                let _ = writeln!(text, "{} {} {} {}", row["reference"].as_str().unwrap_or_default(), row["state"].as_str().unwrap_or_default(), row["library"].as_str().unwrap_or_default(), row["component"].as_str().unwrap_or_default());
                for change in row["changes"].as_array().into_iter().flatten() {
                    let _ = writeln!(text, "  {}: {:?} -> {:?}", change["field"].as_str().unwrap_or_default(), change["old"].as_str().unwrap_or_default(), change["new"].as_str().unwrap_or_default());
                }
            }
        }
        for reference in value["not_linked"].as_array().into_iter().flatten() {
            let _ = writeln!(text, "{} not linked", reference.as_str().unwrap_or_default());
        }
        if text.is_empty() {
            text.push_str("PASS\n");
        }
        Outcome::said(text)
    };
    outcome.code = if findings { ERR_RC_VIOLATIONS } else { 0 };
    outcome
}

fn csv_cell(text: &str) -> String {
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_string()
    }
}

fn library_bom(args: &Args) -> Outcome {
    let Some(project) = args.words.first() else { return Outcome::failed(ERR_ARGS, format!("bom needs PROJECT\n{LIBRARY_USAGE}")) };
    let engine = match engine(project) {
        Ok(engine) => engine,
        Err(outcome) => return outcome,
    };
    let value = match engine.query("component.bom", &json!({})) {
        Ok(value) => value,
        Err(error) => return fail(error),
    };
    if let Some(file) = one(args, "--csv") {
        let mut text = String::from("Reference,Quantity,Value,Footprint,Manufacturer,MPN,Supplier,SKU,Component\n");
        for row in value["rows"].as_array().into_iter().flatten() {
            let references = row["references"].as_array().into_iter().flatten().filter_map(|reference| reference.as_str()).collect::<Vec<_>>().join(" ");
            let cells = [references, row["quantity"].to_string(), row["value"].as_str().unwrap_or_default().to_string(), row["footprint"].as_str().unwrap_or_default().to_string(), row["manufacturer"].as_str().unwrap_or_default().to_string(), row["mpn"].as_str().unwrap_or_default().to_string(), row["supplier"].as_str().unwrap_or_default().to_string(), row["sku"].as_str().unwrap_or_default().to_string(), row["component"].as_str().unwrap_or_default().to_string()];
            text.push_str(&cells.iter().map(|cell| csv_cell(cell)).collect::<Vec<_>>().join(","));
            text.push('\n');
        }
        if let Err(error) = std::fs::File::create_new(file).and_then(|mut out| out.write_all(text.as_bytes())) {
            return fail(format!("{file}: {error}"));
        }
    }
    if args.json {
        json(&value)
    } else {
        let mut text = String::new();
        for row in value["rows"].as_array().into_iter().flatten() {
            let references = row["references"].as_array().into_iter().flatten().filter_map(|reference| reference.as_str()).collect::<Vec<_>>().join(" ");
            let _ = writeln!(text, "{}x {}  {}  {}  {}", row["quantity"], references, row["value"].as_str().unwrap_or_default(), row["mpn"].as_str().unwrap_or_default(), row["component"].as_str().unwrap_or_default());
        }
        Outcome::said(text)
    }
}

pub fn run(args: &[String]) -> Outcome {
    if args.first().is_some_and(|word| word == "--help" || word == "-h") {
        return Outcome::said(format!("{LIBRARY_USAGE}\n"));
    }
    let Some((command, rest)) = args.split_first() else { return Outcome::failed(ERR_ARGS, LIBRARY_USAGE) };
    let parsed = match parse(command, rest) {
        Ok(parsed) => parsed,
        Err(message) => return Outcome::failed(ERR_ARGS, format!("{message}\n{LIBRARY_USAGE}")),
    };
    let count = parsed.words.len();
    let valid = match command.as_str() {
        "list" => count == 0,
        "edit" | "references" | "show" | "export-kicad" => count == 2,
        "approve" | "retire" | "reopen" => count >= 2,
        "search" => count >= 1,
        "draft" if parsed.flags.contains_key("--spec") => count == 1 && parsed.flags.len() == 1,
        _ => count == 1,
    };
    if !valid {
        return Outcome::failed(ERR_ARGS, LIBRARY_USAGE);
    }
    match command.as_str() {
        "category" | "edit" | "references" => edit_library(&parsed, command),
        "reopen" => status_edit(&parsed, Status::Draft),
        "new" => library_new(&parsed),
        "add" => library_add(&parsed),
        "remove" => library_remove(&parsed),
        "list" => library_list(&parsed),
        "check" => library_check(&parsed),
        "search" => library_search(&parsed),
        "show" => library_show(&parsed),
        "draft" => library_draft(&parsed),
        "approve" => status_edit(&parsed, Status::Approved),
        "retire" => status_edit(&parsed, Status::Retired),
        "changes" => library_changes(&parsed),
        "export-kicad" => library_export(&parsed),
        "compare" => library_compare(&parsed),
        "bom" => library_bom(&parsed),
        other => Outcome::failed(ERR_ARGS, format!("unknown parts library command {other}\n{LIBRARY_USAGE}")),
    }
}
