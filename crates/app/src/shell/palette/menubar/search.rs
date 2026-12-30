use kelvin_engine::i18n::DEFAULT_LABEL;

use super::super::aliases;
use super::super::fuzzy;
use super::*;

pub(super) fn walk(s: &State, q: &str, path: &str, items: &'static [Item], hits: &mut Vec<Hit>) {
    for item in items {
        if let S(title, sub) = item {
            walk(s, q, &format!("{path}{}{STEP}", s.tr(title)), sub, hits);
            continue;
        }
        if matches!(item, Language) {
            language_hits(s, q, path, hits);
            continue;
        }
        if matches!(item, Plugins) {
            plugin_hits(s, q, path, hits);
            continue;
        }
        let Some((name, menu_label)) = label_of(item) else { continue };
        if !shown(s, name) {
            continue;
        }
        let target = if matches!(item, ViewAsPng) { Target::Command(Action::FootprintExportView) } else if name.is_empty() { Target::Menu(menu_label) } else { target_of(s, name).unwrap_or(Target::Menu(name)) };
        let label = format!("{path}{}", crate::shell::chrome::ellipsis(s.tr(menu_label)));
        let via_label = fuzzy(q, &label);
        let Some((mut score, matched)) = via_label.or_else(|| aliases::best_for_id(s, &target, name, q).map(|score| (score, Vec::new()))) else { continue };
        if !q.trim().is_empty() && !matches!(target, Target::Engine(_)) {
            if menu_label.eq_ignore_ascii_case(q.trim()) {
                score += 100_000;
            }
        }
        let disabled = disabled(s, &target);
        let meta = match (&target, disabled) {
            (_, Some(reason)) => reason.to_owned(),
            _ => String::new(),
        };
        hits.push(Hit { target, label, matched, meta, score, disabled });
    }
}

fn plugin_hits(s: &State, q: &str, path: &str, hits: &mut Vec<Hit>) {
    let rows = crate::shell::plugin_runner::ordered(&s.plugins.entries, &s.ui.pcbnew.action_plugins);
    for (entry, _) in &rows {
        let label = format!("{path}{}", entry.name);
        let Some((score, matched)) = fuzzy(q, &label) else { continue };
        let target = Target::Plugin(entry.index);
        let disabled = disabled(s, &target);
        let meta = disabled.unwrap_or(&entry.description).to_owned();
        hits.push(Hit { target, label, matched, meta, score, disabled });
    }
}

pub fn groups(s: &State, q: &str) -> Vec<Group> {
    let mut groups: Vec<Group> = bar(s)
        .iter()
        .map(|menu| {
            let mut hits = Vec::new();
            walk(s, q, "", menu.1, &mut hits);
            Group { title: s.tr(menu.0).to_owned(), hits }
        })
        .filter(|g| !g.hits.is_empty())
        .collect();
    for group in &mut groups {
        group.hits.sort_by(|a, b| b.score.cmp(&a.score));
    }
    if !q.trim().is_empty() {
        groups.sort_by(|a, b| b.hits.first().map_or(0, |hit| hit.score).cmp(&a.hits.first().map_or(0, |hit| hit.score)));
    }
    groups
}

fn language_hits(s: &State, q: &str, path: &str, hits: &mut Vec<Hit>) {
    let title = s.tr("Set Language");
    for (index, language) in language::languages() {
        let shown = if language == DEFAULT_LABEL { s.tr(language) } else { language };
        let label = format!("{path}{title}{STEP}{shown}");
        let Some((score, matched)) = fuzzy(q, &label) else { continue };
        hits.push(Hit { target: Target::Language(index), label, matched, meta: String::new(), score, disabled: None });
    }
}
