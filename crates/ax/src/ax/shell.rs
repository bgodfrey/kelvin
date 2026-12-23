use std::path::{Path, PathBuf};

use kelvin_engine::ax::{AxError, Fault, nm_of, toon};
use kelvin_engine::core::Engine;
use serde::Serialize;
use serde_json::{Map, Value, json};

use super::{Format, Out, Reply, Syntax, Views, call, diff, xray};

macro_rules! say {
    ($($text:tt)*) => {{
        use std::io::Write;
        let _ = writeln!(std::io::stdout().lock(), $($text)*);
    }};
}

macro_rules! complain {
    ($($text:tt)*) => {{
        use std::io::Write;
        let _ = writeln!(std::io::stderr().lock(), $($text)*);
    }};
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Flag {
    Object,
    Text,
    Number,
    Integer,
    List,
    Box,
    Place,
    Switch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Operand {
    None,
    Name(&'static str),
    Versions,
}

pub(super) struct Command {
    pub(super) name: &'static str,
    pub(super) tool: &'static str,
    pub(super) operand: Operand,
    pub(super) flags: &'static [(&'static str, Flag)],
    pub(super) what: &'static str,
}

pub(super) const COMMANDS: [Command; 10] = [
    Command { name: "search", tool: "search", operand: Operand::Name("query"), flags: &[("detail", Flag::Switch), ("prose", Flag::Switch), ("limit", Flag::Integer), ("from", Flag::Integer)], what: "look up a task or semicolon-separated API names without opening a project" },
    Command { name: "query", tool: "query", operand: Operand::Name("name"), flags: &[("args", Flag::Object), ("limit", Flag::Integer), ("from", Flag::Integer)], what: "read design data, e.g. setup --args '{\"page\":\"constraints\"}'. Text shows active stackup layers. Use --limit or --json for raw pages." },
    Command { name: "summary", tool: "summary", operand: Operand::None, flags: &[], what: "board size, layers, counts, unrouted connections, DRC and ERC totals, sheets" },
    Command { name: "inspect", tool: "summary", operand: Operand::Name("of"), flags: &[], what: "one part (U1), pad (U1.3), net (GND) or symbol in detail" },
    Command {
        name: "find",
        tool: "find",
        operand: Operand::None,
        flags: &[
            ("kind", Flag::Text),
            ("ref", Flag::Text),
            ("value", Flag::Text),
            ("name", Flag::Text),
            ("text", Flag::Text),
            ("field", Flag::Text),
            ("net", Flag::Text),
            ("layer", Flag::Text),
            ("near", Flag::Place),
            ("radius", Flag::Number),
            ("box", Flag::Box),
            ("fields", Flag::List),
            ("limit", Flag::Integer),
            ("from", Flag::Integer),
        ],
        what: "filter items by kind, field, text, net or position. Use --fields for columns and --from for the next page",
    },
    Command {
        name: "check",
        tool: "check",
        operand: Operand::None,
        flags: &[("erc", Flag::Switch), ("box", Flag::Box), ("near", Flag::Place), ("radius", Flag::Number), ("parts", Flag::List), ("per-rule", Flag::Integer), ("from", Flag::Integer), ("fail-on", Flag::Text)],
        what: "DRC on the board, a box, an area around a target or named parts; ERC with --erc",
    },
    Command {
        name: "review",
        tool: "review",
        operand: Operand::None,
        flags: &[("checks", Flag::List), ("per-rule", Flag::Integer), ("from", Flag::Integer), ("box", Flag::Box), ("pin", Flag::Switch), ("fail-on", Flag::Text)],
        what: "design review: power rails, decoupling, crystals, diff pairs, thermal reliefs; --pin drops review pins",
    },
    Command {
        name: "render",
        tool: "render",
        operand: Operand::None,
        flags: &[("view", Flag::Text), ("focus", Flag::Text), ("side", Flag::Text), ("layers", Flag::List), ("of", Flag::Text), ("violation", Flag::Integer), ("finding", Flag::Text), ("box", Flag::Box), ("sheet", Flag::Text), ("annotate", Flag::List), ("size", Flag::Integer), ("out", Flag::Text)],
        what: "a PNG of the board or a sheet, cropped and annotated; --out names the file",
    },
    Command {
        name: "diff",
        tool: "diff",
        operand: Operand::Versions,
        flags: &[("view", Flag::Text), ("limit", Flag::Integer), ("out", Flag::Text), ("theme", Flag::Text), ("crops", Flag::Integer)],
        what: "what changed since HEAD, or between revisions or files: the items added, removed, moved and changed, and an annotated before/after PNG of each changed document",
    },
    xray::COMMAND,
];

const COMMON: &str = "--project PATH, --json";
const DEFAULT_PICTURE: &str = "kelvin-render.png";
const NOT_CHECKED: i32 = 3;
const TYPES_NOTE: &str = "Use `kelvin ax search NAME` for a single call. For editor support save the output of `kelvin plugin api` as kelvin.d.ts and of `kelvin plugin api --operations` as kelvin-operations.d.ts in the same folder.";

pub fn run(argv: &[String]) -> i32 {
    let json = argv.iter().any(|word| word == "--json");
    let out = Out { format: if json { Format::Json } else { Format::Toon }, syntax: Syntax::Shell };
    let words;
    let argv = if json {
        words = argv.iter().filter(|word| *word != "--json").cloned().collect::<Vec<_>>();
        words.as_slice()
    } else {
        argv
    };
    if argv.first().is_some_and(|word| matches!(word.as_str(), "--help" | "-h" | "help")) {
        say!("{}", out.text(&home(), &[]));
        return 0;
    }
    if argv.first().is_some_and(|word| word == "setup") {
        return setup(&argv[1..], out);
    }
    let (verb, rest) = match argv.first() {
        Some(verb) if !verb.starts_with("--") => (Some(verb.as_str()), &argv[1..]),
        _ => (None, argv),
    };
    let command = match verb {
        None => None,
        Some(verb) => match COMMANDS.iter().find(|command| command.name == verb) {
            Some(command) => Some(command),
            None => return usage(&format!("unknown command `{verb}`"), None, out),
        },
    };
    if rest.iter().any(|word| matches!(word.as_str(), "--help" | "-h")) && let Some(command) = command {
        let help = command_help(command);
        match out.format {
            Format::Json => say!("{}", json!({"usage": help, "what": command.what})),
            Format::Toon => say!("{help}\n{}", command.what),
        }
        return 0;
    }
    let mut parsed = match parse_flags(command, rest) {
        Ok(parsed) => parsed,
        Err(message) => return usage(&message, command, out),
    };
    parsed.json = json;
    if command.is_some_and(|command| command.operand == Operand::Versions) {
        return compare_versions(parsed, out);
    }
    if command.is_some_and(|command| command.name == xray::COMMAND.name) {
        return match xray::answer(&parsed.args, parsed.project.as_deref(), out) {
            Ok(text) => { say!("{text}"); 0 }
            Err(error) => { complain!("{}", out.error(&error)); 1 }
        };
    }
    let fail_on = match parsed.args.remove("fail_on") {
        None => "never".to_owned(),
        Some(Value::String(mode)) if matches!(mode.as_str(), "error" | "warning" | "never") => mode,
        Some(other) => return usage(&format!("--fail-on takes error, warning or never, not {other}"), command, out),
    };
    if verb == Some("search") {
        if parsed.json {
            parsed.args.insert("format".into(), json!("json"));
        }
        return match call(None, &mut Views::default(), &crate::codemode::docs(), "search", Value::Object(parsed.args), Syntax::Shell) {
            Ok(reply) => { say!("{}", reply.text); 0 }
            Err(text) => { complain!("{text}"); 1 }
        };
    }
    let mut engine = match open(parsed.project.as_deref()) {
        Ok(engine) => engine,
        Err(error) if command.is_none() => {
            say!("{}", out.text(&Lost { error, home: home() }, &[]));
            return 0;
        }
        Err(error) => {
            complain!("{}", out.error(&error));
            return 1;
        }
    };
    let Some(command) = command else {
        let summary = engine.ax().summary();
        say!("{}", out.text(&summary, &summary.next));
        return 0;
    };
    let mut views = Views::default();
    let mut args = parsed.args;
    if command.tool == "query" && !parsed.json && let Some(project) = parsed.project {
        args.insert("project".into(), Value::String(project));
    }
    if parsed.json {
        args.insert("format".to_owned(), json!("json"));
    }
    let picture = args.remove("out").and_then(|path| path.as_str().map(PathBuf::from));
    match call(Some(&mut engine), &mut views, &[], command.tool, Value::Object(args), Syntax::Shell) {
        Ok(reply) => {
            match write_picture(reply, picture, out) {
                Ok(text) => {
                    say!("{text}");
                    if fail_on != "never" && let Some(why) = unread(&text, out.format) {
                        complain!("not checked: {why}");
                        return NOT_CHECKED;
                    }
                    i32::from(gate_keys(command.tool, &fail_on).iter().any(|key| counted(&text, out.format, key) > 0))
                }
                Err(error) => {
                    complain!("{}", out.error(&error));
                    1
                }
            }
        }
        Err(text) => {
            complain!("{text}");
            1
        }
    }
}

fn compare_versions(parsed: Parsed, out: Out) -> i32 {
    let answered = std::env::current_dir()
        .map_err(|error| AxError::new(Fault::Refused, None, format!("the current folder: {error}"), "run in a folder that can be read"))
        .and_then(|cwd| diff::diff(Value::Object(parsed.args), parsed.project.as_deref(), &cwd, out));
    match answered {
        Ok(answer) => {
            say!("{}", answer.text);
            i32::from(answer.undrawn)
        }
        Err(error) => {
            complain!("{}", out.error(&error));
            1
        }
    }
}

fn counted(text: &str, format: Format, key: &str) -> u64 {
    match format {
        Format::Json => serde_json::from_str::<Value>(text).ok().and_then(|value| value.get(key).and_then(Value::as_u64)).unwrap_or(0),
        Format::Toon => text.lines().filter_map(|line| line.trim().strip_prefix(&format!("{key}:"))).filter_map(|rest| rest.trim().parse().ok()).next().unwrap_or(0),
    }
}

fn gate_keys(tool: &str, fail_on: &str) -> &'static [&'static str] {
    match (tool, fail_on) {
        ("check", "error") => &["errors"],
        ("check", "warning") => &["errors", "warnings"],
        ("review", "error") => &["warnings"],
        ("review", "warning") => &["warnings", "advisories"],
        _ => &[],
    }
}

fn unread(text: &str, format: Format) -> Option<String> {
    match format {
        Format::Json => serde_json::from_str::<Value>(text).ok()?.get("unread")?.as_str().map(str::to_owned),
        Format::Toon => {
            let said = text.lines().find_map(|line| line.strip_prefix("unread: "))?;
            Some(serde_json::from_str(said).unwrap_or_else(|_| said.to_owned()))
        }
    }
}

pub(super) fn save_picture(dir: &Path, wanted: PathBuf, keep: bool, png: &[u8]) -> Result<PathBuf, AxError> {
    use std::io::Write;
    let refused = |path: &Path, error: std::io::Error| AxError::new(Fault::Refused, Some(&path.to_string_lossy()), error.to_string(), "pass --out with a path that can be written");
    if !keep {
        std::fs::write(dir.join(&wanted), png).map_err(|error| refused(&wanted, error))?;
        return Ok(wanted);
    }
    let stem = wanted.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let mut path = wanted.clone();
    let mut number = 1;
    loop {
        match std::fs::File::create_new(dir.join(&path)) {
            Ok(mut file) => {
                file.write_all(png).map_err(|error| refused(&path, error))?;
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                number += 1;
                path = wanted.with_file_name(format!("{stem}-{number}.png"));
            }
            Err(error) => return Err(refused(&path, error)),
        }
    }
}

fn write_picture(reply: Reply, path: Option<PathBuf>, out: Out) -> Result<String, AxError> {
    let Some(png) = reply.images.first() else { return Ok(reply.text) };
    let keep = path.is_none();
    let path = save_picture(Path::new(""), path.unwrap_or_else(|| PathBuf::from(DEFAULT_PICTURE)), keep, png)?;
    let png = path.display().to_string();
    Ok(match out.format {
        Format::Toon => format!("{}\n{}", reply.text, toon::to_string(&json!({ "png": png }))),
        Format::Json => {
            let mut picture: Value = serde_json::from_str(&reply.text).expect("a JSON reply parses");
            picture["png"] = json!(png);
            picture.to_string()
        }
    })
}

pub(super) struct Parsed {
    project: Option<String>,
    json: bool,
    pub(super) args: Map<String, Value>,
}

pub(super) fn parse_flags(command: Option<&Command>, words: &[String]) -> Result<Parsed, String> {
    let mut parsed = Parsed { project: None, json: false, args: Map::new() };
    let mut words = words.iter();
    while let Some(word) = words.next() {
        let Some(flag) = word.strip_prefix("--") else {
            match command.map(|command| command.operand) {
                Some(Operand::Name(operand)) if !parsed.args.contains_key(operand) => {
                    parsed.args.insert(operand.to_owned(), json!(word));
                }
                Some(Operand::Versions) => {
                    let versions = parsed.args.entry("versions").or_insert_with(|| json!([]));
                    versions.as_array_mut().expect("versions are a list").push(json!(word));
                }
                _ => return Err(format!("unexpected word `{word}`")),
            }
            continue;
        };
        let (flag, inline) = match flag.split_once('=') {
            Some((flag, value)) => (flag, Some(value.to_owned())),
            None => (flag, None),
        };
        let mut value = |name: &str| inline.clone().or_else(|| words.next().cloned()).ok_or_else(|| format!("--{name} needs a value"));
        match flag {
            "project" => parsed.project = Some(value("project")?),
            "json" => parsed.json = true,
            _ => {
                let kind = command.and_then(|command| command.flags.iter().find(|(name, _)| *name == flag)).map(|(_, kind)| *kind).ok_or_else(|| format!("unknown flag --{flag}"))?;
                let given = if kind == Flag::Switch { None } else { Some(value(flag)?) };
                parsed.args.insert(flag.replace('-', "_"), typed(flag, kind, given)?);
            }
        }
    }
    if let Some(command) = command
        && let Operand::Name(operand) = command.operand
        && !parsed.args.contains_key(operand)
    {
        return Err(format!("{} needs a {}", command.name, operand_word(operand)));
    }
    Ok(parsed)
}

fn operand_word(operand: &str) -> &'static str {
    match operand {
        "of" => "name, such as U1, U1.3 or GND",
        _ => "value",
    }
}

fn typed(flag: &str, kind: Flag, given: Option<String>) -> Result<Value, String> {
    let text = given.unwrap_or_default();
    let length = |part: &str| match part.trim().parse::<f64>() {
        Ok(mm) => Ok(json!(mm)),
        Err(_) if nm_of(part.trim()).is_some() => Ok(json!(part.trim())),
        Err(_) => Err(format!("--{flag}: `{part}` is not a number of mm or a length with its unit, such as 2.54mm")),
    };
    let numbers = || text.split(',').map(length).collect::<Result<Vec<Value>, String>>();
    Ok(match kind {
        Flag::Switch => json!(true),
        Flag::Object => Value::Object(serde_json::from_str::<Map<String, Value>>(&text).map_err(|error| format!("--{flag} takes a JSON object: {error}"))?),
        Flag::Text => json!(text),
        Flag::Number => length(&text)?,
        Flag::Integer => json!(text.parse::<u64>().map_err(|_| format!("--{flag}: `{text}` is not a whole number"))?),
        Flag::List => json!(text.split(',').map(str::trim).filter(|part| !part.is_empty()).collect::<Vec<_>>()),
        Flag::Box => match numbers()?.as_slice() {
            [x1, y1, x2, y2] => json!([x1, y1, x2, y2]),
            _ => return Err(format!("--{flag} takes X1,Y1,X2,Y2 in mm or with their unit")),
        },
        Flag::Place => match numbers() {
            Ok(point) if point.len() == 2 => json!(point),
            _ => json!(text),
        },
    })
}

fn command_help(command: &Command) -> String {
    format!("usage: kelvin ax {}{}{} [{COMMON}]", command.name, operand_help(command.operand), flags_of(command))
}

fn usage(message: &str, command: Option<&Command>, out: Out) -> i32 {
    let mut help = command.map(command_help).unwrap_or_else(home_commands);
    if let Some(command) = command
        && let Some(flag) = message.strip_prefix("unknown flag --")
        && let Some((name, _)) = command.flags.iter().find(|(name, _)| flag.starts_with(*name))
    {
        help = format!("use --{name} instead of --{flag}\n{help}");
    }
    bad_argument(message, help, out)
}

fn bad_argument(message: &str, help: String, out: Out) -> i32 {
    match out.format {
        Format::Json => complain!("{}", out.error(&AxError::new(Fault::BadArgument, None, message, help))),
        Format::Toon => complain!("error: {message}\n{help}"),
    }
    2
}

fn operand_help(operand: Operand) -> &'static str {
    match operand {
        Operand::None => "",
        Operand::Name("query") => " QUERY",
        Operand::Name(_) => " NAME",
        Operand::Versions => " [REV[..REV]] [FILE]",
    }
}

fn flags_of(command: &Command) -> String {
    command.flags.iter().map(|(name, kind)| format!(" [--{name}{}]", placeholder(*kind))).collect()
}

fn placeholder(kind: Flag) -> &'static str {
    match kind {
        Flag::Switch => "",
        Flag::Object => " JSON",
        Flag::Text => " TEXT",
        Flag::Number => " MM",
        Flag::Integer => " N",
        Flag::List => " A,B",
        Flag::Box => " X1,Y1,X2,Y2",
        Flag::Place => " NAME|X,Y",
    }
}

#[derive(Serialize)]
struct Row {
    command: String,
    what: &'static str,
}

fn rows() -> Vec<Row> {
    let mut rows = vec![Row { command: "kelvin ax".to_owned(), what: "the state of the project in this folder" }];
    rows.extend(COMMANDS.iter().map(|command| Row { command: format!("kelvin ax {}{}", command.name, operand_help(command.operand)), what: command.what }));
    rows.push(Row { command: "kelvin ax setup --print".to_owned(), what: "a SKILL.md and the MCP registration for Claude Code, Codex, Droid and Cursor" });
    rows
}

#[derive(Serialize)]
struct Home {
    commands: Vec<Row>,
    flags: &'static str,
}

#[derive(Serialize)]
struct Lost {
    #[serde(flatten)]
    error: AxError,
    #[serde(flatten)]
    home: Home,
}

fn home() -> Home {
    Home { commands: rows(), flags: COMMON }
}

fn home_commands() -> String {
    toon::to_string(&home())
}

fn open(project: Option<&str>) -> Result<Engine, AxError> {
    let path = match project {
        Some(path) => PathBuf::from(path),
        None => find_project(Path::new("."))?,
    };
    Engine::open(&path).map_err(|error| AxError::new(Fault::Refused, Some(&path.to_string_lossy()), error.to_string(), "pass --project with a .kicad_pro, .kicad_sch or .kicad_pcb file"))
}

pub(crate) fn find_project(dir: &Path) -> Result<PathBuf, AxError> {
    let entries: Vec<PathBuf> = std::fs::read_dir(dir).map(|entries| entries.flatten().map(|entry| entry.path()).collect()).unwrap_or_default();
    for extension in ["kicad_pro", "kicad_pcb", "kicad_sch"] {
        let mut found: Vec<&PathBuf> = entries.iter().filter(|path| path.extension().is_some_and(|ext| ext == extension) && !path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("._"))).collect();
        found.sort();
        match found.as_slice() {
            [] => continue,
            [one] => return Ok((*one).clone()),
            many => {
                let names: Vec<String> = many.iter().map(|path| path.file_name().unwrap_or_default().to_string_lossy().into_owned()).collect();
                return Err(AxError::new(Fault::Ambiguous, None, format!("this folder holds {} .{extension} files: {}", many.len(), names.join(", ")), "pass --project with one of them"));
            }
        }
    }
    Err(AxError::new(Fault::NoDesign, None, "this folder holds no .kicad_pro, .kicad_pcb or .kicad_sch file", "run in a project folder, or pass --project PATH"))
}

pub const EARLIER_SKILL_OPENINGS: [&str; 8] = [
    "---\nname: kelvin\ndescription: Use when reading or editing KiCad designs and libraries, checking Gerbers and drills, simulating SPICE files or routing PCBs with Kelvin.\n---\n\n# Kelvin\n\nUse the tool names your client lists, including any prefix such as `mcp__kelvin__search`.",
    "---\nname: kelvin\ndescription: Use when reading or editing KiCad designs and libraries, checking Gerbers and drills, simulating SPICE files or routing PCBs with Kelvin.\n---\n\n# Kelvin\n\nIn a single-project folder use `do {path:\".\",code}`.",
    "---\nname: kelvin\ndescription: Use when reading or editing KiCad designs and libraries, checking Gerbers and drills, simulating SPICE files or routing PCBs with Kelvin.\n---\n\n# Kelvin\n\nStart with one MCP `do` call.",
    "---\nname: kelvin\ndescription: Use when reading, reviewing, editing, simulating or manufacturing KiCad projects, boards, schematics and libraries with Kelvin (.kicad_pro, .kicad_pcb, .kicad_sch, .kicad_sym, .kicad_mod).",
    "---\nname: kelvin\ndescription: Use when a task creates, reads, edits, places, routes, checks, reviews, renders, compares or exports a KiCad schematic or PCB (.kicad_pro, .kicad_sch, .kicad_pcb), whether the kelvin MCP tools (open, do, render, search) are connected or only the kelvin shell command.",
    "---\nname: kelvin\ndescription: Read, check, picture, compare and edit KiCad designs with the kelvin CLI.",
    "---\nname: kelvin\ndescription: Use for any task on a KiCad design (.kicad_pro, .kicad_pcb, .kicad_sch, .kicad_sym, .kicad_mod)",
    "---\nname: kelvin\ndescription: KiCad designs through the kelvin shell commands,",
];

const START: &str = r##"---
name: kelvin
description: Use when reading or editing KiCad designs and libraries, checking Gerbers and drills, simulating SPICE files or routing PCBs with Kelvin.
---

# Kelvin

Use the exact names in the client. In Claude Code these can be `mcp__kelvin__do` and `mcp__kelvin__search`. Pass arguments directly. For a worked design example send `{"query":"guide:design"}` to that search tool. The links below open the same examples.

Start with `do` in a single-project folder. Pass `{path:".",code:"return kelvin.summary()"}` or supply the task code directly. To create here use `path:"name.kicad_pro",create:true`. Omit path once open or attached. Batch reads and edits in one JS body. Return objects. Throw to roll back design edits.

| Task | First call | Guide |
|---|---|---|
| Design | `return kelvin.build({parts,nets,board:{place:"auto",size_mm:[w,h]},finish:true})` places, routes and tidies. Use `kelvin.lib.resolve` for pins and pads. | [Design](kelvin-design.md) |
| Setup | On a clean standalone project, `do {path:".",setup:{title_block:{revision:"B"},constraints:{min_track_width_mm:0.1}},save:true}`. Merge by exact name. Check `guide:settings` before replacing lists. | [Settings](kelvin-settings.md) |
| Library | `return kelvin.lib.create({library:"Local",register:true,brief:true,name,pins})` writes a linked pair now. Give pad sizes and positions or a package. Use preview to check first. | [Parts](kelvin-parts.md) |
| Edit | `kelvin.apply("item.move",{ids:["R1"],dx:mm(1)})`. Board commands take nm, find and measure take mm. | [Edits](kelvin-edits.md) |
| Route | `kelvin.apply("board.autoroute",{max_seconds:60,retry:true})`. Check opens and stopped status. Resume untried work with `continue_id`. | [Routing](kelvin-routing.md) |
| Review | `return kelvin.inspect({refill:true,layout:true})` checks DRC, parity and ERC with placements and pad nets. Read fill coverage. | [Review](kelvin-review.md) |
| Fabrication | `kelvin fab check . fab --json` or `return kelvin.fab.check({folder:"fab"})`. Add `--bare-board` only when paste is intentionally absent. To export, add `deliver:{folder:"fab"}` to a save. | [Delivery](kelvin-delivery.md) |
| SPICE file | `kelvin sim netlist circuit.cir --signal 'V(out)' --json` gives peaks and AC bands. Add `--cross` with a threshold for crossings. Check `ok`. | [Simulation](kelvin-simulation.md) |

**Save.** Add `save:true` for edits. Only `persisted:true` means saved. Fix a held draft in place. Review each change in `rule_diff` before `do {save:true,expected_rules:rule_id}`. Never discard to retry. For a pending job use `do {job:"j1",wait:120}`. [Recovery](kelvin-recovery.md)

**Read.** Try `kelvin.summary("U1")`, `kelvin.find({kind:"part",ref:"R*"})` or `kelvin.connections({ref:["U1","J*"],max_ends:8})`. Add `look:"pcb:U1"` or `look:"sch:U1"` for a crop. Previews roll back before rendering. Reuse a result with `do {job:"r1",select:"/drc/rules"}` or `do {snapshot:"r1",code:"return params.snapshot.drc.rules"}`. [Results](kelvin-results.md)

**Lookup.** Batch names with `{query:"kelvin.footprints; type:Footprint; board.patch_fields"}`. Without MCP run `kelvin ax search NAME`. Preview with `kelvin do . 'return kelvin.summary()'` or pipe code to `kelvin do . -`. Add `--save` for a checked save. [Shell](kelvin-shell.md)
"##;

const RECIPES: &str = r##"# Kelvin workflows

Use these examples inside `do {path, code}`. For changes add `save:true` unless you want a draft. Omit path in the attached app.

## Checks

- A `do` that changes the design already runs DRC and ERC and reports what got worse or better than the saved files. Do not add a call only to confirm an edit.
- `kelvin.drc()` and `kelvin.erc()` include issues that predate the edit. For schematic parity, request `kelvin.drc({parity: true})` and read `coverage.parity`. Zones are checked as filled. `kelvin.drc.local({parts: ["R1"]})` covers one area and never certifies the board.
- `discard: true` on `open` throws away unsaved edits and any recovery draft. Use it to reread the files after `persisted: true` with no `recovery:` offer, or when the user says to drop the work. Never use it to get past a refusal or an offer.

## Exact help

Use full pin names, numbers or a unique slash-separated segment. `U2.XTAL1` can select `XTAL1/PB6`. Resolve ambiguities by number. If the name is unknown, try `search {query: "copper zone; autoroute"}`. For several contracts use one query, `search {query:"kelvin.footprints; type:Footprint; kelvin.connections"}`. Follow next_from with the same query. For unfamiliar fields use the exact name, e.g. `search {query: "board.add_zone"}` or `search {query: "kelvin.build"}`. Inside a script, `kelvin.help("board.add_zone")` gives the schema. Check the object shape before retrying a failed call. For KiCad IPC API work, put `ipc` in the query, e.g. `search {query:"ipc fill zones"}`.

`find`, `measure`, `drc.local` and keys ending in `_mm` use millimetres. For board coordinates in `apply` and `query`, use integer nanometres. Write `mm(1.27)` for 1.27 mm. Pass `board.outline()` points through unchanged. The y axis points down. Use a result’s id or handle for the next operation.

## New design

Use `path: "lamp.kicad_pro"` to create files in the current folder. Use `"lamp/lamp.kicad_pro"` only when a subfolder is wanted. `create: true` writes the starter files. Check the returned paths. Use the same open design for subsequent calls.

Check a part and its footprint with `return kelvin.lib.resolve({ref:"R1"})`, or a new one with `kelvin.lib.resolve(["Device:LED",{pick:"cap 100nF 0603"}])`. Pass `{symbol:"Switch:SW_Push",footprint_query:"SW_Push"}` for footprint choices and `{pins:["EN","65"]}` to filter the pin list; every pad number is still checked. `footprint_source` names a package's origin and `keepouts` its local bounds in mm. For connectors compare `notes` with `guide_lines` before choosing an anchor: an unrotated part with an edge line at local y=3.4 needs origin y=116.6 to align with a board edge at y=120. Matching numbers alone cannot confirm package fit or orientation. Stacked numbers on one logical pin share a net. Fix unresolved pins or parts from the dry run before placing copper, and check bounds and overlaps before routing.

Start with `do {path:"lamp.kicad_pro",create:true,save:true,code}`. This builds the schematic and board, places parts, routes, pours and tidies silk. Use `finish:true` without a pour. Use `"U1.GND[*]"` to connect every pin named exactly GND, or name individual pins by number.

```js
const spec = {
  parts: [
    {ref: "J1", symbol: "Connector_Generic:Conn_01x02", footprint: "Connector_PinHeader_2.54mm:PinHeader_1x02_P2.54mm_Vertical"},
    {ref: "R1", pick: "res 1k 0603"},
    {ref: "D1", pick: "led 0603"}],
  nets: {"+5V": ["J1.1", "R1.1"], "LED_A": ["R1.2", "D1.A"], "GND": ["D1.K", "J1.2"]},
  board: {place: "auto", size_mm: [30, 20], holes: 2}};
return kelvin.build({...spec,finish:{pour:{net:"GND",layers:["F.Cu"]}}});
```

`build` preserves existing parts. A different value or footprint stops the build and returns `current`, `requested` and an edit to review for every unit of that reference. Match the old field or apply the intended change before rebuilding. `finish` flags any new multi-pin part left out of the nets. Wire it before retrying. Use `unused:"no_connect"` only for intentional spare pins. Existing symbols keep their unused pins as they were.

Check `finish.applied`, `finish.unconnected` and `persisted`. `finish.pour.replaced` counts new tracks and vias removed after a checked refill. On a new board, `finish.repositioned` counts two-pad parts moved to shorten connections. Anchored and preferred parts stay put. A second routing attempt may favor vias over detours to clear open nets or starved thermals. Read `finish.route.via_cost_mm` for that choice. A placement failure rolls back the build. If the reply gives `retry_build.snapshot`, use that id with `do {snapshot:"r1",code,save:true}` on the open project. Correct the failed JSON spec in place, e.g. `const s=params.snapshot; s.board.size_mm=[40,30]; return kelvin.build(s)`. The snapshot contains only the spec, not the rest of the script. A held save after a successful build keeps the draft. Review it without rebuilding.

For a tight layout, inspect `board.unplaced`. Set `board.anchors_mm` on the spec, e.g. `{J1:[110,112,90]}`. Give the footprint origin in mm and optionally its absolute angle in 90 degree steps. H1 through H8 address the requested mounting holes. A new outline starts at [100,100]. For approximate origins use `preferred_mm:{U1:[122,115]}` inside `board`. Limit movement with `preferred_max_shift_mm`. The result lists shifts in `board.preferred`. Check antenna clearance, holes and pad positions. Existing parts stay put. To move one use `kelvin.apply("board.set_footprint_properties",{selection:["J1"],x:mm(110),y:mm(112),orientation:90})`.

To reserve space before placement, add `keepouts: [{name:"Antenna", box_mm:[100,100,130,105], layers:["F.Cu","B.Cu"], forbids:["tracks","vias","pads","copperpour","footprints"]}]` inside `board`. Use absolute left, top, right and bottom in mm. Review the new rule area before saving.

For separate placement and routing, end the first script with `return kelvin.build(spec)` and omit `save`. Then request a checked save with `do {checkpoint:"placed", code, save:true}`. To undo the routing in memory use `do {undo:"to:placed"}`. Keep the project files intact. Use `continue_id` only on the unchanged board. After edits start a fresh run with the same restrictions.

```js
kelvin.apply("board.autoroute", {max_seconds: 60, retry: true});
kelvin.apply("board.tidy_silkscreen", {rotate: true, apply: true});
```

If a label cannot fit, `rotate:true` tries a quarter turn. `finish` does this only on new parts. Check `finish.silk.left` for unresolved labels.

Scripts refill affected pours in the same undo step; check refill warnings. Route before saving: open connections block the save. A `rules_changed` hold follows the review in `guide:settings`. Check for `persisted: true` before reopening, and never discard a refused edit to retry a save.

For a separate routing script add the pour (the finish example already pours F.Cu): `kelvin.board.pour({net:"GND", layers:["F.Cu"]});`. A second call keeps the zone it finds, so repeating it is safe. Check for isolated copper and incomplete thermals. Give thermal_gap_mm and spoke_width_mm to fix both dimensions; otherwise Kelvin can try smaller reliefs to connect a pad, so review changed dimensions against current and soldering needs. For a starved thermal, `bridge:true` lets the pour try a track or via and keep it only after a refill and DRC (`finish.pour` sets it by default; `bridge:false` keeps repairs within the zone settings).

If the user requested manufacturing files, include `deliver` in the save call. See Deliver.

## Existing project

1. Use `do {path, code}` to read and edit in the same call. For a targeted read use `return kelvin.find({kind: "part", ref: "R1"})`. No row, or more rows than you meant: narrow the read before editing.
2. `do {code, save: true}` is guarded. It writes only if the files gain no error, keep their design rules and no pad leaves its net. Send `preview: true` instead when the user wants to see a change first. A value change starts in the schematic:

```js
const r1 = kelvin.find({kind: "symbol", ref: "R1"})[0];
kelvin.apply("item.set", {id: r1.id, property: "Value", value: "2k2"});
kelvin.apply("board.update_from_schematic", {});
```

To hide reference labels and keep every other field (`pcb:` names the board footprint):

```js
kelvin.apply("board.patch_fields", {changes: [
  {footprint: "pcb:R1", field: "Reference", shown: false},
  {footprint: "pcb:R2", field: "Reference", shown: false}]});
```

The list applies as one undo step or not at all, and sending it twice changes nothing more. A locked, missing or ambiguous target, or an unknown key, is refused.

3. A refused save keeps the change in memory and says why under `saved`. Do not send the edit again. Fix the cause in a further call and `do {save: true}`, or take it back with `do {undo: "undo"}`. Pass `accept` only for a change the user asked for.

## Deliver

For manufacturing files in a standalone session, include `deliver` in the final edit or save. For example, `do {save: true, deliver: {folder: "fab", house: "kicad"}}` checks the design, saves it, reopens the files and checks the package before publishing. Use a project-relative folder. Report the actual output folder and warnings only after both `persisted: true` and `delivered: true`.

A new or empty folder gets the files directly (`fab/bom.csv`, `fab/*.gtl`); a folder that already holds other files gets a `fab/kicad-<hash>/` subfolder, and `layout: "stamped"` asks for that subfolder always. To choose BOM columns use `deliver: {folder: "fab", bom_fields: ["Reference", "Value", "Footprint", "MPN", "${QUANTITY}"]}`. Choose fields that exist in the schematic. Custom columns require the KiCad format and Reference first. Otherwise omit `bom_fields`. A flat folder from an earlier delivery of other files is never replaced: move it away, or pass `layout: "stamped"`. Never edit the published package by hand.

If the save succeeds but export fails, keep the save. Read the failed preflight rows. If the destination is the problem, fix it and send only the returned `retry` arguments. The digest ties that retry to the saved files. If the files changed, review them first. In an attached session, the owner approves the save in the app.

Use `kelvin.fab` for a draft export from memory only when requested. It can include unsaved edits. `kelvin.fab.check({folder: "fab"})` lists problems by file with fixes. Check `unverified` for missing checks. Use `all_files:true` for all file details. In a shell, `kelvin fab check . fab --json` checks a folder against the saved board. For a bare board order with no stencil, add `--bare-board` or use `bare_board:true` in a script. If any paste layer is present, Kelvin checks the set. Exit 5 means defects. Check which layers, ZIP and board preflight were verified. If a drill fails to match, compare its coordinates in mm against the board origin and check its tool diameter and plating.

For one other export from a saved standalone design, use a `job.run` plan step, e.g. `do {plan:[{command:"job.run",args:{argv:["sch","export","pdf","-o","out/review.pdf","lamp.kicad_sch"]}}]}`. To edit and export together, include code or setup and save:true in that call. Exports run only after a successful save. It needs server level `project` or higher and never replaces a file. Undo does not remove the output. `search {query:"job.run"}` lists the jobs. STEP needs `--board-only`, which leaves out component models.

## Review without writing

Trace several parts together. `return kelvin.connections({ref:["U1","J*"],max_ends:8})` gives each net once. A capped net lists matching pins first and reports the omitted count in `more`. Omit `max_ends` for every pin. Use `source:"board"` for actual pads.

Use one read-only `do {path, code}`. The result shows examples for up to six rules per check, errors first. `drc.related` links rules citing the same item. Check `ignored_rules` and the coverage before calling the design clean. `kelvin.find({kind:"hole",fields:["*"]})` returns drill centres, plating and slot endpoints in mm.

```js
return kelvin.inspect({refill:true,layout:true});
```

Read `layout.parts_mm` by `columns`. Each `board_nets` row gives a net and its assigned pads. A net assignment does not prove a route exists. The tables appear when space allows. Select `/layout/parts` and `/layout/pads` for exact IDs, positions in mm and unassigned pads. If `parts_more` or `pads_more` is positive, continue with `kelvin.find` from 64 parts or 192 pads. Omit layout for a shorter review, or set `samples:0` for counts.

Read the saved result without `code`, e.g. `do {job:"r1",select:["/drc/rules","/drc/parity","/drc/unconnected"]}`. The snapshot at `/drc/rules` groups up to eight affected nets and references per rule with omitted counts. Read `/drc/<rule>` for item IDs, net names and pad numbers. A sample can miss a defect. Inspect relevant groups even when their first marker looks harmless.

For a routing review use `return kelvin.inspect({checks:["routing","drc"],refill:true})`. This measures all tracks, including arcs. It reports lengths by layer, vias, minimum and maximum trace widths per net, the longest nets and examples of unusual straight segments. Check the locations before changing them. Read `/routing/by_net` in the retained result for the full list. For via depth or delay use `kelvin.query("board.net_inspector",{delay:true})`.

To focus the summary on specific rules, use `return kelvin.inspect({rules:["clearance","track_width"],refill:true})`. Totals still cover all rules. `other_groups` counts the remaining groups. To inspect more evidence from the same run, read `/drc/rules` or `/drc/clearance` on its saved result.

For a narrower question use `kelvin.inspect({checks:["erc"]})`, `{checks:["review"]}` or `{checks:["drc"],refill:true}`. Use `at_mm` to locate each marker. Treat overflowed counts as lower bounds. If `ignored_rules` appears, select `/ignored_rules/drc` or `/ignored_rules/erc` for the disabled checks.

Return the object directly, without JSON.stringify. Refill uses live project settings and rules. Footprint pours keep their existing fill. Check `zone_fill.complete` and read `/zone_fill` for exceptions. Omit refill for a quick check of existing fills. Report unchecked areas and partial coverage. If a `result_id` is present, request a rule from that snapshot with `do {job:"r1",select:"/drc/clearance"}` or an individual row with `select:"/drc/clearance/0"`. Use `/erc/<rule>`, `/summary` and `/review/rubric` for the other sections. The snapshot keeps up to 20 findings under `/review/findings`. Use its `/review/next_from` to continue after those, or the summary’s `review.next_from` to continue after the examples shown. Pass the offset as `kelvin.review({from:offset,limit:20})`. Use `render` only where the geometry matters.

For any script, `return kelvin.brief(rows.length, {rows})` sends the count and keeps up to 1 MiB in this session. Read one item with `select:"/rows/0"`. For several, use `do {job:"r1",select:["/rows/2","/rows/0"]}`. Up to eight paths come back in request order. For a column use `select:"/rows/*/id"`. On arrays, `*` keeps the order and nesting. On objects it reads the literal key. A missing field fails the request and names the row. A complete selection is a value. For a split selection, concatenate its byte pages using `from:next_from` and the same paths. When combining results, e.g. `return {i:kelvin.inspect(),r:kelvin.rules()}`, select `/i/details/review/findings` on the original object. Snapshots keep the original values after edits.

## Project setup

Read several settings at once with `return kelvin.setup(["constraints","mask_paste","predefined_sizes"])`. Use `kelvin.query("setup",{}).pages` for every page name. Extra read-only pages keep the query units.

For a full stack, use `board_stackup: {copper_mm:[0.035,0.018,0.018,0.035], dielectric_mm:[0.2,1.294,0.2]}` front to back. The copper count sets the layer count. Use `items` to update individual layers.

Enable artwork layers with `kelvin.setup({board_layers:{enable:["F.Mask","B.SilkS"]}})`; other layers stay on. In a clean standalone project send the patch as `do {path,setup:patch,save:true}`; attached, omit `path` and the user reviews it in the app. Use an existing class's exact case. Mixing other edits with setup holds any rule change for review. Pages you omit stay as they are. This call edits the title, merges variables and updates a class in one Undo step:

```js
return kelvin.setup({
  title_block: {title: "Amplifier"},
  text_variables: {REV: "B"},
  net_classes: {classes: [{name: "Power", track_mm: 0.5, clearance_mm: 0.25}]},
  board_stackup: {items: [{dielectric_id: 1, sublayers: [{thickness_mm: 1}]}]}
});
```

## Replace setup lists

Use `replace: true` only when the request specifies the entire list. A merge keeps existing entries and spelling. A replacement can rename a class by case. Default stays unless you list it, and the patterns stay unless you list them (`patterns:"keep"` says the same). If a pattern loses its class, the call refuses the entire edit. Supply a full pattern list to reassign nets. An empty list removes every assignment. Omitted settings on retained classes stay unchanged. This example replaces the classes and variables and keeps patterns assigned to Default or Clock.

```js
return kelvin.setup({
  net_classes: {replace: true, classes: [{name: "Default"}, {name: "Clock", track_mm: 0.4}], patterns: "keep"},
  text_variables: {replace: true, variables: {SITE: "Lab"}}
});
```

## Rules and layers

```js
kelvin.apply("constraints.set", {min_track_mm: 0.2});
return kelvin.rules().min_track_mm;
```

Change only the values asked for. With `save: true` a rule change is held as `rules_changed`. Check every path, before and after value in `rule_diff`; if all match, send `do {save: true, expected_rules: "rules-…"}` with the returned `rule_id` in the same session. If the list repeats, read `rule_diff_unchanged.read`. Stop if a change is unclear. Never relax a rule to clear a violation.

Standalone and clean: `do {setup:{board_stackup:{preset:"jlcpcb-4-7628"},net_classes:{classes:[{name:"Bus"}]},impedance_targets:[{netclass:"Bus",ohms:50}]},save:true}`. A replacement list still needs review. Read the widths and warnings in `impedance_report`; a plane the solver assumed still needs a pour. Search `board_stackup.apply_preset` for stacks.

For layer names and types, read `kelvin.query("setup", {page: "board_layers"})`, then `kelvin.apply("board_layers.set", {layers: [{id: "B.Cu", type: "power"}]})`. `id` is the standard layer name and absent keys keep their values. The copper layer count belongs to `board_stackup.set`.

Read a page with `kelvin.query("setup", {page})`; every page name is in `kelvin.query("setup",{}).pages`. Send only the intended changes, with lengths in nm or the matching `_mm` keys.

| Read | Write | What changes |
| --- | --- | --- |
| `net_classes` | `net_classes.merge` | Named classes only. Use `net_classes.set` to replace the table. |
| `predefined_sizes` | `predefined_sizes.set` | Each list you supply replaces that list of presets. It leaves placed vias alone. |
| `board_stackup` | `board_stackup.set` | Select copper by layer name and dielectrics by number. Changing the layer count changes the physical stack. |
| `board_layers` | `board_layers.set` | Give standard IDs and the attributes to change. Leave `delete_items` off. |

For a zone, read `kelvin.properties(id)`, then pass `selection: [id]` and the changed properties to `board.edit_zone`. Leave locked items alone. Refill with `zone.fill` before checking the new copper.

For schematic fields, read `kelvin.query("symbol.fields")`. In `symbol.set_fields`, each edit names a reference, field and text value. It affects every unit with that reference. Use the same `variant` on both calls when editing a variant. Omit generated fields such as Reference.

## Four-layer setup

On a new two-layer board, this example adds two inner copper layers and replaces the via preset list. For an existing design, preserve the other presets and use the manufacturer's stack dimensions. Send the script with `save: true` and inspect any rule changes before approval.

```js
const dielectric = (dielectric_id, thickness_mm) => ({dielectric_id, sublayers: [{thickness_mm}]});
kelvin.apply("board_stackup.set", {copper_layers: 4,
  items: [dielectric(1, 0.2104), dielectric(2, 1.065), dielectric(3, 0.2104)]});
kelvin.apply("predefined_sizes.set", {via_dimensions: [{diameter_mm: 1.1, drill_mm: 0.55}]});
```

## New library part

For a new project, use the package dimensions in mm. This call generates, checks and registers a linked pair in `kelvin-parts`. It writes the library and tables immediately. Add `picture:true` to include an image. Use `preview:true` on the enclosing `do` to see the pair without writing. For an existing library replace `register:true, brief:true` with `library:"Local"` and use the normal checked save.

```js
return kelvin.lib.create({
  register:true, brief:true, name:"Probe", reference:"J",
  package:{type:"connector",rows:2,columns:2,pitch:2.54,body:[5.08,5.08],pad:[1.7,1.7],drill:1},
  pin_type:"passive", pins:["GND","SDA","SCL","VCC"]
});
```

Package sizes accept an optional `_mm` suffix. Use `type` or `kind` for the package family. Supply each dimension once.

For manual pads, give a library nickname. With `register:true`, Kelvin creates or extends `libs/Local.kicad_sym` and `libs/Local.pretty` together and registers them in the project. Use the same nickname for both. A bad pin or an existing name leaves both unchanged. The outline follows pad bounds and the courtyard adds 0.25 mm. Check body size and clearances against the package drawing.

```js
return kelvin.lib.create({
  library: "Local", register: true, brief: true, name: "Header3", reference: "J",
  pad: {size_mm: [1.6, 1.6], drill_mm: 0.8},
  pins: ["SIG", "GND", "VCC"].map((name, i) => ({
    number: i + 1, name, type: "passive", at_mm: [0, 2.54 * i]
  }))
});
```

To check existing files without writing, run `kelvin parts check libs/Local.kicad_sym libs/Local.pretty/Header3.kicad_mod --symbol Header3 --json`. This runs editor checks and compares pin and pad numbers. It cannot verify the datasheet.

For manual pads, add `pin1_mark_mm:[-1.3,0]` to put a 0.3 mm dot beside pad 1 on the front silk. Keep its centre more than 0.25 mm from mask openings. A generated package supplies its own mark. For front SMD pads omit the drill. Use `footprint_name` for a different footprint name. Separate library nicknames require existing libraries and no registration. Add `picture:true` to see the first symbol unit and footprint together before saving. Read open pads in mm with `kelvin.find({kind:"pad",document:"Local:Header3"})`. Move an unambiguous pad with `kelvin.apply("footprint.edit_pads",{document:"Local:Header3",rows:[{number:"2",x:mm(1)}]})`.

For specified copper dimensions, use an existing project library with numbered pin objects. Omit `register`, `pin_type` and `package`. With a separate `pads` list, put coordinates and sizes there only. For symbol pins use `side`, `group` and `unit`. Give `pads` directly, e.g. `pads:[{number:1,at_mm:[-1,0],size_mm:[0.8,0.3]}, {number:2,at_mm:[1,0],size_mm:[0.8,0.3]}]`. Match pin numbers. The `package` option calculates a land pattern from component dimensions and tolerances.

A connector counts across rows. For dual in-line use `package:{type:"dip",pins:8,pitch:2.54,row_spacing:7.62,body:[6.4,9.8],pad:[1.6,1.6],drill:0.8}`. Pin 1 is top left. Numbers run down the left and up the right. Use `row_pitch` for different row spacing. For ICs supply numbered pins with electrical types or omit every number to follow pad order. Include an exposed pad last. BGA uses populated balls in row order. Compare the drawing with the datasheet.

Use mm for dimensions. Give a tolerance as [minimum,maximum]. The pins below count perimeter leads only.

- QFN: `{type:"qfn",pins:16,pitch:0.5,span:[2.9,3.1],lead_length:[0.3,0.5],lead_width:[0.18,0.3],exposed_pad:[1.7,1.7]}` needs 17 symbol pins.
- SOIC: `{type:"soic",pins:10,pitch:1.27,body:[3.91,6.3],span:[5.8,6.2],lead_length:[0.4,1.27],lead_width:[0.31,0.51]}`.
- BGA: `{type:"bga",rows:3,columns:4,pitch:0.8,body:[4,3],ball:0.4,depopulated:["B2"]}` needs 11 symbol pins.

## Library lookup

```js
const part = kelvin.lib.pick("cap 100nF 0603");
return {part, pads: kelvin.lib.footprint(part.footprint).pads, pins: kelvin.lib.symbol(part.symbol).pins};
```

If nothing fits, search with `kelvin.lib.find("usb c", {kind: "footprint"})` and choose by pins and pads. Tell the user before substituting a similar part.

## Simulation

For a standalone circuit file, run `kelvin sim netlist circuit.cir --signal 'V(out)' --brief` in the shell. For voltage across a part, use `--signal 'V(plus,minus)'` with its two node names. Kelvin subtracts the samples before measuring peaks or phase. For AC gain use `--signal 'V(out)/V(in)'`. This reports V/V, dB and phase relative to the input. Either voltage can be differential. Combine `--brief`, `--at` and `--cross 1.65V` for a summary, samples and threshold crossings in one sweep. For samples alone use `--at 1kHz --at 2kHz`, `--at 500us` or `--at 1.5V` for the corresponding sweep. Interpolated readings name the two samples. Use a finer sweep near sharp transitions. AC reports half-power crossings relative to the measured peak. Widen the sweep for unresolved edges. Omit `--brief` for endpoints and absolute signal phase. It measures basic RLC circuits with voltage or current sources. Use `--analysis '.ac dec 100 10 1Meg'` to select a sweep. It refuses includes, models and control scripts.

Both shell commands accept `--json` with `--signal` for measured values and their units. `--at` marks interpolation and gives the two samples. `--cross` reports rising and falling crossings. Read `ok` before using the numbers. On a partial result, `problems` names missing readings.

For an open schematic use this script.

```js
return kelvin.sim.run({command: ".tran 1u 5m", signals: ["V(out)"], measure: ["max V(out)"], brief:true});
```

It reads the open schematic and changes nothing. It needs server level `all`, because SPICE text can run programs; on a permission refusal, tell the user. With one analysis in the schematic, omit `command` or the shell flag `--command`. With several, choose one explicitly. For distortion, add `fourier: ["V(/out)=1k"]` to a `.tran` run covering at least one period. A missing result or solver failure sets `ok: false`. Read `problems` for the cause. From a shell, `kelvin sch sim --command '.tran 1u 5m' --signal 'V(/out)' --brief FILE.kicad_sch` gives a summary. Use `--at` for a reading or `--cross` for a threshold.

## Routing and repair

Read net names with `kelvin.find({kind: "net"})`. Send this with `save: true, limit: 180`, so checks and the save fit after the search:

```js
kelvin.apply("board.autoroute", {nets: ["/SDA", "/SCL"], max_seconds: 60});
```

Pass the design file as `path` if a folder has several projects. Without `nets` the whole board is routed. Read the automatic route summary before requesting tracks or images. For remaining pad pairs use `return kelvin.board.opens()` or pass `{nets:["GND","/SDA"],limit:0}` for counts. `board_opens` counts the whole board. `net_opens` counts just the requested nets. Compare routed against total and read each failure. A stop or timeout holds the save. Inspect the checked draft before deciding whether to continue or request a separate save. Use the returned `continue` call if the original intent still applies. It carries a `continue_id` for the remaining connections. Do not rebuild the request from a sample of nets. If no continuation is offered, inspect the failures before changing strategy. Preserve locks. Save a stopped route only on explicit request, in a separate call.

If the design calls for a local path from each power pad to a plane, preview `kelvin.apply("board.fanout", {nets:["GND"], max_distance_mm:1, preview:true})` before export. Choose the distance from the design requirement. Review the proposed changes and any unresolved pads. Use `preview:false` to apply. A routed net alone does not require extra vias.

For independent labels, pass up to eight alternatives per label in preferred order. For example, `return kelvin.tryLabels({labels:[{text:"OUT",layer:"F.SilkS",positions_mm:[[10,5],[10,8]]}]})`. Earlier choices stay fixed while later labels are tried. If one fails, the whole group rolls back. For coordinated changes, try complete layouts together. `return kelvin.tryLabels({candidates:[10,12].map(y=>[{text:"IN",layer:"F.SilkS",at:[mm(5),mm(y)]}])})` keeps only the first layout with no new DRC finding. Use up to eight layouts, each with up to 64 labels. Find existing notes with `kelvin.find({kind:"text",layer:"F.SilkS"})`.

For manual alternatives, use `return kelvin.tryCopper({candidates:[shortPath, detour]})`. Pass up to 8 candidates, each with up to 64 calls. Each path is an array of `{command,args}` calls to add tracks or vias or remove unlocked copper. Kelvin refills and checks each alternative against the current draft. The first passing path stays. If `accepted` is null, read `tried` for the conflicts. Earlier edits stay in place. To undo a completed call, send `do {undo:"undo"}` separately.

Set `retry: true` on the initial call to try other routing orders and settings within the time limit. Explicit `shove` and `plane_cost` choices stay fixed. The router keeps a gain only after checking connectivity and DRC. Check `retry.kept` and the remaining opens. Use `continue_id` only for untried work, in the same session. Its only optional argument is `max_seconds`.

After moving a part, repair local copper. With `retry:true` new tracks can also reconnect moved pads to existing track ends or vias beyond the local area. Existing copper outside stays fixed.

```js
kelvin.apply("item.move", {ids: ["U1"], dx: mm(1)});
kelvin.apply("board.autoroute", {moved: ["U1"], retry:true, max_seconds: 60});
```

## Long runs

Calls wait up to 45 s by default. An explicit limit above 45 s also extends the wait, up to 300 s. Set wait separately for shorter client timeouts. A longer call returns `job: j1`. Use one long wait, `do {job: "j1", wait: 120}` (waits above 300 s return after 300 s, so stay under your client's tool timeout), not a loop of short polls. A wait that ends leaves the job running and the design busy. `limit` (1 to 900 s) is set when the run starts and waiting does not extend it. `do {job: "j1", stop: true}` stops and keeps what is checked; `drop_copper: true` beside it drops what the router laid, so add it only on request. The attached app refuses `stop`; the user can end the agent's session there with "Stop the agent". `do {job: "r1", from}` pages a cut script result. A routing `run_id` is not a job id.

## Recovery

`do {path, recover: "load"}` loads an earlier session's draft into memory and writes nothing. Inspect it with `do {code: "return kelvin.changes()"}`. Send `do {save: true}` only if the user wants that work. If the load or save is refused, leave the files alone and report why. `recover: true` still loads and tries a checked save in one call; `verify: "none"` cannot bypass it.

## Reading results

- An edit is on disk when the reply says `persisted: true`.
- "does not include the footprint library" (or symbol library) is about this machine's library tables; report it.

## Shell

`kelvin ax --help` lists the commands and `kelvin ax <command> --help` gives its flags. Except `search`, they read the project in the current folder, or `--project PATH`. They reply in TOON (`--json` for JSON) and exit 0, 1 (error) or 2 (bad flag). With `--fail-on error` or `warning`, `check` and `review` also exit 1 on matching findings, and a `check` that did not run exits 3. Partial coverage can still pass. For `review`, `error` matches its `warning` findings and `warning` adds `advisory` ones. `render` and `diff` write PNG files and print their paths. Without `--out` they never replace a file and number the new name instead.

Use `kelvin ax search 'kelvin.footprints; type:Footprint'` to look up complete contracts without a project. Use `kelvin ax query setup --args '{"page":"constraints"}' --json` for saved design data. This accepts read-only engine queries with no external effects. Continue a long list with `--from` and the same `--limit`. For an image of specific artwork use `kelvin ax render --layers B.Cu,B.SilkS --out back.png`. For the whole back side use `--side back` instead of a layer list. It is not mirrored.

These take kicad-cli's flags, work on saved files and answer `--help`:

```sh
kelvin pcb drc --exit-code-violations -o drc.rpt board.kicad_pcb
kelvin sch erc --exit-code-violations -o erc.rpt top.kicad_sch
kelvin pcb export gerbers -o out/ board.kicad_pcb
kelvin pcb export drill -o out/ board.kicad_pcb
kelvin sch export bom -o bom.csv top.kicad_sch
```

`kelvin pcb autoroute BOARD --retry --require-complete` tries checked alternatives and holds the file if any requested connection stays open. Add `--net NAME` to limit the work to one net, or `--dry-run` to inspect the result without saving.

`kelvin pcb update`, `pcb autoroute`, `pcb optimize-tracks` and `pcb stitch` write only when the save checks pass, and an autoroute that stopped early writes nothing. `--force` writes anyway, so use it only when the user asks.

For a one-off change pipe JS to `kelvin do PROJECT - --save`. Omit `--save` to preview. Exit 3 means the save checks held the edit and the shell dropped the draft.

For a reusable plugin run `kelvin plugin scaffold ID --dir DIR`. Edit `DIR/ID/index.js` with the generated types in that folder. To get the type files separately, save the output of `kelvin plugin api` as kelvin.d.ts and `kelvin plugin api --operations` as kelvin-operations.d.ts. Run `kelvin plugin test DIR/ID --board FILE` on a copy. Then use `kelvin plugin run DIR/ID --board FILE`. Both commands exit 3 for new DRC or ERC errors. The design stays unsaved. Separate exports may already exist.

| Command | Replies with |
| --- | --- |
"##;

pub fn skill() -> String {
    START.to_owned()
}

pub fn workflows() -> String {
    let mut text = RECIPES.to_owned();
    for row in rows() {
        text.push_str(&format!("| `{}` | {} |\n", row.command, row.what));
    }
    text
}

pub(super) fn guide(query: &str, out: Out) -> Option<Result<Reply, AxError>> {
    let query = query.trim().to_ascii_lowercase();
    let topic = query.strip_prefix("guide:").map(|tail| tail.split_whitespace().next().unwrap_or(""))
        .or_else(|| query.strip_prefix("kelvin-")?.strip_suffix(".md"))?;
    let topic = match topic {
        "setup" => "settings",
        "library" => "parts",
        "fab" => "delivery",
        "route" => "routing",
        "sim" => "simulation",
        name => name,
    };
    let mut pages = topics(&workflows());
    let Some(page) = pages.remove(topic) else {
        let choices = pages.keys().copied().collect::<Vec<_>>().join(", ");
        return Some(Err(AxError::argument("query", "unknown workflow", format!("Use guide: followed by {choices}"))));
    };
    Some(Ok(Reply::text(match out.format {
        Format::Toon => page,
        Format::Json => json!({"topic":topic,"guide":page}).to_string(),
    })))
}

pub(super) fn topics(workflows: &str) -> std::collections::BTreeMap<&'static str, String> {
    let mut pages = std::collections::BTreeMap::new();
    for section in workflows.split("\n## ").skip(1) {
        let name = match section.lines().next().unwrap_or_default() {
            "New design" => "design",
            "Existing project" => "edits",
            "Deliver" => "delivery",
            "Review without writing" => "review",
            "Project setup" | "Replace setup lists" | "Rules and layers" | "Four-layer setup" => "settings",
            "New library part" | "Library lookup" => "parts",
            "Simulation" => "simulation",
            "Routing and repair" | "Long runs" => "routing",
            "Recovery" => "recovery",
            "Shell" => "shell",
            _ => "results",
        };
        let page = pages.entry(name).or_insert_with(String::new);
        page.push_str("## ");
        page.push_str(section);
        page.push('\n');
    }
    pages
}

fn setup(argv: &[String], out: Out) -> i32 {
    let help = || format!("usage: kelvin ax setup --print\n       kelvin ax setup --install CLIENT [--force]\nCLIENT is {}\n--force backs up an existing configuration as .bak before replacing it", super::clients::names());
    if argv.iter().any(|word| matches!(word.as_str(), "--help" | "-h")) {
        match out.format {
            Format::Json => say!("{}", json!({"usage": help()})),
            Format::Toon => say!("{}", help()),
        }
        return 0;
    }
    let exe = std::env::current_exe().map(|path| kelvin_engine::update::stable_cli(&path).to_string_lossy().into_owned()).unwrap_or_else(|_| "kelvin".to_owned());
    match argv {
        [flag] if flag == "--print" => {
            match out.format {
                Format::Json => say!("{}", json!({"skill": skill(), "workflows": workflows(), "registration": registration(&exe), "types": kelvin_plugins::reference::TYPES})),
                Format::Toon => {
                    say!("{}\n{}", skill(), workflows());
                    say!("---\n\n# MCP registration\n\n{}", registration(&exe));
                    say!("# API types\n\n{TYPES_NOTE}");
                }
            }
            0
        }
        [flag, client, rest @ ..] if flag == "--install" && (rest.is_empty() || rest == ["--force"]) => match super::install::install(client, &exe, &skill(), !rest.is_empty()) {
            Ok(done) => {
                say!("{}", out.text(&json!({ "installed": client, "done": done, "level": LEVEL_NOTE }), &[]));
                0
            }
            Err(error) => {
                complain!("{}", out.error(&error));
                1
            }
        },
        _ => bad_argument("setup takes --print or --install CLIENT [--force]", help(), out),
    }
}

const LEVEL_NOTE: &str = "project. For part downloads, Git writes, other programs or files outside the project, add \"--level\", \"all\" after \"mcp\" in the server's arguments";

fn registration(exe: &str) -> String {
    format!(
        "Claude Code (skill in ~/.claude/skills/kelvin/SKILL.md):\n  claude mcp add --scope user kelvin -- {exe} mcp\n\nCodex (skill in ~/.agents/skills/kelvin/SKILL.md):\n  codex mcp add kelvin -- {exe} mcp\n\nDroid (~/.factory/mcp.json, skill in ~/.factory/skills/kelvin/SKILL.md) and Cursor (~/.cursor/mcp.json):\n  {}\n\nLevel: {LEVEL_NOTE}\n",
        json!({ "mcpServers": { "kelvin": { "command": exe, "args": ["mcp"] } } })
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn flags_become_typed_tool_arguments() {
        let find = COMMANDS.iter().find(|command| command.name == "find");
        let parsed = parse_flags(find, &words("--near 10,20 --radius 2.5 --fields ref,net --limit 5 --box 0,0,1,1 --json")).unwrap();
        assert!(parsed.json);
        assert_eq!(Value::Object(parsed.args), json!({ "near": [10.0, 20.0], "radius": 2.5, "fields": ["ref", "net"], "limit": 5, "box": [0.0, 0.0, 1.0, 1.0] }));
        let parsed = parse_flags(find, &words("--near 87.6305mm,118.11mm --radius 2mm --box 86mm,117mm,89mm,120mm")).unwrap();
        assert_eq!(Value::Object(parsed.args), json!({ "near": ["87.6305mm", "118.11mm"], "radius": "2mm", "box": ["86mm", "117mm", "89mm", "120mm"] }));
        assert!(parse_flags(find, &words("--radius far")).err().unwrap().contains("2.54mm"));
        let parsed = parse_flags(find, &words("--near U1 --net=GND")).unwrap();
        assert_eq!(Value::Object(parsed.args), json!({ "near": "U1", "net": "GND" }));
        assert_eq!(parse_flags(find, &words("--erc")).err().unwrap(), "unknown flag --erc");
        let check = COMMANDS.iter().find(|command| command.name == "check");
        assert_eq!(Value::Object(parse_flags(check, &words("--erc --per-rule 2")).unwrap().args), json!({ "erc": true, "per_rule": 2 }));
        let inspect = COMMANDS.iter().find(|command| command.name == "inspect");
        assert_eq!(Value::Object(parse_flags(inspect, &words("U1.3")).unwrap().args), json!({ "of": "U1.3" }));
        assert!(parse_flags(inspect, &[]).is_err());
        let diff = COMMANDS.iter().find(|command| command.name == "diff");
        assert_eq!(Value::Object(parse_flags(diff, &words("main HEAD hw/x.kicad_pro --view board")).unwrap().args), json!({ "versions": ["main", "HEAD", "hw/x.kicad_pro"], "view": "board" }));
        assert_eq!(Value::Object(parse_flags(diff, &[]).unwrap().args), json!({}));
    }

    #[test]
    fn the_skill_lists_every_command() {
        let skill = skill();
        for command in &COMMANDS {
            assert!(workflows().contains(&format!("`kelvin ax {}", command.name)), "{}", command.name);
        }
        assert!(skill.starts_with("---\nname: kelvin\n"));
        assert!(skill.contains("`kelvin ax search NAME`") && skill.contains("](kelvin-shell.md)"));
        let description = skill.lines().nth(2).and_then(|line| line.strip_prefix("description: ")).unwrap();
        assert!(description.starts_with("Use when ") && !description.contains(": ") && !description.contains(" #"), "a plain YAML scalar ends at these: {description}");
        assert!(!EARLIER_SKILL_OPENINGS.iter().any(|opening| skill.starts_with(opening)), "an earlier opening matches this skill");
    }
}
