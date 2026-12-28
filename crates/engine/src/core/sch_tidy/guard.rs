use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::sch::bounding_box::symbol_body_bbox;
use crate::sch::eeschema_helpers::LoadedSchematic;
use crate::sch::erc;
use crate::sch::erc::item::ErcCode;
use crate::sch::erc::settings::ErcSettings;
use crate::sch::hierarchy::compare_page_num;
use crate::sch::netlist::with_loaded;
use crate::sch::screen::SchItem;

use super::nets::{self, PinNet};
use crate::core::CommandError;
use crate::core::commit::Commit;
use crate::core::design::DocId;

const ATTEMPTS: usize = 16;
const GROUP_MOST: usize = 24;

struct Health {
    nets: Vec<PinNet>,
    faults: BTreeMap<(usize, &'static str), usize>,
    stacked: usize,
}

fn faults(commit: &Commit) -> Result<BTreeMap<(usize, &'static str), usize>, CommandError> {
    let design = commit.design();
    let mut schematic = design.schematic().clone();
    for loaded in &mut schematic.screens {
        loaded.screen.items.sort_by_key(|item| (item.type_rank(), item.uuid()));
    }
    let mut hierarchy: Vec<usize> = (0..schematic.hierarchy.len()).collect();
    hierarchy.sort_by(|&a, &b| compare_page_num(&schematic.hierarchy[a].page_number, &schematic.hierarchy[b].page_number));
    let loaded = LoadedSchematic { top_names: vec!["Root".to_owned()], schematic, hierarchy, project: commit.project().map(|project| project.file.clone()), project_dir: design.dir.clone(), parsed_symbols: None };
    with_loaded(&loaded, |netlist| {
        let mut settings = ErcSettings::from_project(netlist.loaded.project.as_ref());
        for code in [ErcCode::LibSymbolIssues, ErcCode::FootprintLinkIssues] {
            settings.ignore(code);
        }
        let markers = erc::run(netlist, &settings);
        let spots: BTreeSet<_> = markers.iter().filter(|marker| !marker.excluded).map(|marker| (marker.screen, marker.item.code.key(), format!("{:?}{:?}{:?}{:?}{:?}", marker.position, marker.item.main, marker.item.aux, marker.item.message, marker.item.specific_sheet))).collect();
        let mut found = BTreeMap::new();
        for (screen, code, _) in spots {
            *found.entry((screen, code)).or_default() += 1;
        }
        Ok(found)
    })
    .map_err(CommandError::from)
}

fn stacked(commit: &Commit, doc: DocId) -> usize {
    let design = commit.design();
    let screen = design.screen(doc);
    let boxes: Vec<(i32, i32, i32, i32)> = screen
        .items
        .iter()
        .filter_map(|item| {
            let SchItem::Symbol(symbol) = item else { return None };
            let lib = screen.lib_symbols.get(&symbol.sch_symbol_library_name())?;
            let body = symbol_body_bbox(symbol, Some(lib), false, design.drawing.max_error);
            let (a, b) = (body.origin(), body.end());
            (!symbol.prefix.starts_with('#') && body.width() != 0 && body.height() != 0).then(|| (a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)))
        })
        .collect();
    boxes.iter().enumerate().map(|(index, one)| boxes[index + 1..].iter().filter(|other| one.0 < other.2 && other.0 < one.2 && one.1 < other.3 && other.1 < one.3).count()).sum()
}

impl Health {
    fn read(commit: &Commit, doc: DocId) -> Result<Health, CommandError> {
        Ok(Health { nets: nets::connectivity(commit), faults: faults(commit)?, stacked: stacked(commit, doc) })
    }

    fn worse(&self, commit: &Commit, doc: DocId) -> Result<Option<String>, CommandError> {
        if let Some(difference) = nets::difference(&self.nets, &nets::connectivity(commit)) {
            return Ok(Some(format!("a pin would leave its net: {difference}")));
        }
        if stacked(commit, doc) > self.stacked {
            return Ok(Some("symbols would lie on each other".to_owned()));
        }
        Ok(faults(commit)?.into_iter().find(|(key, count)| *count > self.faults.get(key).copied().unwrap_or(0)).map(|((_, kind), count)| format!("the electrical rules check would gain a finding ({kind}, {count} on a sheet)")))
    }
}

pub(super) fn holds(commit: &mut Commit, doc: DocId, draw: impl Fn(&mut Commit) -> Result<Value, CommandError>) -> Result<Value, CommandError> {
    let before = Health::read(commit, doc)?;
    commit.trial(|trial| {
        let report = draw(trial)?;
        match before.worse(trial, doc)? {
            Some(why) => Err(CommandError::Refused(why)),
            None => Ok(report),
        }
    })
}

type Refs = Option<BTreeSet<String>>;

struct Guard<'a, F> {
    doc: DocId,
    before: &'a Health,
    draw: F,
    attempts: usize,
    reports: Vec<Value>,
    kept: BTreeSet<String>,
    why: Option<String>,
}

impl<F: Fn(&mut Commit, Option<&BTreeSet<String>>, bool) -> Result<Value, CommandError>> Guard<'_, F> {
    fn attempt(&mut self, commit: &mut Commit, refs: Option<&BTreeSet<String>>, grow: bool) -> Result<bool, CommandError> {
        self.attempts += 1;
        let outcome = commit.trial(|trial| {
            let report = (self.draw)(trial, refs, grow)?;
            match self.before.worse(trial, self.doc)? {
                Some(why) => Err(CommandError::Refused(why)),
                None => Ok(report),
            }
        });
        match outcome {
            Ok(report) => {
                self.reports.push(report);
                Ok(true)
            }
            Err(CommandError::Refused(why)) => {
                self.why.get_or_insert(why);
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }

    fn halve(&mut self, commit: &mut Commit, groups: &[BTreeSet<String>]) -> Result<(), CommandError> {
        for half in groups.chunks(groups.len().div_ceil(2).max(1)) {
            if self.attempts >= ATTEMPTS {
                return Ok(());
            }
            let refs: BTreeSet<String> = half.iter().flatten().cloned().collect();
            if refs.len() <= GROUP_MOST && self.attempt(commit, Some(&refs), false)? {
                self.kept.extend(refs);
            } else if half.len() > 1 {
                self.halve(commit, half)?;
            }
        }
        Ok(())
    }
}

pub(super) fn keep_what_holds(commit: &mut Commit, doc: DocId, refs: Refs, draw: impl Fn(&mut Commit, Option<&BTreeSet<String>>, bool) -> Result<Value, CommandError>, space: impl Fn(&mut Commit) -> Result<(), CommandError>) -> Result<Value, CommandError> {
    let before = Health::read(commit, doc)?;
    let mut guard = Guard { doc, before: &before, draw, attempts: 0, reports: Vec::new(), kept: BTreeSet::new(), why: None };
    if guard.attempt(commit, refs.as_ref(), true)? {
        return Ok(guard.reports.remove(0));
    }
    let groups = nets::clusters(commit, doc, refs.as_ref());
    if groups.len() > 1 {
        guard.halve(commit, &groups)?;
    }
    let why = guard.why.unwrap_or_default();
    if guard.kept.is_empty() {
        return Err(CommandError::Refused(format!("the sheet was not changed, because {why}")));
    }
    let spaced = commit.trial(|trial| {
        space(trial)?;
        match before.worse(trial, doc)? {
            Some(why) => Err(CommandError::Refused(why)),
            None => Ok(()),
        }
    });
    match spaced {
        Ok(()) | Err(CommandError::Refused(_)) => {}
        Err(error) => return Err(error),
    }
    let as_drawn: Vec<&String> = groups.iter().flatten().filter(|reference| !guard.kept.contains(*reference)).collect();
    let mut report = guard.reports.pop().unwrap_or_default();
    report["arranged"] = json!(guard.kept.len());
    report["kept_as_drawn"] = json!(as_drawn);
    report["because"] = json!(why);
    Ok(report)
}
