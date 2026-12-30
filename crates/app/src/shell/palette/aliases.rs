use kelvin_engine::action::find_action;
use kelvin_engine::core::find_command;

use super::super::State;
use super::kicad_words;
use super::{ENGINE_RANK, Hit, KEYWORD_BONUS, Query, Runnable, Target, fuzzy, fuzzy_score, menubar, recency, with_reason};

fn of_id(id: &str, out: &mut Vec<&'static str>) {
    if let Some(action) = find_action(id) {
        if !action.legacy_hotkey_name.is_empty() {
            out.push(action.legacy_hotkey_name);
        }
        out.push(action.get_friendly_name());
        out.push(action.get_menu_label());
    }
}

pub(super) fn words(s: &State, target: &Target) -> Vec<&'static str> {
    let mut out = Vec::new();
    match target {
        Target::Command(super::super::keymap::Action::TurnAiOn | super::super::keymap::Action::TurnAiOff) => out.push("AI agents"),
        Target::Command(action) => {
            of_id(s.keymap.binding(*action).id, &mut out);
            if *action == super::super::keymap::Action::RefreshPlugins {
                out.push("Reload plugins");
            }
        }
        Target::Engine(name) => {
            if let Some(def) = find_command(name) {
                out.push(def.title);
                out.push(def.name);
                for id in def.kicad_actions {
                    of_id(id, &mut out);
                }
            }
        }
        Target::Menu(id) => of_id(id, &mut out),
        _ => {}
    }
    out
}

pub(super) fn best_for_id(s: &State, target: &Target, id: &str, query: &str) -> Option<i32> {
    let mut owned = Vec::new();
    of_id(id, &mut owned);
    owned.extend(words(s, target));
    owned.iter().filter_map(|word| fuzzy(query, word).map(|(score, _)| score - 10)).max()
}

pub(super) fn command_hits(s: &State, all: Vec<Runnable>, pq: &Query, q: &str, limit: usize) -> Vec<Hit> {
    let listed: std::collections::HashSet<&Target> = all.iter().map(|r| &r.target).collect();
    let mut menus: Vec<Hit> = Vec::new();
    for group in menubar::groups(s, q) {
        let prefix = format!("{}{}", group.title, menubar::STEP);
        for mut hit in group.hits {
            if !listed.contains(&hit.target) {
                continue;
            }
            hit.matched.iter_mut().for_each(|at| *at += prefix.len());
            hit.label.insert_str(0, &prefix);
            if let Target::Command(action) = hit.target
                && hit.meta.is_empty()
            {
                hit.meta = kicad_words::key_note(s, action).unwrap_or_default();
            }
            let engine = if matches!(hit.target, Target::Engine(_)) { ENGINE_RANK } else { 0 };
            hit.score += recency(s, &hit.target) - engine;
            menus.push(hit);
        }
    }
    let menu_targets: std::collections::HashSet<Target> = menus.iter().map(|hit| hit.target.clone()).collect();
    let mut found = Vec::new();
    for (at, r) in all.iter().enumerate() {
        let by_label = fuzzy_score(pq, &r.label);
        let by_name = r.name.and_then(|name| fuzzy_score(pq, name)).map(|score| score - 10);
        let by_alias = r.aliases.iter().filter_map(|word| fuzzy_score(pq, word)).map(|score| score - 10).max();
        let plugin = matches!(r.target, Target::Native(_) | Target::Plugin(_)).then_some("plugin");
        let by_keyword = kicad_words::words_of(&r.target).chain(plugin).filter_map(|word| fuzzy_score(pq, word)).map(|score| score + KEYWORD_BONUS).max();
        let Some((score, labelled)) = [(by_label, true), (by_name, false), (by_alias, false), (by_keyword, false)].into_iter().filter_map(|(score, labelled)| Some((score?, labelled))).reduce(|a, b| if b.0 > a.0 { b } else { a }) else { continue };
        let engine = if matches!(r.target, Target::Engine(_)) { ENGINE_RANK } else { 0 };
        let exact = engine == 0 && !q.trim().is_empty() && (r.name.is_some_and(|name| name.eq_ignore_ascii_case(q.trim())) || r.label.eq_ignore_ascii_case(q.trim()));
        found.push((score + recency(s, &r.target) - engine + if exact { 100_000 } else { 0 }, r.label.len(), (at, labelled)));
    }
    let keyed = kicad_words::keyed(s, q, &all);
    let runnable_scores: std::collections::HashMap<Target, i32> = found.iter().filter_map(|(score, _, (at, _))| menu_targets.contains(&all[*at].target).then_some((all[*at].target.clone(), *score))).collect();
    let kept: Vec<_> = found.into_iter().filter(|(_, _, (at, _))| !menu_targets.contains(&all[*at].target)).collect();
    let mut taken: Vec<Option<Runnable>> = all.into_iter().map(Some).collect();
    let name_hits: Vec<Hit> = super::best(kept, limit)
        .into_iter()
        .filter_map(|(score, (at, labelled))| {
            let r = taken[at].take()?;
            let matched = if labelled { super::fuzzy_matched(pq, &r.label) } else { Vec::new() };
            let meta = match r.target {
                Target::Command(action) => kicad_words::command_meta(s, action, &r.meta),
                _ => r.meta,
            };
            Some(with_reason(s, Hit { target: r.target, label: r.label, matched, meta, score, disabled: None }))
        })
        .collect();
    let mut deduped: Vec<Hit> = Vec::new();
    for hit in menus {
        if let Some(held) = deduped.iter_mut().find(|held| held.target == hit.target) {
            if hit.score > held.score {
                *held = hit;
            }
            continue;
        }
        deduped.push(hit);
    }
    let mut hits = name_hits;
    for mut hit in deduped {
        if let Some(score) = runnable_scores.get(&hit.target) {
            hit.score = hit.score.max(*score);
        }
        hits.push(hit);
    }
    let segment = |label: &str| label.rsplit(menubar::STEP).next().unwrap_or(label).len();
    hits.sort_by(|a, b| b.score.cmp(&a.score).then(segment(&a.label).cmp(&segment(&b.label))));
    hits.truncate(limit);
    kicad_words::merged(keyed, hits, limit)
}
