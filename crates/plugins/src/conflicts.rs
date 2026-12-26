use std::path::{Path, PathBuf};

use kelvin_engine::core::Engine;
use kelvin_engine::vcs::Repo;
use kelvin_engine::vcs::three_way::{Side as Pick, Take, is_design_file};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::Failure;
use crate::policy::Permission;
use crate::outputs::{self, Outputs, Reach};
use crate::policy::Permissions;

const CALL: &str = "kelvin.conflicts";
const HINT: &str = "kelvin.conflicts({file: \"board.kicad_sch\"}) lists them; kelvin.conflicts({file, take: [\"ours\", \"theirs\", ...]}) resolves them";
const SHOWN: usize = 420;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Asked {
    file: String,
    #[serde(default)]
    take: Option<Given>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Given {
    All(String),
    Each(Vec<Side>),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Side {
    Named(String),
    Text { text: String },
}

struct Block {
    before: usize,
    ours: String,
    theirs: String,
}

struct Conflicted {
    plain: Vec<String>,
    blocks: Vec<Block>,
    sides: [String; 2],
}

fn split(text: &str) -> Option<Conflicted> {
    let mut found = Conflicted { plain: vec![String::new()], blocks: Vec::new(), sides: Default::default() };
    let mut side = 0;
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end();
        let marker = |mark: &str| bare.strip_prefix(mark).filter(|rest| rest.is_empty() || rest.starts_with(' ')).map(|rest| rest.trim().to_owned());
        match side {
            0 => match marker("<<<<<<<") {
                Some(name) => {
                    found.sides[0] = name;
                    let before = found.plain.iter().map(String::len).sum();
                    found.blocks.push(Block { before, ours: String::new(), theirs: String::new() });
                    side = 1;
                }
                None => found.plain.last_mut()?.push_str(line),
            },
            1 if marker("|||||||").is_some() => side = 2,
            1 | 2 if marker("=======").is_some() => side = 3,
            1 => found.blocks.last_mut()?.ours.push_str(line),
            2 => {}
            _ => match marker(">>>>>>>") {
                Some(name) => {
                    found.sides[1] = name;
                    found.plain.push(String::new());
                    side = 0;
                }
                None => found.blocks.last_mut()?.theirs.push_str(line),
            },
        }
    }
    (side == 0 && !found.blocks.is_empty()).then_some(found)
}

fn squeezed(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let line = words.join(" ").replace(" )", ")");
    match line.char_indices().nth(SHOWN) {
        Some((cut, _)) => format!("{}...", &line[..cut]),
        None => line,
    }
}

fn owner(plain: &str, at: usize) -> Option<String> {
    let opened = plain[..at].rfind("\n\t(")? + 2;
    let end = plain[opened..].find("\n\t)").map_or(plain.len(), |close| opened + close);
    if end <= at {
        return None;
    }
    let item = &plain[opened..end];
    let quoted = |after: &str| item.split_once(after).and_then(|(_, rest)| rest.split_once('"')).map(|(name, _)| name.to_owned());
    let kind = item[1..].split_whitespace().next().unwrap_or_default();
    let place = item.split_once("(at ").and_then(|(_, rest)| rest.split_once(')')).map(|(at, _)| at).unwrap_or_default();
    Some(match quoted("(property \"Reference\" \"") {
        Some(name) => name,
        None => format!("{kind} at {place}"),
    })
}

fn valid(name: &Path, text: &str) -> Result<(), String> {
    match name.extension().and_then(|extension| extension.to_str()) {
        Some("kicad_sch") => kelvin_engine::sch::parse_schematic(text).map(drop).map_err(|error| error.to_string()),
        Some("kicad_pcb") => kelvin_engine::pcb::parse_board(text).map(drop).map_err(|error| error.to_string()),
        Some("kicad_pro") => serde_json::from_str::<Value>(text).map(drop).map_err(|error| error.to_string()),
        _ => Ok(()),
    }
}

pub(crate) fn conflicts(engine: &Engine, permissions: &Permissions, reach: &Reach, out: &mut Outputs, asked: Asked) -> Result<Value, Failure> {
    let failed = |cause: String, hint: &str| Failure::new("cannot resolve the conflicts", CALL, cause, hint.to_owned());
    let path = outputs::inside(engine, CALL, &crate::outside::in_project(engine, CALL, &asked.file)?)?;
    let text = std::fs::read_to_string(&path).map_err(|error| failed(format!("{:?}: {error}", asked.file), "kelvin.files() lists the project's files"))?;
    let Some(found) = split(&text) else {
        return unmerged(engine, permissions, reach, out, &path, asked);
    };
    let count = found.blocks.len();
    let Some(take) = asked.take else {
        let plain = found.plain.concat();
        let rows: Vec<Value> = found.blocks.iter().map(|block| json!({ "in": owner(&plain, block.before).unwrap_or_else(|| "between items".to_owned()), "ours": squeezed(&block.ours), "theirs": squeezed(&block.theirs) })).collect();
        return Ok(json!({ "file": asked.file, "ours": found.sides[0], "theirs": found.sides[1], "conflicts": rows, "next": "kelvin.conflicts({file, take}) with \"ours\", \"theirs\" or {text} for each row in order" }));
    };
    permissions.require(Permission::ProjectWrite, CALL)?;
    if !engine.modified().is_empty() {
        return Err(failed("the open design has unsaved changes".to_owned(), "save them or take them back first; the resolved file is read again in your next call"));
    }
    let sides = match take {
        Given::All(side) => found.blocks.iter().map(|_| Side::Named(side.clone())).collect(),
        Given::Each(sides) if sides.len() == count => sides,
        Given::Each(sides) => return Err(failed(format!("take has {} entries for {count} conflicts", sides.len()), "give one entry for each conflict, in the order of the list")),
    };
    let mut whole = found.plain[0].clone();
    for ((block, side), after) in found.blocks.iter().zip(&sides).zip(&found.plain[1..]) {
        match side {
            Side::Named(name) if name == "ours" => whole.push_str(&block.ours),
            Side::Named(name) if name == "theirs" => whole.push_str(&block.theirs),
            Side::Named(name) => return Err(failed(format!("{name:?} is not a side"), "take \"ours\", \"theirs\" or {text: \"...\"}")),
            Side::Text { text } => {
                whole.push_str(text);
                if !text.ends_with('\n') {
                    whole.push('\n');
                }
            }
        }
        whole.push_str(after);
    }
    valid(&path, &whole).map_err(|error| failed(format!("the file would not read with these choices: {error}"), "two rows that belong to one item need the same side; nothing was written"))?;
    if !reach.dry {
        out.write_text(CALL, &path, &whole)?;
    }
    Ok(json!({ "file": asked.file, "resolved": count, "next": match path.extension().is_some_and(|extension| extension == "kicad_sch") && path.with_extension("kicad_pcb").is_file() {
        true => "your next call reads the file again; kelvin.wiring(\"board\") there lists where it differs from the board, with {fix: true} the schematic follows the board",
        false => "your next call reads the file again",
    } }))
}

fn unmerged(engine: &Engine, permissions: &Permissions, reach: &Reach, out: &mut Outputs, path: &Path, asked: Asked) -> Result<Value, Failure> {
    let failed = |cause: String| Failure::new("cannot resolve the conflicts", CALL, cause, HINT.to_owned());
    let repo = path.parent().filter(|_| is_design_file(path)).and_then(|folder| Repo::discover(folder).ok());
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    let Some(listed) = repo.as_ref().and_then(|repo| repo.unmerged_design(&file, &Take::default())) else {
        return Ok(json!({ "file": asked.file, "conflicts": 0 }));
    };
    let listed = listed.map_err(failed)?;
    let Some(take) = asked.take else {
        let rows: Vec<Value> = listed.clashes.iter().map(|clash| {
            let [ours, theirs] = clash.excerpts();
            json!({ "in": clash.name, "ours": ours, "theirs": theirs })
        }).collect();
        return Ok(json!({ "file": asked.file, "conflicts": rows, "next": "kelvin.conflicts({file, take}) with \"ours\" or \"theirs\" for each row in order" }));
    };
    permissions.require(Permission::ProjectWrite, CALL)?;
    if !engine.modified().is_empty() {
        return Err(failed("the open design has unsaved changes: save them or take them back first".to_owned()));
    }
    let side = |name: &str| match name {
        "ours" => Ok(Pick::Ours),
        "theirs" => Ok(Pick::Theirs),
        _ => Err(failed(format!("{name:?} is not a side: take \"ours\" or \"theirs\""))),
    };
    let take = match take {
        Given::All(name) => Take::all(side(&name)?),
        Given::Each(sides) if sides.len() == listed.clashes.len() => {
            let each = listed.clashes.iter().zip(&sides).map(|(clash, picked)| match picked {
                Side::Named(name) => Ok((clash.id.clone(), side(name)?)),
                Side::Text { .. } => Err(failed("these clashes take \"ours\" or \"theirs\" only".to_owned())),
            });
            Take { all: None, each: each.collect::<Result<_, Failure>>()? }
        }
        Given::Each(sides) => return Err(failed(format!("take has {} entries for {} conflicts", sides.len(), listed.clashes.len()))),
    };
    let joined = repo.as_ref().and_then(|repo| repo.unmerged_design(&file, &take)).ok_or_else(|| failed("the merge ended meanwhile".to_owned()))?.map_err(failed)?;
    if !reach.dry {
        out.write_text(CALL, path, &joined.text)?;
    }
    Ok(json!({ "file": asked.file, "resolved": joined.clashes.len(), "next": "your next call reads the file again; refill the zones of a board, then git add the file" }))
}

pub fn note(design: &Path) -> Option<String> {
    let folder = design.parent()?;
    let mut held: Vec<PathBuf> = std::fs::read_dir(folder).ok()?.flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|extension| ["kicad_sch", "kicad_pcb", "kicad_pro"].iter().any(|known| extension == *known))).collect();
    held.sort();
    let named: Vec<String> = held.iter().filter_map(|path| {
        let count = split(&std::fs::read_to_string(path).ok()?)?.blocks.len();
        Some(format!("{} holds {count} unresolved Git merge conflicts", path.file_name()?.to_string_lossy()))
    }).collect();
    (!named.is_empty()).then(|| format!("{}. {HINT}", named.join("; ")))
}
