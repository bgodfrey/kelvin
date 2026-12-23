use std::collections::BTreeMap;
use std::fmt::Write;

use kelvin_engine::ax::Doc;

const INDEX: &str = include_str!("pcbnew_index.tsv");
const LOAD_BOARD: &str = "Starts kelvin api serve: set KELVIN_BINARY to the kelvin program. Inside a running plugin, GetBoard reads the open board instead.";

struct Callable {
    signature: &'static str,
    module: &'static str,
    origin: &'static str,
    doc: &'static str,
    effects: &'static str,
}

#[derive(Default)]
struct Index {
    functions: BTreeMap<&'static str, Callable>,
    classes: BTreeMap<&'static str, &'static str>,
    methods: BTreeMap<&'static str, BTreeMap<&'static str, (&'static str, Callable)>>,
}

fn index() -> Index {
    let mut index = Index::default();
    for line in INDEX.lines() {
        let cells: Vec<&'static str> = line.split('\t').map(|s| if s == "-" { "" } else { s }).collect();
        match cells[..] {
            ["F", name, signature, module, origin, doc, effects] => {
                index.functions.insert(name, Callable { signature, module, origin, doc, effects });
            }
            ["C", name, lineage] => {
                index.classes.insert(name, lineage);
            }
            ["M", owner, name, kind, signature, module, origin, doc, effects] => {
                index.methods.entry(owner).or_default().insert(name, (kind, Callable { signature, module, origin, doc, effects }));
            }
            _ => unreachable!("tools/ax/pcbnew_index.py writes no row of this shape: {line:?}"),
        }
    }
    index
}

fn effect(word: &str) -> &'static str {
    match word {
        "board" => "can edit the board, at once or at the next flush",
        "files" => "writes or removes files",
        "kelvin" => "can start the kelvin program",
        "plot" => "can write plot files in the output directory of the plot options, relative to the board's folder (that folder when unset)",
        "raises" => "every call raises an error",
        _ => unreachable!("tools/ax/pcbnew_index.py writes no effect of this name: {word:?}"),
    }
}

fn notes(name: &str, call: &Callable) -> Vec<String> {
    let gap = super::table(super::GAPS_START, super::GAPS_END)
        .find(|cells| matches!(cells[..], [module, origin, _] if module.trim_matches('`') == call.module && origin.trim_matches('`') == call.origin))
        .and_then(|cells| cells.last().copied());
    let doc = (!call.doc.is_empty()).then(|| call.doc.to_owned());
    let load = (name == "LoadBoard").then(|| LOAD_BOARD.to_owned());
    let effects = (!call.effects.is_empty()).then(|| format!("Effects: {}.", call.effects.split(',').map(effect).collect::<Vec<_>>().join("; ")));
    doc.into_iter().chain(load).chain(effects).chain(gap.map(|why| format!("NotImplementedError: {why}"))).collect()
}

fn spaced(name: &str) -> String {
    let mut words = String::new();
    let mut after_lower = false;
    for c in name.chars() {
        if c == '_' || (c.is_uppercase() && after_lower) {
            words.push(' ');
        }
        after_lower = c.is_lowercase();
        if c != '_' {
            words.extend(c.to_lowercase());
        }
    }
    words
}

fn row(wanted: &str, about: String) -> Doc {
    let about = format!("{about} Print it with kelvin plugin api --python {wanted}.");
    Doc { name: format!("pcbnew.{wanted}"), via: "python", about, args: Vec::new() }
}

fn function_row(name: &str, call: &Callable) -> Doc {
    let notes = notes(name, call).join(" ").replace('`', "");
    row(name, format!("Python plugin function pcbnew.{name}{} ({}). {notes}", call.signature, spaced(name)))
}

fn method_row(class: &str, name: &str, exact: bool, (owner, kind, call): (&str, &str, &Callable)) -> Doc {
    let kind = if kind == "method" { String::new() } else { format!("{kind} ") };
    let mut said = vec![format!("Python plugin {kind}{class}.{name}{}.", call.signature)];
    if owner != class {
        said.push(format!("Inherited from {}.", owner.rsplit('.').next().unwrap_or(owner)));
    }
    said.extend(notes(name, call).iter().map(|note| note.replace('`', "")));
    if exact {
        row(&format!("{class}.{name}"), said.join(" "))
    } else {
        Doc { name: format!("pcbnew.{class}.{name}"), via: "python", about: said.join(" "), args: Vec::new() }
    }
}

pub(super) fn docs() -> Vec<Doc> {
    index().functions.iter().map(|(name, call)| function_row(name, call)).collect()
}

pub(in crate::ax) struct Unknown {
    pub cause: String,
    pub hint: String,
    pub choices: Vec<String>,
}

pub(in crate::ax) fn named(query: &str) -> Option<Result<Vec<Doc>, Unknown>> {
    let asked = query.strip_suffix("()").unwrap_or(query);
    let (wanted, prefixed) = asked.strip_prefix("pcbnew.").map_or((asked, false), |rest| (rest, true));
    let identifiers = wanted.split('.').all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
    if !identifiers || !(prefixed || wanted.contains('.')) {
        return None;
    }
    index().rows(wanted, prefixed)
}

fn entry(title: &str, name: &str, call: &Callable) -> String {
    let mut text = format!("{title}{}\n", call.signature);
    for note in notes(name, call) {
        writeln!(text, "    {note}").expect("a String takes text");
    }
    text
}

impl Index {
    fn members(&self, class: &str) -> Option<BTreeMap<&'static str, (&'static str, &'static str, &Callable)>> {
        let mut members = BTreeMap::new();
        for owner in self.classes.get(class)?.split(',') {
            for (&name, (kind, call)) in self.methods.get(owner).into_iter().flatten() {
                members.entry(name).or_insert((owner, *kind, call));
            }
        }
        Some(members)
    }

    fn rows(&self, wanted: &str, prefixed: bool) -> Option<Result<Vec<Doc>, Unknown>> {
        if let Some(call) = self.functions.get(wanted).filter(|_| prefixed) {
            return Some(Ok(vec![function_row(wanted, call)]));
        }
        let (class, name) = wanted.split_once('.').map_or((wanted, None), |(class, name)| (class, Some(name)));
        let Some(members) = self.members(class) else {
            return prefixed.then(|| {
                Err(Unknown {
                    cause: format!("pcbnew has no {wanted}"),
                    hint: "kelvin plugin api --python lists the functions and classes; constants are not listed".to_owned(),
                    choices: self.cased(wanted).into_iter().collect(),
                })
            });
        };
        Some(match name {
            None if members.is_empty() => Ok(vec![row(class, format!("Python plugin class {class} with no public methods. Constants are not listed."))]),
            None => Ok(members.into_iter().map(|(name, member)| method_row(class, name, false, member)).collect()),
            Some(name) => members.get(name).map(|&member| vec![method_row(class, name, true, member)]).ok_or_else(|| Unknown {
                cause: format!("pcbnew class {class} has no method {name}"),
                hint: format!("search {{query: \"pcbnew.{class}\"}} lists its methods"),
                choices: vec![self.cased(wanted).unwrap_or_else(|| format!("pcbnew.{class}"))],
            }),
        })
    }

    fn cased(&self, wanted: &str) -> Option<String> {
        let (class, name) = wanted.split_once('.').map_or((wanted, None), |(class, name)| (class, Some(name)));
        let same = |known: &&&str, asked: &str| known.eq_ignore_ascii_case(asked);
        if name.is_none() && let Some(function) = self.functions.keys().find(|known| same(known, class)) {
            return Some(format!("pcbnew.{function}"));
        }
        let class = self.classes.keys().find(|known| same(known, class))?;
        let Some(name) = name else { return Some(format!("pcbnew.{class}")) };
        self.members(class)?.keys().find(|known| same(known, name)).map(|name| format!("pcbnew.{class}.{name}"))
    }

    fn method(class: &str, name: &str, kind: &str, call: &Callable) -> String {
        let kind = if kind == "method" { String::new() } else { format!("{kind} ") };
        entry(&format!("{kind}{class}.{name}"), name, call)
    }

    fn everything(&self) -> String {
        let mut text = "# The pcbnew package of Kelvin. `kelvin plugin api --python NAME` prints a function, a class or Class.method. Constants are not listed.\n".to_owned();
        for (name, call) in &self.functions {
            text.push_str(&entry(&format!("pcbnew.{name}"), name, call));
        }
        text.push_str("\n# Classes\n");
        for name in self.classes.keys().filter(|name| !name.contains('.') && !name.starts_with('_')) {
            writeln!(text, "{name}").expect("a String takes text");
        }
        text
    }

    fn one(&self, wanted: &str) -> Option<String> {
        if let Some(call) = self.functions.get(wanted) {
            return Some(entry(&format!("pcbnew.{wanted}"), wanted, call));
        }
        if let Some(members) = self.members(wanted) {
            let methods = members.iter().map(|(name, (_, kind, call))| Self::method(wanted, name, kind, call));
            return Some(std::iter::once(format!("class {wanted}\n")).chain(methods).collect());
        }
        let (class, name) = wanted.split_once('.')?;
        let members = self.members(class)?;
        let (_, kind, call) = members.get(name)?;
        Some(Self::method(class, name, kind, call))
    }
}

pub(crate) fn api(wanted: Option<&str>) -> Result<String, String> {
    let index = index();
    let Some(wanted) = wanted else { return Ok(index.everything()) };
    index
        .one(wanted.strip_prefix("pcbnew.").unwrap_or(wanted))
        .ok_or_else(|| format!("pcbnew has no {wanted}: kelvin plugin api --python lists the functions and classes"))
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    
    

    
    

    #[test]
    fn contract_the_compiled_pcbnew_list_matches_the_package() {
        let python = if cfg!(windows) { "python" } else { "python3" };
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/ax/pcbnew_index.py");
        let checked = Command::new(python).args(["-B", script, "--check"]).output().expect("Python starts");
        assert!(checked.status.success(), "{}", String::from_utf8_lossy(&checked.stderr));
    }

}
