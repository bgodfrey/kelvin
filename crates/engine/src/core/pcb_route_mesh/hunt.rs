use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};

use crate::geom::V2;

use super::super::CommandError;
use super::super::pcb_route_auto::Checkpoints;
use super::couples::{self, Couple};
use super::judge::Baseline;
use super::warm::Warm;
use super::{EFFORT, Recipe, Request, Tried, attempt};

const PUT_BACKS: usize = 2;

struct Clean {
    couples: Vec<usize>,
    warm: Warm,
}

pub(super) struct Hunt<'a> {
    request: &'a Request<'a>,
    starts: &'a BTreeMap<i32, V2>,
    all: Vec<Couple>,
    wanted: BTreeMap<[i32; 2], usize>,
    restore: bool,
    pub(super) kept: Vec<usize>,
    fewest: usize,
    spent: usize,
    trapped: BTreeSet<i32>,
    baseline: OnceCell<Baseline>,
}

impl<'a> Hunt<'a> {
    pub(super) fn counts(all: &[Couple]) -> BTreeMap<[i32; 2], usize> {
        let mut wanted = BTreeMap::new();
        all.iter().for_each(|couple| *wanted.entry(couple.nets).or_default() += 1);
        wanted
    }

    pub(super) fn of(request: &'a Request<'a>, starts: &'a BTreeMap<i32, V2>, all: Vec<Couple>, requested: Option<BTreeMap<[i32; 2], usize>>) -> Hunt<'a> {
        let restore = requested.is_some();
        let wanted = requested.unwrap_or_else(|| Self::counts(&all));
        Hunt { request, starts, kept: (0..all.len()).collect(), all, wanted, restore, fewest: usize::MAX, spent: 0, trapped: BTreeSet::new(), baseline: OnceCell::new() }
    }

    pub(super) fn is_over(&self, checkpoints: &Checkpoints) -> bool {
        self.spent > EFFORT && checkpoints.held_open().is_some() || self.request.job.cancelled() || checkpoints.held_open() == Some(0)
    }

    pub(super) fn with(&mut self, recipe: Recipe, checkpoints: &mut Checkpoints) -> Result<bool, CommandError> {
        let before = self.fewest;
        self.from(recipe, self.kept.clone(), checkpoints)?;
        Ok(self.fewest < before)
    }

    pub(super) fn without_pairs(&mut self, recipe: Recipe, checkpoints: &mut Checkpoints) -> Result<(), CommandError> {
        self.from(recipe, Vec::new(), checkpoints)
    }

    fn from(&mut self, recipe: Recipe, mut now: Vec<usize>, checkpoints: &mut Checkpoints) -> Result<(), CommandError> {
        let (mut warm, mut least, mut clean, mut puts) = (None, usize::MAX, None, 0);
        let trapped = self.trapped.clone();
        while !self.request.job.cancelled() {
            let couples = self.laid(&now);
            let missing = self.missing(&now);
            let last = missing.is_empty() || puts == PUT_BACKS;
            let tried = attempt(self.request, recipe, self.starts, &trapped, &couples, warm.take(), last, &self.baseline, checkpoints)?;
            self.spent += tried.effort;
            self.trapped.extend(tried.trapped);
            let Tried { open, bad, state: Some((finished, state)), .. } = tried else { break };
            let bad: BTreeSet<usize> = bad.iter().map(|&couple| now[couple]).collect();
            let recover = self.restore && bad.is_empty() && open.is_some();
            if recover && puts > 0 && checkpoints.held_open() == Some(0) {
                break;
            }
            if open == Some(0) || recover && !last && open.is_some_and(|n| n < 10) {
                if last {
                    break;
                }
                puts += 1;
                least = usize::MAX;
                let found = couples::again(self.request, &finished, &self.laid(&now), &missing)?;
                clean = Some(Clean { couples: now.clone(), warm: state.clone() });
                if found.is_empty() {
                    (warm, puts) = (Some(state), PUT_BACKS);
                    continue;
                }
                now.extend(self.all.len()..self.all.len() + found.len());
                self.all.extend(found);
                warm = Some(state.without(&missing));
                continue;
            }
            if let Some(open) = open.filter(|&open| open < self.fewest) {
                self.fewest = open;
                self.kept.clone_from(&now);
            }
            if open.is_none() {
                self.kept.retain(|couple| !bad.contains(couple));
            }
            if bad.is_empty() || open.is_some_and(|open| open >= least) {
                let Some(Clean { couples, warm: state }) = clean.take() else { break };
                (now, warm, puts) = (couples, Some(state), PUT_BACKS);
                continue;
            }
            least = open.unwrap_or(least);
            let gone = bad.iter().flat_map(|&couple| self.all[couple].nets).collect();
            now.retain(|couple| !bad.contains(couple));
            warm = Some(state.without(&gone));
        }
        Ok(())
    }

    fn laid(&self, now: &[usize]) -> Vec<&Couple> {
        now.iter().map(|&couple| &self.all[couple]).collect()
    }

    fn missing(&self, now: &[usize]) -> BTreeSet<i32> {
        let laid: BTreeMap<[i32; 2], usize> = now.iter().fold(BTreeMap::new(), |mut laid, &couple| {
            *laid.entry(self.all[couple].nets).or_default() += 1;
            laid
        });
        self.wanted.iter().filter(|(nets, count)| laid.get(*nets).copied().unwrap_or(0) < **count).flat_map(|(nets, _)| *nets).collect()
    }
}
