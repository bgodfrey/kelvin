mod change_returns;
mod discovery;
mod guidance;
mod index;
mod invocation;
mod query_returns;

use serde::Serialize;

pub use index::SearchIndex;
use index::{Indexed, Vocabulary};

use crate::core::setup::PAGES;
use crate::core::{ArgDef, ArgKind, COMMANDS, Effect, FileArg, PROJECT_OPS, QUERIES, ROUTE_STEPS, VCS_COMMANDS, VCS_QUERIES};

use super::Hint;
use super::error::AxError;
use super::units::{Measure, doc_kind, measure};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Doc {
    pub name: String,
    pub via: &'static str,
    pub about: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<DocArg>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DocArg {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub need: &'static str,
    pub about: String,
}

pub fn stages_files(name: &str, effects: &[Effect]) -> bool {
    effects.contains(&Effect::StagesFiles) && !matches!(name, "design_block.place" | "design_block.place_linked")
}

pub fn script_refusal(effects: &[Effect], args: &[ArgDef]) -> Option<&'static str> {
    if effects.contains(&Effect::RunsSimulator) {
        return Some("it starts the simulator, a separate program");
    }
    if effects.contains(&Effect::RunsGit) {
        return Some("it runs Git on the project folder");
    }
    if effects.contains(&Effect::DownloadsPart) {
        return Some("it downloads a part from the network; use kelvin.parts.import");
    }
    if args.iter().any(|arg| matches!(arg.file, Some(FileArg::Path | FileArg::TextPath))) {
        return Some("it reads or writes a file, and scripts have no file system");
    }
    None
}

pub fn needs_plan(name: &str, effects: &[Effect], args: &[ArgDef]) -> bool {
    script_refusal(effects, args).is_some() || stages_files(name, effects) || args.iter().any(|arg| arg.required && arg.file == Some(FileArg::Reads))
}

pub fn engine_docs() -> Vec<Doc> {
    let queries = QUERIES.iter().chain(VCS_QUERIES).map(|def| doc(def.name, if needs_plan(def.name, def.effects, def.args) { "plan" } else { "query" }, def.description, def.args));
    let commands = COMMANDS.iter().map(|def| doc(def.name, if needs_plan(def.name, def.effects, def.args) { "plan" } else { "edit" }, def.description, def.args));
    let vcs = VCS_COMMANDS.iter().map(|def| doc(def.name, "plan", def.description, def.args));
    let projects = PROJECT_OPS.iter().map(|def| doc(def.name, "plan", def.description, def.args));
    let steps = ROUTE_STEPS.iter().map(|def| doc(def.name, "full", def.description, def.args));
    queries.chain(commands).chain(vcs).chain(projects).chain(steps).collect()
}

pub fn external_operation(name: &str) -> Option<Doc> {
    if let Some(op) = PROJECT_OPS.iter().find(|op| op.name == name) {
        return Some(doc(name, "plan", op.description, op.args));
    }
    ROUTE_STEPS.iter().find(|op| op.name == name).map(|op| doc(name, "full", op.description, op.args))
}

fn doc(name: &str, via: &'static str, about: &str, args: &[ArgDef]) -> Doc {
    let mut seen = std::collections::HashSet::new();
    let args = args.iter().filter(|def| seen.insert(def.name)).map(|def| arg(name, def)).collect();
    Doc { name: name.to_owned(), via, about: in_units(&squash(about)), args }
}

fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn in_units(text: &str) -> String {
    ["in schematic units (100 nm)", "in schematic units", "in internal units"].iter().fold(text.to_owned(), |text, phrase| text.replace(phrase, "in nanometres"))
}

fn default_with_mm(default: &str, unit: Measure) -> String {
    match (unit, default.parse::<f64>()) {
        (Measure::Nm, Ok(value)) => format!("{default} (\"{}mm\")", value / 1e6),
        (Measure::Sch, Ok(value)) => format!("{} (\"{}mm\")", value * 100.0, value / 1e4),
        (Measure::Mm, Ok(value)) => format!("{} (\"{value}mm\")", value * 1e6),
        _ => default.to_owned(),
    }
}

const CLASS_ROWS: &str = "[{name, clearance?, track_width?, via_diameter?, via_drill?}]";
const SEVERITIES: &str = r#"{rule_key: "error"|"warning"|"ignore"}"#;
const TEARDROP: &str = "{max_length?, max_width?, length_ratio?, width_ratio?, ...}";
const MEANDER: &str = "{min_amplitude?, max_amplitude?, spacing?, corner_style?, ...}";

const SHAPES: [(&str, &str, &str); 31] = [
    ("text_variables.set", "variables", r#"{NAME: "value"}"#),
    ("net_classes.set", "classes", CLASS_ROWS),
    ("net_classes.set", "patterns", "[{pattern, netclass}]"),
    ("net_classes.merge", "classes", CLASS_ROWS),
    ("drc_severities.set", "severities", SEVERITIES),
    ("erc_severities.set", "severities", SEVERITIES),
    ("constraints.set", "zones_allow_external_fillets", "bool"),
    ("constraints.set", "use_height_for_length_calcs", "bool"),
    ("predefined_sizes.set", "track_widths", "[nm]"),
    ("predefined_sizes.set", "via_dimensions", "[{diameter, drill}]"),
    ("predefined_sizes.set", "diff_pair_dimensions", "[{width, gap, via_gap?}]"),
    ("board_stackup.set", "items", "[{layer|dielectric_id, type_name?, sublayers?: [{thickness?, material?}]}]"),
    ("board_layers.set", "layers", "[{id, name?, type?, enabled?}]"),
    ("board.set_enabled_layers", "layers", r#"["User.1"]"#),
    ("zone_hatch_offsets.set", "layers", "[{layer, offset: [x,y]|null}]"),
    ("bus_aliases.set", "aliases", "[{name, members: [net]}]"),
    ("field_name_templates.set", "templates", "[{name, visible?, url?}]"),
    ("component_classes.set", "assignments", "[{component_class, match_all, conditions: [{type, primary, secondary}]}]"),
    ("pin_map.set", "pin_map", "12x12 levels 0..3"),
    ("tuning_profiles.set", "renames", "{old_name: new_name}"),
    ("teardrops.set", "round", TEARDROP),
    ("teardrops.set", "rect", TEARDROP),
    ("teardrops.set", "track", TEARDROP),
    ("tuning_patterns.set", "single_track", MEANDER),
    ("tuning_patterns.set", "diff_pair", MEANDER),
    ("tuning_patterns.set", "diff_pair_skew", MEANDER),
    ("board_formatting.set", "dash_ratio", "number"),
    ("board_formatting.set", "gap_ratio", "number"),
    ("mask_paste.set", "solder_paste_margin_ratio", "number"),
    ("schematic_formatting.set", "text_offset_ratio", "number"),
    ("schematic_formatting.set", "label_size_ratio", "number"),
];

pub fn arg(command: &str, def: &ArgDef) -> DocArg {
    let kind = match def.kind {
        ArgKind::Id => "id",
        ArgKind::Ids => "id[]",
        ArgKind::Text => "text",
        ArgKind::Texts => "text[]",
        ArgKind::Integer | ArgKind::Length => "int",
        ArgKind::Box => "[x1,y1,x2,y2]",
        ArgKind::Json => "json",
        ArgKind::Bool => "bool",
        ArgKind::Point => "[x,y]",
        ArgKind::Points => "[x,y][]",
        ArgKind::Anchor => "[x,y] or \"REF:PIN\"",
        ArgKind::Anchors => "anchor[]",
        ArgKind::Angle => "0|90|180|270",
        ArgKind::FieldEdits => "{reference,field,value}[]",
        ArgKind::Number => "number",
    };
    let unit = measure(command, def);
    let kind = doc_kind(unit, def.kind).unwrap_or(kind);
    let kind = if def.values.is_empty() { kind.to_owned() } else { def.values.join("|") };
    let kind = SHAPES.iter().find(|(op, name, _)| *op == command && *name == def.name).map_or(kind, |(_, _, shape)| (*shape).to_owned());
    let need = match (def.required, def.default) {
        (true, _) => "required",
        (false, Some(_)) => "has default",
        (false, None) => "optional",
    };
    let description = match unit {
        Measure::Mm => squash(def.description).replace("in millimetres", "in nanometres"),
        _ => in_units(&squash(def.description)),
    };
    let about = match def.default {
        Some(default) => format!("{description} Default {}.", default_with_mm(default, unit)),
        None => description,
    };
    DocArg { name: def.name.to_owned(), kind, need, about }
}

pub fn unknown_name(error: AxError, name: &str, what: &str) -> AxError {
    let redirect = crate::core::instead_of(name);
    if !redirect.is_empty() {
        return AxError { hint: redirect.trim().to_owned(), ..error };
    }
    let words = name.replace(['.', '_'], " ");
    let mut docs = engine_docs();
    match what {
        "query" => docs.retain(|doc| crate::core::find_query(&doc.name).is_some()),
        "command" => docs.retain(|doc| crate::core::find_command(&doc.name).is_some()),
        _ => {}
    }
    match search(&docs, &words, 1, 0) {
        (0, _) => AxError { hint: format!("search with words of what the {what} does, such as the object (track, zone, symbol) and the action (move, set, add)"), ..error },
        (_, closest) => {
            let nearest = closest.first().map(|doc| doc.name.clone()).unwrap_or_default();
            AxError { hint: format!("the nearest {what} is `{nearest}`; search shows its arguments"), ..error }.then(Hint::new("search", "names with these words").arg("query", nearest))
        }
    }
}

pub fn search<'d>(docs: &'d [Doc], query: &str, limit: usize, from: usize) -> (usize, Vec<&'d Doc>) {
    let pool: Vec<&Doc> = docs.iter().collect();
    let found = merged(&needs(&pool, query, |_, _| true));
    let total = found.len();
    (total, found.into_iter().skip(from).take(limit).collect())
}

#[derive(Debug)]
pub struct Need<'d> {
    pub text: String,
    pub limit: bool,
    pub wants_edit: bool,
    pub guided: bool,
    pub choices: Vec<(&'static str, &'static str)>,
    pub read_as: Option<String>,
    pub hits: Vec<&'d Doc>,
}

pub fn needs<'d>(docs: &[&'d Doc], query: &str, in_scope: impl Fn(&Doc, &str) -> bool) -> Vec<Need<'d>> {
    SearchIndex::default().needs(docs, query, in_scope)
}

pub fn merged<'d>(needs: &[Need<'d>]) -> Vec<&'d Doc> {
    let mut seen = std::collections::HashSet::new();
    let mut found: Vec<&Doc> = needs.iter().filter_map(|need| need.hits.first().copied()).filter(|doc| seen.insert(doc.name.as_str())).collect();
    let mut left: Vec<std::slice::Iter<&Doc>> = needs.iter().map(|need| need.hits.iter()).collect();
    loop {
        let before = found.len();
        for candidates in &mut left {
            if let Some(&doc) = candidates.find(|doc| seen.insert(doc.name.as_str())) {
                found.push(doc);
            }
        }
        if found.len() == before {
            return found;
        }
    }
}

const STOP_WORDS: [&str; 28] = [
    "a", "an", "the", "to", "of", "on", "and", "or", "for", "with", "by", "from", "i", "my", "me", "it", "its", "this", "that", "these", "those", "please", "can", "you", "is", "are", "their", "them",
];
const READ_VERBS: [&str; 9] = ["show", "check", "measure", "count", "find", "search", "review", "report", "compare"];
const WRITE_VERBS: [&str; 29] = [
    "hide", "unhide", "change", "add", "place", "move", "delete", "rename", "lock", "unlock", "route", "autoroute", "unroute", "fill", "rotate", "flip", "export", "finish", "connect", "assign", "annotate", "fix", "duplicate", "merge", "replace", "swap", "stitch", "tidy", "import",
];
const OTHER_VERBS: [&str; 7] = ["run", "make", "open", "save", "pick", "simulate", "render"];
const IMPERATIVES: &[&str] = &[
    "align", "apply", "bring", "clear", "collapse", "combine", "commit", "configure", "convert", "cut", "define", "disable", "discard", "download", "draw", "drop",
    "enable", "group", "ignore", "install", "make", "paste", "push", "register", "restore", "reverse", "revert", "rip", "save", "split", "switch", "toggle", "turn",
    "undo", "ungroup", "upload", "waive", "write",
];
const NOUNS: [&str; 43] = [
    "reference", "value", "field", "footprint", "label", "net", "track", "via", "zone", "drill", "class", "minimum", "clearance", "pad", "silkscreen", "violation", "fab", "bom", "placement", "symbol", "sheet", "wire", "library", "outline", "width", "size", "diameter", "board", "schematic", "drc", "erc", "text", "pair", "differential", "rule", "constraint", "keepout", "area", "mounting", "project", "visible", "layer", "panel",
];
const SAME: &[(&str, &str)] = &[
    ("list", "show"), ("display", "show"), ("view", "show"), ("see", "show"), ("get", "show"), ("print", "show"), ("read", "show"), ("what", "show"), ("which", "show"), ("where", "show"), ("tell", "show"), ("inspect", "show"),
    ("locate", "find"), ("lookup", "find"), ("look", "find"), ("select", "show"), ("spin", "rotate"), ("signal", "net"),
    ("caption", "label"), ("attribute", "property"), ("enumerate", "show"), ("fetch", "show"), ("retrieve", "show"), ("describe", "show"), ("identify", "show"),
    ("calculate", "measure"), ("compute", "measure"), ("estimate", "measure"), ("ampere", "amp"), ("amperes", "amp"), ("wide", "width"), ("violate", "violation"),
    ("verify", "check"), ("validate", "check"), ("audit", "review"), ("diagnose", "check"),
    ("produce", "export"), ("generate", "export"), ("output", "export"), ("join", "connect"), ("renumber", "annotate"),
    ("invisible", "hide"), ("hidden", "hide"), ("conceal", "hide"), ("suppress", "hide"),
    ("smallest", "minimum"), ("narrowest", "minimum"), ("thinnest", "minimum"), ("tightest", "minimum"),
    ("enlarge", "change"), ("shrink", "change"), ("bigger", "change"), ("larger", "change"), ("smaller", "change"),
    ("widen", "change"), ("increase", "change"), ("reduce", "change"), ("decrease", "change"),
    ("automatically", "automatic"), ("auto", "automatic"), ("unwritten", "unsaved"), ("modification", "change"),
    ("set", "change"), ("edit", "change"), ("modify", "change"), ("update", "change"), ("adjust", "change"), ("resize", "change"),
    ("create", "add"), ("insert", "add"), ("new", "add"), ("put", "place"), ("shift", "move"), ("nudge", "move"), ("reposition", "move"), ("remove", "delete"), ("erase", "delete"), ("refill", "fill"), ("repour", "fill"),
    ("netclass", "class"), ("ref", "reference"), ("refdes", "reference"), ("designator", "reference"), ("component", "footprint"), ("part", "footprint"), ("trace", "track"), ("silk", "silkscreen"), ("hole", "drill"), ("min", "minimum"), ("error", "violation"), ("gerber", "fab"), ("fabrication", "fab"), ("manufacturing", "fab"),
    ("connector", "footprint"), ("capacitor", "footprint"), ("resistor", "footprint"), ("panelize", "panel"), ("panelise", "panel"),
];
const REFERENCE_PREFIXES: &[&str] = &["r", "c", "u", "j", "q", "d", "l", "p", "k", "y", "x", "h", "tp", "sw", "fb", "cn", "led", "ic", "f", "rv", "rp", "rn", "jp", "bt", "xtal"];

fn stem(word: &str) -> &str {
    word.strip_suffix("ing").filter(|stem| stem.len() > 3).or_else(|| word.strip_suffix('s').filter(|stem| stem.len() > 2)).unwrap_or(word)
}

fn known_word(word: &str) -> Option<&'static str> {
    let same = SAME.iter().copied().find(|(said, _)| *said == word).map(|(_, meant)| meant);
    same.or_else(|| READ_VERBS.into_iter().chain(WRITE_VERBS).chain(OTHER_VERBS).chain(NOUNS).find(|held| *held == word))
}

fn canonical(word: &str) -> String {
    let stem = stem(word);
    let longer = format!("{stem}e");
    let shorter = word.strip_suffix("es").unwrap_or(word);
    let singular = word.strip_suffix("ies").map(|head| format!("{head}y"));
    [word, stem, &longer, shorter].into_iter().chain(singular.as_deref()).find_map(known_word).map_or_else(|| stem.to_owned(), str::to_owned)
}

fn is_verb(word: &str) -> bool {
    let word = canonical(word);
    READ_VERBS.into_iter().chain(WRITE_VERBS).chain(OTHER_VERBS).any(|verb| verb == word)
}

fn is_reference(word: &str) -> bool {
    word.find(|c: char| c.is_ascii_digit()).is_some_and(|at| REFERENCE_PREFIXES.contains(&&word[..at]) && word[at..].bytes().all(|byte| byte.is_ascii_digit()))
}

fn split_words(text: &str) -> impl Iterator<Item = String> {
    text.split(|c: char| !c.is_alphanumeric()).map(str::to_lowercase).filter(|word| !word.is_empty() && !STOP_WORDS.contains(&word.as_str()))
}

fn lexical_words(text: &str) -> Vec<String> {
    let counts = |word: &String| word.chars().count() > 1 && !is_reference(word) && !["mm", "mil"].contains(&word.as_str());
    split_words(text).filter(|word| counts(word) && (word == "3d" || !word.starts_with(|c: char| c.is_ascii_digit()))).collect()
}

const LEADING_LIMITS: &[&str] = &["do not ", "don't ", "don’t ", "dont ", "never ", "without ", "avoid ", "except ", "but ", "instead of ", "rather than "];
const FOLLOWING_LIMITS: [&str; 4] = ["keep ", "leave ", "no ", "while "];
const INNER_LIMITS: &[&str] = &[" and leave ", " and keep ", " while keeping ", " while leaving "];

fn preview_only(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("dry run") || lower.contains("dry-run") || lower.split_whitespace().any(|word| word == "preview")
}

impl Need<'_> {
    pub fn requests_preview(&self) -> bool {
        preview_only(&self.text)
    }
}

fn joined_verbs(part: &str) -> Vec<&str> {
    let lower = part.to_ascii_lowercase();
    let opens = |text: &str| text.split_whitespace().next().is_some_and(is_verb) && text.split_whitespace().count() > 1;
    let mut start = 0;
    let mut pieces = Vec::new();
    for (at, join) in lower.match_indices(" and ") {
        let after = at + join.len();
        if opens(&lower[start..at]) && opens(&lower[after..]) {
            pieces.push(&part[start..at]);
            start = after;
        }
    }
    pieces.push(&part[start..]);
    pieces
}

fn starts_limit(text: &str) -> bool {
    LEADING_LIMITS.iter().any(|prefix| {
        let Some(rest) = text.strip_prefix(prefix) else { return false };
        let rest = rest.strip_prefix("yet ").unwrap_or(rest);
        !matches!(*prefix, "don't " | "don’t " | "dont " | "do not ") || !rest.starts_with("have ")
    })
}

fn clauses(query: &str) -> Vec<(String, bool)> {
    let marked = query.replace(" and then ", ";").replace(" then ", ";");
    let mut found: Vec<(String, bool)> = Vec::new();
    let mut comma = false;
    for separated in marked.split_inclusive([';', ',', '\n']) {
        let mut continues = comma;
        comma = separated.ends_with(',');
        let clause = separated.trim_end_matches([';', ',', '\n']);
        for part in joined_verbs(clause) {
            let lower = part.to_ascii_lowercase();
            let cut = INNER_LIMITS.iter().filter_map(|limit| lower.find(limit))
                .chain(lower.match_indices(' ').filter_map(|(at, _)| starts_limit(&lower[at + 1..]).then_some(at)))
                .min().unwrap_or(part.len());
            for piece in [&part[..cut], &part[cut..]] {
                let mut text = piece.trim().trim_end_matches(['.', '?', '!']);
                for lead in ["and ", "then "] {
                    text = text.strip_prefix(lead).unwrap_or(text);
                }
                if text.is_empty() {
                    continue;
                }
                let lower = text.to_ascii_lowercase();
                let limit = starts_limit(&lower)
                    || (!found.is_empty() && (matches!(lower.as_str(), "preview only" | "dry run" | "dry-run")
                        || !lower.starts_with("no connect") && FOLLOWING_LIMITS.iter().any(|lead| lower.starts_with(lead))));
                match found.last_mut() {
                    Some((before, _)) if continues && !limit && (lexical_words(text).is_empty()
                        || (before.split_whitespace().last().is_some_and(|name| is_reference(&name.to_ascii_lowercase()))
                            && lower.split_whitespace().next().is_some_and(is_reference))) => {
                        before.push_str(", ");
                        before.push_str(text);
                    }
                    _ => found.push((text.to_owned(), limit)),
                }
                continues = false;
            }
        }
    }
    found
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Access {
    Reads,
    Changes,
}

const PROJECT_READS: [&str; 4] = ["project.templates", "project.recent", "project.tree", "project.rescue_candidates"];
const SCRIPT_WRITES: [&str; 16] = ["kelvin.patch", "kelvin.blender.open", "kelvin.tryCopper", "kelvin.tryLabels", "kelvin.board.pour", "kelvin.lib.create", "kelvin.setup", "kelvin.apply", "kelvin.build", "kelvin.attempt", "kelvin.export", "kelvin.panel.write", "kelvin.parts.import", "kelvin.parts.create", "kelvin.board.setOutline", "kelvin.shape"];

fn access(name: &str) -> Option<Access> {
    let under = |group: &str| name.strip_prefix(group).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'));
    if matches!(name, "board.find" | "board.find_footprint") || QUERIES.iter().chain(VCS_QUERIES).any(|def| def.name == name) {
        Some(Access::Reads)
    } else if COMMANDS.iter().any(|def| def.name == name) || VCS_COMMANDS.iter().any(|def| def.name == name) || ROUTE_STEPS.iter().any(|def| def.name == name) {
        Some(Access::Changes)
    } else if PROJECT_OPS.iter().any(|def| def.name == name) {
        Some(if PROJECT_READS.contains(&name) { Access::Reads } else { Access::Changes })
    } else if name.starts_with("kelvin.") {
        Some(if name == "kelvin.fab" || SCRIPT_WRITES.iter().any(|group| under(group)) { Access::Changes } else { Access::Reads })
    } else {
        match name {
            "save" | "undo" | "edit" | "do" | "job.run" => Some(Access::Changes),
            "render" | "check" | "find" | "summary" | "setup" => Some(Access::Reads),
            _ => None,
        }
    }
}

fn intent(words: &[String]) -> Option<Access> {
    let writes = |word: &String| WRITE_VERBS.contains(&word.as_str());
    let first = words.iter().find(|word| writes(word) || READ_VERBS.contains(&word.as_str()))?;
    let looks_up = first == "find" || first == "search";
    Some(if writes(first) || (looks_up && words.iter().any(writes)) { Access::Changes } else { Access::Reads })
}

fn asked_access(clause: &str, words: &[String], before: Option<Access>) -> Option<Access> {
    let first = clause.split_whitespace().next().unwrap_or_default();
    if first == "commit" && matches!(words.get(1).map(String::as_str), Some("history" | "log" | "list" | "author" | "message" | "hash" | "diff")) {
        return Some(Access::Reads);
    }
    if first == "draw" && [" to select ", " to pick ", " for selection", " lasso"].iter().any(|purpose| clause.contains(purpose))
        || first == "will" && !clause.starts_with("will you ")
    {
        return Some(Access::Reads);
    }
    if clause.starts_with("get rid of ") || first.starts_with("un-") || IMPERATIVES.contains(&first) {
        return Some(Access::Changes);
    }
    if matches!(first, "is" | "are" | "does" | "did" | "has" | "any" | "why" | "which" | "whose" | "pick" | "look" | "select" | "search" | "display" | "list" | "scan" | "locate" | "summarize")
        || (first == "copy" && words.iter().any(|word| matches!(word.as_str(), "summary" | "report")))
        || ["give me ", "how many ", "how much ", "how wide ", "how thick ", "how far ", "how long ", "have i ", "have we ", "work out ", "if i ", "if we ", "before i ", "before we "].iter().any(|opening| clause.starts_with(opening))
    {
        return Some(Access::Reads);
    }
    let verbless = !words.iter().any(|word| is_verb(word));
    let question = verbless && clause.starts_with("how ");
    intent(words).or(question.then_some(Access::Reads)).or(before.filter(|_| verbless))
}

fn distance(a: &str, b: &str) -> usize {
    if a == b {
        return 0;
    }
    if a.len().max(b.len()) > 128 || a.len().abs_diff(b.len()) > 8 {
        return usize::MAX;
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut rows = vec![vec![0; b.len() + 1]; a.len() + 1];
    for (i, row) in rows.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in rows[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let change = usize::from(a[i - 1] != b[j - 1]);
            rows[i][j] = (rows[i - 1][j] + 1).min(rows[i][j - 1] + 1).min(rows[i - 1][j - 1] + change);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                rows[i][j] = rows[i][j].min(rows[i - 2][j - 2] + 1);
            }
        }
    }
    rows[a.len()][b.len()]
}

struct Asked {
    whole: String,
    tokens: Vec<String>,
    words: Vec<String>,
    canonical: Vec<String>,
    access: Option<Access>,
    unmatched: bool,
    read_as: Option<String>,
}

impl Asked {
    fn of(text: &str, vocabulary: &Vocabulary, before: Option<Access>) -> Asked {
        let whole = text.trim().to_lowercase();
        let mut tokens: Vec<String> = whole
            .split(|c: char| !(c.is_alphanumeric() || c == '.' || c == '_'))
            .map(|token| token.trim_matches('.'))
            .filter(|token| token.contains(['.', '_']))
            .map(str::to_owned)
            .collect();
        let mut read_as = None;
        for token in &mut tokens {
            if let Some(name) = vocabulary.spelled_name(token) {
                *token = name.to_lowercase();
                read_as = Some(name.to_owned());
            }
        }
        let phrases = discovery::phrases(&whole);
        let mut words = lexical_words(&phrases);
        let dotted = |word: &str| whole.split_whitespace().any(|token| token.contains(['.', '_']) && token.contains(word));
        for word in &mut words {
            if !vocabulary.knows(word) && !dotted(word) && let Some(meant) = vocabulary.spelled(word) {
                read_as = Some(format!("{word} as {meant}"));
                *word = meant;
            }
        }
        let canonical: Vec<String> = split_words(&phrases.replace(" in place", ""))
            .flat_map(|word| {
                if is_reference(&word) {
                    vec!["footprint".to_owned(), "@ref".to_owned()]
                } else if !vocabulary.knows(&word) && let Some(meant) = words.iter().find(|held| distance(held, &word) <= 2 && !whole.contains(held.as_str())) {
                    vec![self::canonical(meant)]
                } else {
                    vec![self::canonical(&word)]
                }
            })
            .collect();
        let content: Vec<&String> = words.iter().filter(|word| !is_verb(word)).collect();
        let known = content.iter().filter(|word| vocabulary.knows(word)).count();
        let named = content.iter().filter(|word| vocabulary.named(word)).count();
        let unmatched = !content.is_empty() && (known * 2 < content.len() || (named == 0 && known * 2 <= content.len()));
        let access = asked_access(&whole, &canonical, before);
        Asked { whole, tokens, words, canonical, access, unmatched, read_as }
    }

    fn names(&self, lower: &str) -> bool {
        lower == self.whole || self.tokens.iter().any(|token| token == lower)
    }

    fn has(&self, pattern: &str) -> bool {
        pattern.split(' ').all(|wanted| self.canonical.iter().any(|held| held == wanted))
    }
}

use guidance::{Choices, Suggestions, guide_scores};

struct Ranked<'d> {
    hits: Vec<&'d Doc>,
    guided: bool,
    choices: Choices,
}

fn ranked<'d>(docs: &[Indexed<'d, '_>], vocabulary: &Vocabulary, asked: &Asked, intents: &std::collections::HashMap<&str, u32>, structured: Option<&[u32]>, suggestions: &Suggestions) -> Ranked<'d> {
    let guide = &suggestions.scores;
    let choices = suggestions.choices;
    let lexical = vocabulary.lexical(docs, &asked.words);
    let led = guide.values().any(|&score| score >= guidance::INTENT_SCORE - 8);
    let wrong_direction = asked.canonical.iter().find_map(|word| match word.as_str() {
        "import" => Some("export"),
        "export" | "write" | "save" => Some("import"),
        _ => None,
    });
    let mut scored: Vec<((bool, bool, usize, u32, usize), &Doc)> = docs
        .iter()
        .zip(lexical)
        .filter_map(|(&(doc, terms), (matched, mut score))| {
            let exact = asked.names(&terms.lower) && !(led && doc.name.starts_with(char::is_uppercase));
            let guided = guide.get(doc.name.as_str()).copied().unwrap_or_default();
            let fits = match (asked.access, terms.access) {
                (Some(Access::Changes), Some(Access::Reads)) if guided != 0 && wrong_direction == Some("import") && terms.lower.contains(".export") => true,
                (Some(wanted), Some(does)) => wanted == does,
                _ => true,
            };
            let intent = intents.get(doc.name.as_str()).copied();
            score = match structured {
                Some(scores) => scores[terms.at].saturating_add(intent.unwrap_or_default() / 25 * 8).saturating_add(score / 5),
                None => score.saturating_add(intent.unwrap_or_default()),
            };
            let found = exact || guided > 0 || ((matched > 0 || intent.is_some()) && !asked.unmatched);
            let flexible = structured.is_some() && !choices.iter().any(|(name, _)| *name == doc.name);
            let strict_guide = if flexible && asked.words.len() > 4 && guided < 40 { 0 } else { guided };
            if flexible {
                score = score.saturating_add(guided as u32 * 10_000);
                if !fits {
                    score = if asked.access == Some(Access::Reads) { score / 2 } else { score / 4 * 3 };
                }
            }
            let opposite = wrong_direction.is_some_and(|word| terms.lower.split(['.', '_', ' ']).any(|part| part == word));
            let aligned = !opposite && (fits || flexible && strict_guide == 0);
            found.then_some(((exact, aligned, strict_guide, score, matched), doc))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.name.len().cmp(&b.1.name.len())).then(a.1.name.cmp(&b.1.name)));
    if led {
        let intent_score = |doc: &Doc| guide.get(doc.name.as_str()).copied().filter(|&score| score >= guidance::INTENT_SCORE - 8).unwrap_or_default();
        scored.sort_by_key(|(_, doc)| std::cmp::Reverse(intent_score(doc)));
    }
    if asked.access == Some(Access::Reads)
        && scored.first().is_some_and(|((exact, ..), doc)| !exact && access(&doc.name) == Some(Access::Changes))
        && let Some(first) = scored.iter().position(|(_, doc)| access(&doc.name) != Some(Access::Changes))
    {
        scored[..=first].rotate_right(1);
    }
    let guided = scored.first().is_some_and(|(_, doc)| guide.contains_key(doc.name.as_str()));
    Ranked { hits: scored.into_iter().map(|(_, doc)| doc).collect(), guided, choices }
}

const RECIPES: &str = include_str!("recipes.tsv");

pub fn recipe_for(query: &str) -> Option<(&'static str, &'static str)> {
    let parts = clauses(query);
    if parts.iter().any(|(text, limit)| *limit || preview_only(text)) {
        return None;
    }
    let words: Vec<String> = split_words(query).collect();
    let mut before = None;
    let only_reads = parts.iter().all(|(clause, _)| {
        before = asked_access(&clause.to_lowercase(), &split_words(clause).map(|word| canonical(&word)).collect::<Vec<_>>(), before);
        before == Some(Access::Reads)
    });
    let has = |terms: &[&str]| words.iter().any(|word| terms.contains(&canonical(word).as_str()));
    if has(&["delete", "clear", "unfill", "unroute", "uninstall", "detach", "unlink", "discard"]) {
        return None;
    }
    if !only_reads && has(&["route", "autoroute"]) && has(&["resume", "continue"]) {
        return Some(("resume the stopped run with its returned continue_id", r#"do {code: "kelvin.apply('board.autoroute', {continue_id: 'c_…'})"}"#));
    }
    if !only_reads && has(&["rule"]) && has(&["approve", "approval", "expected"]) {
        return Some(("only after reviewing every change in rule_diff, use the returned rule_id without repeating the edit", r#"do {save: true, expected_rules: "rules-…"}"#));
    }
    if !only_reads && (has(&["fanout"]) || has(&["pad"]) && (has(&["plane"]) || has(&["fan"]) && has(&["out"]))) {
        return Some(("preview local pad connections on the requested nets before exporting", r#"do {code: "return kelvin.apply('board.fanout', {nets:['GND'], max_distance_mm:1, preview:true})"}"#));
    }
    let routes = has(&["route", "autoroute"]);
    let impedance = has(&["impedance"]) && has(&["target", "ohm", "change"]);
    let house = has(&["preset"]) && has(&["stackup", "fab", "jlcpcb", "pcbway", "oshpark"]);
    if !only_reads && !routes && impedance && !house {
        return Some(("solve against the current stackup for an existing class", r#"do {code: "return kelvin.setup({impedance_targets: [{netclass: 'Bus', ohms: 50}]}).impedance_report"}"#));
    }
    if !only_reads && !routes && house && !impedance {
        return Some(("apply only a stackup preset to a clean project", r#"do {setup: {board_stackup: {preset: "jlcpcb-4-7628"}}}"#));
    }
    if !only_reads && !routes && house {
        return Some(("set a board house stackup and target impedance in one call", r#"do {code: "return kelvin.setup({board_stackup: {preset: 'jlcpcb-4-7628'}, net_classes: {classes: [{name: 'Bus'}]}, impedance_targets: [{netclass: 'Bus', ohms: 50}]}).impedance_report"}"#));
    }
    let makes = has(&["add", "register", "make"]) && has(&["footprint", "symbol"]) && !has(&["place", "board"]);
    if !only_reads && makes && has(&["package", "qfn", "bga", "soic", "header", "pitch", "automatic", "dip"]) {
        if has(&["dip"]) {
            return Some(("preview a dual in-line package. Pins count down the left then up the right", r#"do {preview:true, code:"return kelvin.lib.create({register:true,name:'Example',package:{type:'dip',pins:8,pitch:2.54,row_spacing:7.62,body:[6.4,9.8],pad:[1.6,1.6],drill:0.8},pins:['A','B','C','D','E','F','G','H'],pin_type:'passive'})"}"#));
        }
        if has(&["qfn"]) {
            return Some(("preview a QFN example with placeholder pins. Use the datasheet for names and electrical types", r#"do {preview: true, code: "return kelvin.lib.create({register: true, name:'Example', package:{type:'qfn', pins:16, pitch:0.5, span:[2.9,3.1], lead_length:[0.3,0.5], lead_width:[0.18,0.3], exposed_pad:[1.7,1.7]}, pin_type:'passive', pins:Array.from({length:17},(_,i)=>'P'+(i+1))})"}"#));
        }
        if has(&["bga"]) {
            return Some(("preview a BGA example with placeholder pins. Use the datasheet for names and electrical types", r#"do {preview: true, code: "return kelvin.lib.create({register: true, name:'Example', package:{type:'bga', rows:3, columns:4, pitch:0.8, body:[4,3], ball:0.4, depopulated:['B2']}, pin_type:'passive', pins:Array.from({length:11},(_,i)=>'P'+(i+1))})"}"#));
        }
        if has(&["soic"]) {
            return Some(("preview a SOIC example with placeholder pins. Use the datasheet for names and electrical types", r#"do {preview: true, code: "return kelvin.lib.create({register: true, name:'Example', package:{type:'soic', pins:10, pitch:1.27, body:[3.91,6.3], span:[5.8,6.2], lead_length:[0.4,1.27], lead_width:[0.31,0.51]}, pin_type:'passive', pins:Array.from({length:10},(_,i)=>'P'+(i+1))})"}"#));
        }
        return Some(("preview a connector example before writing the project library", r#"do {preview: true, code: "return kelvin.lib.create({register: true, name: 'Header', reference: 'J', package: {type: 'connector', rows: 1, columns: 3, pitch: 2.54, body: [7.62, 2.54], pad: [1.6, 1.6], drill: 0.8}, pins: ['SIG', 'PWR', 'GND'], pin_type: 'passive'})"}"#));
    }
    let changes = |calls: &str| {
        ["save:true", "undo:"].iter().any(|mark| calls.contains(mark))
            || calls.match_indices("kelvin.").any(|(at, _)| {
                let name = calls[at..].split(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_')).next().unwrap_or_default();
                access(name.trim_end_matches('.')) == Some(Access::Changes)
            })
    };
    let mut best: Option<(usize, &'static str, &'static str)> = None;
    for line in RECIPES.lines() {
        let mut cols = line.split('\t');
        let (Some(wanted), Some(title), Some(calls)) = (cols.next(), cols.next(), cols.next()) else { continue };
        let groups = wanted.split('|').map(|group| {
            split_words(group).filter(|word| words.iter().any(|held| held == word || stem(held) == stem(word))).count()
        });
        let Some(matched) = groups.map(|n| (n > 0).then_some(n)).sum::<Option<usize>>() else { continue };
        if matched >= 2 && best.as_ref().is_none_or(|(held, _, _)| matched > *held) && !(only_reads && changes(calls)) {
            best = Some((matched, title, calls));
        }
    }
    best.map(|(_, title, calls)| (title, calls))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OperationGuide {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub example: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effect: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub call: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub returns: Option<&'static str>,
}

const EXAMPLES: [(&str, &str, &str); 13] = [
    (
        "kelvin.lib.create",
        r#"return kelvin.lib.create({library:"Local", name:"Header", reference:"J", package:{type:"connector", rows:1, columns:3, pitch:2.54, body:[7.62,2.54], pad:[1.6,1.6], drill:0.8}, pins:[{number:1, name:"SIG", type:"passive"}, {number:2, name:"PWR", type:"passive"}, {number:3, name:"GND", type:"passive"}]})"#,
        r#"Makes the symbol and footprint together. Add picture:true to see both. library names a registered library; in a fresh project pass register: true instead, which writes to the project library kelvin-parts at once (do {preview: true} writes nothing). pins: numbered rows, or ordered names with pin_type: "passive". package type qfn takes pins, pitch, span, lead_length, lead_width; soic pins, pitch, body and span with lead sizes, or land; bga rows, columns, pitch, body, ball. Without package, give pad or pads. Check against the datasheet before fabrication."#,
    ),
    (
        "text_variables.set",
        r#"kelvin.apply("text_variables.set", {variables: {REVISION: "B"}})"#,
        "Replaces every project text variable: read them first and pass back those to keep.",
    ),
    (
        "kelvin.setup",
        r#"kelvin.setup({text_variables: {REVISION: "B"}, title_block: {title: "Node"}})"#,
        r#"Edits the supplied settings together. Use net_classes: {classes: [{name, track_mm, clearance_mm}]} for widths and board_stackup: {copper_mm: [...], dielectric_mm: [...]} for thicknesses front to back. To replace all classes supply replace: true, classes including Default and the complete patterns list. A board house stackup and target impedance: {board_stackup: {preset: "jlcpcb-4-7628"}, net_classes: {classes: [{name: "Bus"}]}, impedance_targets: [{netclass: "Bus", ohms: 50}]}. search "board_stackup.apply_preset" lists the preset ids; kelvin.query("setup", {page: "board_stackup"}) and {page: "tuning_profiles"} read the result."#,
    ),
    (
        "kelvin.sim.run",
        r#"kelvin.sim.run({command: ".op"})"#,
        "Simulates the open schematic and takes no netlist file: for a .cir file run kelvin sim netlist FILE --signal 'V(out)' in the shell.",
    ),
    (
        "board.patch_fields",
        r#"kelvin.apply("board.patch_fields", {changes: [{footprint: "pcb:R1", field: "Reference", shown: false}]})"#,
        "Footprint fields: each change sets only `shown` on the field it names; text, place, other fields and their order stay. {preview: true} as the last argument reports and keeps nothing; the disk changes on save.",
    ),
    ("board.footprint_field_table", r#"kelvin.query("board.footprint_field_table", {footprint: "R1"})"#, "Reads one placed footprint's fields; changes nothing."),
    ("constraints.set", r#"kelvin.apply("constraints.set", {min_through_hole_diameter: mm(0.3)})"#, "Board minima, a rule: an argument left out keeps its value; no placed hole, track or via is resized."),
    ("net_classes.merge", r#"kelvin.apply("net_classes.merge", {classes: [{name: "Power", via_drill: mm(0.4)}]})"#, "Sets only the values given, and makes a class that is missing; placed vias keep their size. net_classes.set replaces every class."),
    ("board.set_pad_properties", r#"kelvin.apply("board.set_pad_properties", {selection: ["R1.1"], hole_x: mm(0.9)})"#, "The named pads only; an argument left out keeps its value. A round hole takes hole_x for both axes."),
    ("zone.fill", r#"kelvin.apply("zone.fill", {})"#, "Refills every zone by the project's rules."),
    ("board_item.lock", r#"kelvin.apply("board_item.lock", {ids: ["R1"], mode: "lock"})"#, "mode is lock, unlock or toggle, and toggle when left out: pass it."),
    ("board.tidy_silkscreen", r#"kelvin.apply("board.tidy_silkscreen", {refs: ["R1"]})"#, "Without apply: true it reports the places and moves nothing; locked and hidden labels never move."),
    ("net.rename", "", "Renames on every sheet in one undo step; merge: true, default false, joins a net that already has the new name."),
];

fn paired_read(command: &str) -> Option<String> {
    let page = match command {
        "kelvin.setup" => return Some("kelvin.setup()".to_owned()),
        "board.patch_fields" => return Some(r#"kelvin.query("board.footprint_field_table", {footprint: "R1"})"#.to_owned()),
        "board.edit_footprint_fields" => return Some(r#"const rows = kelvin.query("board.footprint_field_table", {footprint: "R1"}).fields; rows[1].text = "22k"; kelvin.apply("board.edit_footprint_fields", {footprint: "R1", rows})"#.to_owned()),
        "footprint.edit_pads" => return Some(r#"kelvin.query("footprint.pad_table", {document:"Nickname:Name"}).pads lists positions in nm. Move by {number,x,y} or edit a row by id."#.to_owned()),
        "footprint.edit_fields" => return Some(r#"kelvin.query("footprint.field_table", {document: "Nickname:Name"}).fields are the rows to change and pass back"#.to_owned()),
        "symbol.set_fields" => return Some(r#"kelvin.query("symbol.fields")"#.to_owned()),
        "field.set" => return Some(r#"kelvin.find({kind: "field", ref: "R1"})"#.to_owned()),
        "net.rename" => return Some(r#"kelvin.find({kind: "net"})"#.to_owned()),
        "item.set" | "board.set_pad_properties" | "board.edit_zone" => return Some(r#"kelvin.query("item.properties", {id}), with a name such as "R1" or an id from kelvin.find"#.to_owned()),
        "drc_severities.set" => "board_severities",
        "erc_severities.set" => "schematic_severities",
        "viewports_2d.set" | "viewports_3d.set" => "viewports",
        "board.set_title_block" => "title_block",
        "net_classes.merge" => "net_classes",
        other => other.strip_suffix(".set").filter(|page| PAGES.contains(page))?,
    };
    Some(format!("kelvin.query(\"setup\", {{page: {page:?}}})"))
}

pub fn operation_guide(name: &str) -> Option<OperationGuide> {
    let held = EXAMPLES.iter().find(|(op, _, _)| *op == name);
    let example = held.map(|(_, example, _)| *example).filter(|example| !example.is_empty());
    let guide = OperationGuide {
        read: paired_read(name),
        example,
        call: if example.is_none() { invocation::invocation(name) } else { None },
        returns: query_returns::query_returns(name).or_else(|| change_returns::change_returns(name)),
        effect: held.map(|(_, _, effect)| *effect).or_else(|| {
            COMMANDS.iter().find(|op| op.name == name && stages_files(name, op.effects)).map(|_| "Can write files. Undo does not restore files.")
        }),
    };
    (guide.read.is_some() || guide.example.is_some() || guide.effect.is_some() || guide.call.is_some() || guide.returns.is_some()).then_some(guide)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_matches_whole_name_parts_before_the_text() {
        let docs = engine_docs();
        let (_, found) = search(&docs, "move footprint", 50, 0);
        let names: Vec<&str> = found.iter().map(|doc| doc.name.as_str()).collect();
        assert_eq!(names[0], "footprint_item.move");
        assert!(names.contains(&"item.move"));
        assert!(!names.iter().any(|name| name.contains("remove")), "{names:?}");
        assert_eq!(search(&docs, "item.move", 1, 0).1[0].name, "item.move");
    }

    #[test]
    fn each_intent_of_a_query_gets_its_best_matches_and_a_dotted_name_matches_its_parts() {
        let docs = engine_docs();
        let names = |query: &str, limit: usize| -> Vec<String> { search(&docs, query, limit, 0).1.iter().map(|doc| doc.name.clone()).collect() };
        let found = names("refill zones; move footprint field text position", 4);
        assert!(found.contains(&"zone.fill".to_string()), "{found:?}");
        let found = names("edit footprint reference text field position; set track width", 8);
        assert!(found.contains(&"board.edit_footprint_fields".to_string()) && found.contains(&"board_item.set_track_via_properties".to_string()), "{found:?}");
        assert_eq!(names("board_item.move", 1), ["board_item.move_exact"]);
    }

    const SEARCH_NEEDS: &str = include_str!("search_needs.tsv");

    #[test]
    fn search_finds_the_command_for_a_need_in_the_top_three() {
        let docs = engine_docs();
        let mut hit = 0;
        let mut misses = Vec::new();
        let mut rows = 0;
        for line in SEARCH_NEEDS.lines() {
            let cols: Vec<&str> = line.split('\t').collect();
            assert!(cols.len() >= 2, "search_needs row: {line:?}");
            rows += 1;
            let top: Vec<String> = search(&docs, cols[0], 3, 0).1.iter().map(|doc| doc.name.clone()).collect();
            if cols[1..].iter().any(|want| top.iter().any(|held| held == want)) {
                hit += 1;
            } else {
                misses.push(format!("{} -> {top:?} (want {:?})", cols[0], &cols[1..]));
            }
        }
        assert_eq!(rows, 50);
        assert!(hit >= 42, "top-3 hit {hit}/50; misses:\n{}", misses.join("\n"));
    }

    #[test]
    fn recipes_do_not_propose_the_opposite_edit_or_a_different_file_format() {
        for query in ["delete a copper zone", "unfill copper zones", "clear the existing copper from all zones", "remove a net class", "delete the mounting hole", "move the mounting hole", "unroute board tracks", "delete a keepout rule area", "import a footprint from a .kicad_mod file", "write a footprint to a .kicad_mod file"] {
            assert_eq!(recipe_for(query), None, "{query}");
        }
        for (query, title) in [("add a mounting hole", "add a mounting hole"), ("import a netlist file", "import a netlist"), ("save the project files", "save the design"), ("add a keepout rule area", "add a keepout"), ("route all board tracks", "route the open connections")] {
            assert_eq!(recipe_for(query).map(|(title, _)| title), Some(title), "{query}");
        }
    }

    #[test]
    fn a_question_gets_a_reading_recipe_and_never_one_that_writes() {
        assert_eq!(recipe_for("show the project plot settings").map(|(title, _)| title), Some("read the project settings"));
        assert_eq!(recipe_for("show the nets that are unrouted").map(|(title, _)| title), Some("check the nets"));
        for (ask, question) in [("pour a copper zone", "is the copper zone pour filled"), ("make a panel array of boards", "show the panel array of boards"), ("rename the net", "is the net rename saved")] {
            assert!(recipe_for(ask).is_some(), "{ask}");
            assert_eq!(recipe_for(question), None, "{question}");
        }
    }
}
