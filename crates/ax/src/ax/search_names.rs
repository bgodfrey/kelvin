use super::facade::Need;
use super::{Detailed, Doc, Explained, SearchArgs, best_of, compact, exact_entry_for, explained, facade, gist, json, next_from_of};

pub(super) fn collection(name: &str) -> Option<facade::Kind> {
    let word = name.strip_prefix("board.").or_else(|| name.strip_prefix("pcb.")).unwrap_or(name);
    let word = word.strip_suffix('s').unwrap_or(word);
    let kind = match word {
        "footprint" | "component" => "part",
        "segment" => "track",
        other => other,
    };
    serde_json::from_value(json!(kind)).ok()
}

pub(super) fn exact<'d>(docs: &'d [Doc], word: &str) -> Option<&'d Doc> {
    if let Some(name) = word.strip_prefix("type:") {
        return docs
            .iter()
            .find(|doc| doc.name.starts_with(char::is_uppercase) && doc.name.eq_ignore_ascii_case(name.trim()));
    }
    let name = word.strip_suffix("()").unwrap_or(word);
    if (word != name || name.contains('.') && !docs.iter().any(|doc| doc.name == name))
        && let Some(hit) = docs.iter().find(|doc| doc.name.strip_prefix("kelvin.") == Some(name))
    {
        return Some(hit);
    }
    docs.iter().find(|doc| doc.name == name)
}

pub(super) fn batch(docs: &[Doc], query: &str, from: usize, limit: usize, prose: bool) -> Option<Detailed> {
    let compound = query.contains([';', ',', '\n']);
    if !compound && !query.trim().ends_with('s') {
        return None;
    }
    let clauses = query.split([';', ',', '\n']).map(str::trim).filter(|s| !s.is_empty());
    let named = compound && clauses.clone().any(|word| exact(docs, word).is_some());
    let mut hits = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut needs = Vec::new();
    for clause in clauses {
        let word = clause.strip_prefix("api:").unwrap_or(clause).trim();
        let doc = if let Some(doc) = exact(docs, word) {
            if !compound {
                return None;
            }
            doc
        } else if word.ends_with('s')
            && let Some(kind) = collection(word)
        {
            needs.push(format!("{word}: kelvin.find({{kind: {:?}}})", kind.singular()));
            docs.iter().find(|doc| doc.name == "kelvin.find")?
        } else if named && let Some(doc) = docs.iter().find(|doc| doc.name.strip_prefix("kelvin.") == Some(word)) {
            doc
        } else if compound
            && !word.contains(char::is_whitespace)
            && (named || word.contains('.') || word.starts_with("type:") || word.ends_with("()"))
            && word.len() <= 100
        {
            needs.push(format!("{word}: no exact match"));
            continue;
        } else {
            return None;
        };
        if seen.insert(&doc.name) {
            hits.push(doc);
        }
    }
    needs.truncate(super::SEARCH_LIMIT_MOST);
    let matches = hits.len();
    if matches == 0 {
        return None;
    }
    let page: Vec<&Doc> = hits.into_iter().skip(from).take(limit).collect();
    let spent = serde_json::to_vec(&needs).expect("search needs serialize").len();
    let budget = kelvin_plugins::REPLY_RESULT_BYTES.saturating_sub(spent + ENVELOPE_BYTES).max(MIN_BUDGET_BYTES);
    let (results, squeezed) = within_budget(&page, budget, prose);
    let next_from = next_from_of(matches, from, results.len());
    let paged = next_from.map(|next| format!("{matches} names. Repeat the query with from: {next} for the remaining contracts."));
    let squeezed = squeezed.then(|| "Contracts are shortened to fit: search one name alone for its full contract.".to_owned());
    let showing = match (paged, squeezed) {
        (Some(paged), Some(squeezed)) => Some(format!("{paged} {squeezed}")),
        (paged, squeezed) => paged.or(squeezed),
    };
    Some(Detailed {
        needs,
        recipe: None,
        matches,
        showing,
        next_from,
        results,
        also: Vec::new(),
    })
}

const ANSWERS_MOST: usize = 8;
const ANSWER_BYTES: usize = 3_000;
const ANSWERS_BYTES: usize = 7_000;
const NEIGHBOURS: usize = 4;

pub(super) fn answers(found: &[&Doc], asked: &[Need], recipe: Option<String>, needs: Vec<String>, args: &SearchArgs) -> Detailed {
    let wanted = asked.iter().filter(|need| !need.limit).count();
    let top: Vec<&Doc> = found.iter().copied().take(wanted.clamp(1, ANSWERS_MOST)).collect();
    let (results, _) = within_budget(&top, if top.len() > 1 { ANSWERS_BYTES } else { ANSWER_BYTES }, args.prose);
    let neighbours = args.limit.map_or(NEIGHBOURS, |limit| limit.saturating_sub(top.len()).min(super::SEARCH_LIMIT_MOST));
    let also = if wanted > 1 { Vec::new() } else { found.iter().skip(top.len()).take(neighbours).map(|doc| format!("{}: {}", doc.name, gist(&doc.about))).collect() };
    let unclear = |need: &&Need| need.limit || need.hits.is_empty() || need.read_as.is_some() || !need.choices.is_empty() || need.lookup_example().is_some() || wanted > 1 && need.hits.first().is_some_and(|doc| !doc.name.ends_with(need.text.trim()));
    let needs = needs.into_iter().chain(asked.iter().filter(unclear).map(|need| best_of(need, need.lookup_example().is_none()))).collect();
    Detailed { needs, recipe, matches: found.len(), showing: None, next_from: None, results, also }
}

const ENVELOPE_BYTES: usize = 400;
const MIN_BUDGET_BYTES: usize = 1_200;
const LAST_TIER: usize = 3;

fn size(entry: &Explained) -> usize {
    serde_json::to_vec(entry).expect("a search result serializes").len()
}

fn with_guide(mut entry: Explained, doc: &Doc, keep_read: bool) -> Explained {
    if let Some(guide) = facade::operation_guide(&doc.name) {
        entry.call = guide.call;
        entry.returns = guide.returns;
        entry.effect = guide.effect;
        if !keep_read && doc.name == "setup" {
            entry.returns = Some("without page {pages:string[]}, with page the requested settings. Search setup alone for each page's fields.");
        }
        if keep_read {
            entry.read = guide.read;
            entry.example = guide.example;
        }
    }
    entry
}

fn entry_at(doc: &Doc, tier: usize, prose: bool) -> Explained {
    match tier {
        0 => exact_entry_for(doc, prose),
        1 => with_guide(explained(doc), doc, true),
        2 => with_guide(compact(doc), doc, false),
        _ => {
            let mut entry = with_guide(compact(doc), doc, false);
            let required: Vec<String> = doc.args.iter().filter(|arg| arg.need == "required").map(|arg| format!("{}: {}", arg.name, arg.kind)).collect();
            entry.args = vec![format!("{}({}); {} optional", doc.name, required.join(", "), doc.args.len() - required.len())];
            entry
        }
    }
}

fn within_budget(docs: &[&Doc], budget: usize, prose: bool) -> (Vec<Explained>, bool) {
    if let [only] = docs {
        return (vec![exact_entry_for(only, prose)], false);
    }
    let mut tiers = vec![0; docs.len()];
    let mut entries: Vec<Explained> = docs.iter().map(|doc| entry_at(doc, 0, prose)).collect();
    while entries.iter().map(size).sum::<usize>() > budget {
        let Some(largest) = (0..entries.len()).filter(|&at| tiers[at] < LAST_TIER).max_by_key(|&at| size(&entries[at])) else { break };
        tiers[largest] += 1;
        entries[largest] = entry_at(docs[largest], tiers[largest], prose);
    }
    let squeezed = tiers.iter().any(|&tier| tier > 0);
    let mut bytes = 0;
    let fitting = entries.iter().take_while(|entry| {
        bytes += size(entry);
        bytes <= budget
    }).count();
    entries.truncate(fitting.max(1));
    (entries, squeezed)
}
