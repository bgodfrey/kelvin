pub(super) const TABLE: &str = include_str!("script.tsv");

const FILLER: [&str; 8] = ["a", "the", "this", "value", "length", "number", "of", "units"];

#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Nm,
    Mm,
    Mil,
}

const CONVERSIONS: [(&str, Unit, Unit); 8] = [
    ("mm", Unit::Mm, Unit::Nm),
    ("kelvin.mm", Unit::Mm, Unit::Nm),
    ("mil", Unit::Mil, Unit::Nm),
    ("kelvin.mil", Unit::Mil, Unit::Nm),
    ("toMm", Unit::Nm, Unit::Mm),
    ("kelvin.toMm", Unit::Nm, Unit::Mm),
    ("toMil", Unit::Nm, Unit::Mil),
    ("kelvin.toMil", Unit::Nm, Unit::Mil),
];

fn unit(word: &str) -> Option<Unit> {
    match word {
        "nm" | "nanometre" | "nanometres" | "nanometer" | "nanometers" | "internal" => Some(Unit::Nm),
        "mm" | "millimetre" | "millimetres" | "millimeter" | "millimeters" => Some(Unit::Mm),
        "mil" | "mils" | "thou" => Some(Unit::Mil),
        _ => None,
    }
}

fn asked_units(query: &str) -> Option<(Option<Unit>, Option<Unit>)> {
    let query = query.to_lowercase()
        .replace("thousandths of an inch", "mils")
        .replace("thousandth of an inch", "mil")
        .replace("internal board units", "nm")
        .replace("internal units", "nm");
    let mut words: Vec<(&str, bool)> = Vec::new();
    let mut numbered = false;
    for piece in query.split(|c: char| !c.is_alphanumeric()).filter(|piece| !piece.is_empty()) {
        let word = piece.trim_start_matches(|c: char| c.is_ascii_digit());
        if word.is_empty() {
            numbered = true;
        } else if !FILLER.contains(&word) {
            words.push((word, numbered || word.len() < piece.len()));
            numbered = false;
        }
    }
    let converts = |word: &str| word.starts_with("convert") || word == "conversion";
    let asked = words.iter().any(|(word, _)| converts(word));
    let linked = words.iter().enumerate().filter_map(|(at, &(marker, _))| {
        if !["to", "into", "in", "as", "from"].contains(&marker) {
            return None;
        }
        let &(next, amount) = words.get(at + 1)?;
        let after = unit(next)?;
        let before = words[..at].iter().rev()
            .skip_while(|(word, _)| matches!(*word, "coordinate" | "coordinates" | "distance" | "dimension" | "dimensions"))
            .next().and_then(|(word, _)| unit(word));
        (asked || before.is_some() && !amount).then_some(if marker == "from" { (Some(after), before) } else { (before, Some(after)) })
    }).max_by_key(|(source, target)| source.is_some() && target.is_some());
    linked.or_else(|| {
        let &[.., (verb, _), (last, _)] = words.as_slice() else { return None };
        unit(last).filter(|_| converts(verb)).map(|source| (Some(source), None))
    })
}

pub(super) fn conversions(query: &str) -> impl Iterator<Item = &'static str> {
    let asked = asked_units(query);
    CONVERSIONS.into_iter().filter_map(move |(name, from, to)| {
        let (source, target) = asked?;
        let serves = if from == Unit::Nm { target.map_or(source == Some(Unit::Nm), |target| target == to) } else { source == Some(from) };
        serves.then_some(name)
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::super::intents;
    use super::*;

    const TYPES: &str = include_str!("../../../../../plugins/kelvin.d.ts");

    fn declared_helpers() -> BTreeSet<String> {
        let mut scopes: Vec<Option<String>> = Vec::new();
        let mut helpers = BTreeSet::new();
        for line in TYPES.lines().map(str::trim).filter(|line| !line.starts_with("/*") && !line.starts_with('*')) {
            if line.starts_with('}') {
                scopes.pop();
                continue;
            }
            let bare = line.strip_prefix("declare ").unwrap_or(line);
            let function = bare.strip_prefix("function ");
            let text = function.unwrap_or(bare);
            let end = text.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(text.len());
            let (name, rest) = text.split_at(end);
            if line.ends_with('{') {
                let outer = scopes.last().cloned().flatten();
                let under = |name: &str| outer.as_ref().map_or_else(|| name.to_owned(), |outer| format!("{outer}.{name}"));
                let named = |keyword: &str| bare.strip_prefix(keyword).and_then(|rest| rest.split([' ', ':']).next());
                scopes.push(match named("interface ") {
                    Some(interface) => ["Check", "Export", "Parts", "Sim"].into_iter().find(|group| interface.strip_prefix("Kelvin") == Some(*group)).map(|group| format!("kelvin.{}", group.to_lowercase())),
                    None => named("namespace ").or_else(|| named("const ")).map(under),
                });
            } else if rest.starts_with(['(', '<']) {
                match scopes.last() {
                    Some(Some(scope)) => helpers.insert(format!("{scope}.{name}")),
                    None if function.is_some() => helpers.insert(name.to_owned()),
                    _ => false,
                };
            }
        }
        helpers
    }

    #[test]
    fn every_callable_script_helper_in_the_type_file_has_intent_vocabulary() {
        let rows: Vec<&str> = TABLE.lines().flat_map(|line| line.split_once('\t').expect("a script row is names, a tab and phrases").0.split(' ')).collect();
        let held: BTreeSet<String> = rows.iter().copied().chain(CONVERSIONS.into_iter().map(|(name, _, _)| name)).map(str::to_owned).collect();
        assert_eq!(held.len(), rows.len() + CONVERSIONS.len(), "a helper has two entries");
        let declared = declared_helpers();
        let missing: Vec<_> = declared.difference(&held).collect();
        let stale: Vec<_> = held.difference(&declared).collect();
        assert!(missing.is_empty() && stale.is_empty(), "without vocabulary: {missing:?}; vocabulary without a helper: {stale:?}");
    }

    #[test]
    fn a_unit_conversion_reaches_only_the_helpers_for_its_direction() {
        let found = |query: &str| conversions(query).collect::<Vec<_>>();
        assert_eq!(found("convert widths in mm to internal units"), ["mm", "kelvin.mm"]);
        assert_eq!(found("convert dimensions from mils into nm"), ["mil", "kelvin.mil"]);
        assert_eq!(found("a 12500 nm coordinate as mm"), ["toMm", "kelvin.toMm"]);
        assert_eq!(found("convert 50 mil to nanometres"), ["mil", "kelvin.mil"]);
        assert_eq!(found("1270000 nm in mm"), ["toMm", "kelvin.toMm"]);
        assert_eq!(found("millimetres from internal units"), ["toMm", "kelvin.toMm"]);
        assert_eq!(found("2.54mm as mils"), ["mm", "kelvin.mm", "toMil", "kelvin.toMil"]);
        for query in ["move R1 by 2 mm", "change clearance to 0.2 mm from 8 mil", "convert the 1mm outline lines to a polygon"] {
            assert!(found(query).is_empty(), "{query}");
        }
    }

    #[test]
    fn a_need_that_a_script_call_serves_best_is_not_left_to_engine_commands() {
        for (need, helper) in [
            ("try two alternative via routes and keep whichever passes", "kelvin.tryCopper"),
            ("roll the edits back if the script fails", "kelvin.attempt"),
            ("how much ground pour lies under this region", "kelvin.measure.coverage"),
            ("generate the circuit and first board from parts and nets", "kelvin.build"),
        ] {
            let scores = intents(need).matches;
            let best = scores.iter().max_by_key(|(name, score)| (**score, std::cmp::Reverse(name.len()))).map(|(name, _)| *name);
            assert_eq!(best, Some(helper), "{need}");
        }
    }
}
