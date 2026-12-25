use std::collections::{BTreeMap, BTreeSet};
use std::process::ExitCode;

use kelvin_engine::core::{find_command, find_query};
use kelvin_engine::kiid::Kiid;

use crate::source_tree::{is_test_file, listed_sources, worktree_root};

const ALLOW: &str = "xtask/checks/words.txt";
type Hits = BTreeMap<String, usize>;

pub fn run() -> ExitCode {
    let root = worktree_root();
    let glossary = std::fs::read_to_string(root.join("docs/polish/glossary.md")).expect("read the interface glossary");
    let banned = terms(&glossary);
    let allowed = std::fs::read_to_string(root.join(ALLOW)).expect("read the words allow list");
    let mut hits = Hits::new();
    for (file, source) in listed_sources(&root, &["crates/app/src/*.rs"]) {
        if !is_test_file(&file) {
            scan(&file, &source, &banned, &mut hits);
        }
    }
    let problems = evaluate(&hits, &allowed);
    for problem in &problems {
        println!("{problem}");
    }
    println!("words: {} allowed", allowed.lines().count());
    println!("words: {} problems", problems.len());
    if problems.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn terms(glossary: &str) -> Vec<&str> {
    let (_, table) = glossary.split_once("## Terms").expect("the glossary has a Terms table");
    table
        .lines()
        .take_while(|line| !line.starts_with("## "))
        .filter(|line| line.starts_with('|'))
        .skip(2)
        .filter_map(|row| row.split('|').nth(3))
        .flat_map(|cell| cell.split(','))
        .map(str::trim)
        .filter(|term| !term.is_empty() && !term.contains(['(', ')', '"']) && !term.contains("for the document"))
        .collect()
}

fn evaluate(hits: &Hits, allowed: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let mut entries = BTreeSet::new();
    for (i, entry) in allowed.lines().enumerate() {
        if !entries.insert(entry) || !hits.contains_key(entry) {
            problems.push(format!("{ALLOW}:{}: remove stale or duplicate entry {entry}", i + 1));
        }
    }
    for (entry, line) in hits {
        if !entries.contains(entry.as_str()) {
            let mut parts = entry.splitn(3, '|');
            let (file, rule, literal) = (parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap());
            problems.push(format!("{file}:{line}: {rule}: \"{literal}\""));
        }
    }
    problems
}

fn engine_id(word: &str) -> bool {
    let lower = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase());
    let snake = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
    if word.split('.').any(|part| part.split_once('_').is_some_and(|(a, b)| lower(a) && snake(b))) {
        return true;
    }
    let Some((prefix, tail)) = word.trim_start_matches('.').split_once('.') else { return false };
    if lower(prefix) && tail.split_once('.').is_some_and(|(name, _)| snake(name)) {
        return true;
    }
    let name = word.trim_matches('.');
    name.contains('.') && (find_command(name).is_some() || find_query(name).is_some())
}

fn rules(literal: &str, banned: &[&str], mut report: impl FnMut(&'static str)) {
    if banned.iter().any(|phrase| literal.contains(*phrase)) {
        report("term");
    }
    for (needle, rule) in [("...", "ellipsis"), ("Please ", "please"), ("Error!", "error"), ("{slash}", "net")] {
        if literal.contains(needle) {
            report(rule);
        }
    }
    if literal
        .split(|c: char| !c.is_ascii_alphabetic())
        .any(|word| matches!(word.to_ascii_lowercase().as_str(), "colour" | "centre" | "behaviour" | "neighbour" | "grey"))
    {
        report("spelling");
    }
    if literal.split(|c: char| !(c.is_ascii_hexdigit() || c == '-')).any(|part| part.len() == 36 && Kiid::parse(part).is_some()) {
        report("uuid");
    }
    if literal.split(['{', '}']).step_by(2).flat_map(|part| part.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.')))).any(engine_id) {
        report("identifier");
    }
}

fn tokens(source: &str) -> Vec<(&str, usize)> {
    let mut words = Vec::new();
    let (mut at, mut line) = (0, 1);
    while at < source.len() {
        let rest = &source[at..];
        let word = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_';
        let end = if let Some(end) = crate::dup_fn::past_literal(source, at) {
            end
        } else if word(&rest.as_bytes()[0]) {
            at + rest.as_bytes().iter().take_while(|b| word(b)).count()
        } else {
            at + rest.chars().next().unwrap().len_utf8()
        };
        let token = &source[at..end];
        if !token.trim().is_empty() && !token.starts_with("//") && !token.starts_with("/*") {
            words.push((token, line));
        }
        line += token.bytes().filter(|b| *b == b'\n').count();
        at = end;
    }
    words
}

fn literal(token: &str) -> Option<&str> {
    if token.starts_with('"') || token.starts_with("r\"") || token.starts_with("r#") {
        let (_, body) = token.split_once('"')?;
        return body.rsplit_once('"').map(|(value, _)| value);
    }
    None
}

fn scan(file: &str, source: &str, banned: &[&str], hits: &mut Hits) {
    let name = file.rsplit('/').next().unwrap_or(file);
    let pairs = matches!(name, "view.rs" | "pages.rs") || name.starts_with("form");
    let modifiers = !file.contains("/shell/keymap/") && !file.ends_with("/shell/keymap.rs");
    let tokens = tokens(source);
    let mut frames: Vec<usize> = vec![0];
    let mut skip = None;
    for (i, &(token, line)) in tokens.iter().enumerate() {
        let prev = |n| i.checked_sub(n).map_or("", |at| tokens[at].0);
        let next = |n: usize| tokens.get(i + n).map_or("", |t| t.0);
        if skip.is_none() && token == "#" && next(1) == "[" && (next(2) == "test" || next(2) == "cfg" && next(4) == "test" && next(5) == ")") {
            skip = Some(frames.len());
        }
        let visible = *frames.last().unwrap() > 0;
        match token {
            "(" | "[" | "{" => {
                let args = match prev(1) {
                    "text" | "button" | "toast" => 2,
                    "say" | "say_with_action" => 3,
                    "label" | "help" | "title" | "caption" if prev(2) == "." => 2,
                    "new" if prev(2) == ":" && prev(3) == ":" && matches!(prev(4), "Button" | "Dialog") => 2,
                    "!" if prev(2) == "format" && visible => 1,
                    _ if token == "{" && visible => 1,
                    _ => 0,
                };
                frames.push(args);
            }
            ")" | "]" | "}" => {
                frames.pop();
                if token == "}" && skip == Some(frames.len()) {
                    skip = None;
                }
            }
            ";" if skip == Some(frames.len()) => skip = None,
            "," => {
                let args = frames.last_mut().unwrap();
                *args = args.saturating_sub(1);
            }
            _ if skip.is_some() => {}
            _ => {
                let mut add = |rule: &str, value: &str| {
                    let shown = value.replace('\r', "\\r").replace('\n', "\\n");
                    hits.entry(format!("{file}|{rule}|{shown}")).or_insert(line);
                };
                if visible && matches!(token, "err" | "error" | "e") && next(1) == "." && next(2) == "to_string" {
                    add("raw-error", &format!("{token}.to_string()"));
                }
                let Some(raw) = literal(token) else { continue };
                let decoded = token.starts_with('"').then(|| serde_json::from_str::<String>(token).ok()).flatten();
                let value = decoded.as_deref().unwrap_or(raw);
                if modifiers && value.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| matches!(word, "Ctrl" | "Alt" | "Cmd" | "Option")) {
                    add("modifier", value);
                }
                let pair = pairs
                    && prev(1) == ","
                    && literal(prev(2)).is_some()
                    && prev(3) == "("
                    && !prev(4).ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
                    && (next(1) == ")" || next(1) == "," && next(2) == ")");
                if visible || pair {
                    rules(value, banned, |rule| add(rule, value));
                    if ["{err}", "{error}", "{e}"].iter().any(|marker| value.contains(marker)) {
                        add("raw-error", value);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_literals_report_the_glossary_rule_and_source_line() {
        let source = r##"text("Output directory");
button(id, "F.SilkS");
let labels = [("internal_key", "-- Already Placed --",)];
b.help("Please retry");
Button::new("Wait...");
Dialog::new("Error!");
b.label("Choose a colour");
b.title(r#"/VPP{slash}MCLR"#);
b.caption("Ctrl+S");
text(format!("Run item.move {}", count));
toast("Failed", "unknown_key");
text("board.layer.name");
text("f6de7e3b-0136-431c-84bb-40245114ed24");
text(err.to_string());
s.say(Kind::Error, "Not done", format!("{error}"));
Row::Check("Enabled", "settings.hide_grids");
text(format!("{file_name}"));
text("Output folder", value, "Error!");
/* text("Please wait"); */
#[cfg(test)] mod test_only { fn example() { text("Option"); } }
"##;
        let mut hits = Hits::new();
        scan("form.rs", source, &terms(include_str!("../../docs/polish/glossary.md")), &mut hits);
        let expected = [
            "term|Output directory",
            "term|F.SilkS",
            "term|-- Already Placed --",
            "please|Please retry",
            "ellipsis|Wait...",
            "error|Error!",
            "spelling|Choose a colour",
            "net|/VPP{slash}MCLR",
            "modifier|Ctrl+S",
            "identifier|Run item.move {}",
            "identifier|unknown_key",
            "identifier|board.layer.name",
            "uuid|f6de7e3b-0136-431c-84bb-40245114ed24",
            "raw-error|err.to_string()",
            "raw-error|{error}",
        ];
        assert_eq!(hits, expected.iter().enumerate().map(|(i, hit)| (format!("form.rs|{hit}"), i + 1)).collect::<Hits>());
        assert_eq!(evaluate(&hits, "").len(), expected.len());
    }

    #[test]
    fn an_exception_cannot_hide_a_different_literal_or_outlive_its_match() {
        let hits = Hits::from([("view.rs|term|Output directory".to_owned(), 17)]);
        assert!(evaluate(&hits, "view.rs|term|Output directory\n").is_empty());
        assert_eq!(
            evaluate(&hits, "view.rs|term|Board editor\n"),
            ["xtask/checks/words.txt:1: remove stale or duplicate entry view.rs|term|Board editor", "view.rs:17: term: \"Output directory\"",]
        );
    }
}
