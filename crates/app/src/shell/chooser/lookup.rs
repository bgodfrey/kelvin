use kelvin_engine::library::search::{SearchResult, chooser_search};
use rune::Latest;
use super::{Availability, Chooser, LibraryManager, PartChoice, State, part_choices, pick, refresh_preview};

#[derive(Default)]
pub(super) struct Lookup {
    query: String,
    worker: Latest<(LibraryManager, Vec<PartChoice>)>,
    results: Latest<SearchResult>,
    listings: Latest<LibraryManager>,
    searching: bool,
    pub chosen: bool,
    pub waiting: bool,
}

impl Chooser {
    pub(super) fn check_listings(&mut self, libraries: &LibraryManager, waker: rune::Waker) {
        let kind = self.kind();
        self.lookup.listings.set_waker(waker);
        self.lookup.listings.request(libraries.share(), move |manager| {
            manager.list_all_reporting(kind, &|_| {});
            manager
        });
    }

    pub(super) fn resolve_parts(&mut self, libraries: &LibraryManager, text: &str, waker: Option<rune::Waker>) {
        if self.lookup.query == text {
            return;
        }
        self.lookup.worker.cancel();
        self.lookup.query = text.to_owned();
        self.lookup.chosen = false;
        self.lookup.waiting = false;
        self.choices = if self.blocks.is_none() && self.unfold.is_none() && !self.power {
            part_choices(text)
        } else {
            Vec::new()
        };
        if self.choices.is_empty() {
            return;
        }
        match waker {
            Some(waker) => self.check_parts(libraries, waker),
            None => {
                let symbol = self.symbols();
                for choice in &mut self.choices {
                    choice.resolve(libraries, symbol);
                }
            }
        }
    }

    fn check_parts(&mut self, libraries: &LibraryManager, waker: rune::Waker) {
        let symbol = self.symbols();
        for choice in self.choices.iter_mut().filter(|choice| choice.availability != Availability::Ready) {
            choice.availability = Availability::Checking;
        }
        self.lookup.worker.set_waker(waker);
        self.lookup.worker.request((libraries.share(), self.choices.clone()), move |(manager, mut choices)| {
            for choice in &mut choices {
                choice.resolve(&manager, symbol);
            }
            (manager, choices)
        });
    }

    pub(in crate::shell) fn searching(&self) -> bool {
        self.lookup.searching
    }

    pub(super) fn stop_search(&mut self) {
        self.lookup.results.cancel();
        self.lookup.searching = false;
    }

    pub(in crate::shell) fn explicit_selection(&self) -> bool {
        self.lookup.chosen
    }

    pub(in crate::shell) fn highlight(&mut self, at: usize) {
        self.cursor = at;
        self.lookup.chosen = true;
        self.lookup.waiting = false;
    }
}

const PREVIEW_PAUSE: f64 = 0.100;

pub(super) fn input_changed(s: &mut State, tx: &mut rune::Tx) {
    if let Some(chooser) = &mut s.chooser
        && chooser.docked() && chooser.lookup.query == chooser.filter.text.trim()
    {
        if let Some(due) = &mut chooser.preview_at {
            *due = s.ui.now + PREVIEW_PAUSE;
            tx.wake_at(*due);
        }
        return;
    }
    filter(s);
}

pub(in crate::shell) fn filter(s: &mut State) {
    let Some(waker) = s.waker.clone() else { return super::search_again(s) };
    let Some(chooser) = s.chooser.as_ref().filter(|c| c.docked() && !c.filter.text.trim().is_empty()) else {
        return super::search_again(s);
    };
    let kind = chooser.kind();
    super::ensure_loading(s, kind);
    let (Some(chooser), Some(engine)) = (s.chooser.as_mut(), s.engine.as_ref()) else { return };
    let text = chooser.filter.text.trim().to_owned();
    let changed = chooser.lookup.query != text;
    chooser.resolve_parts(engine.libraries(), &text, Some(waker.clone()));
    chooser.lookup.searching = true;
    chooser.lookup.results.set_waker(waker);
    chooser.lookup.results.request((engine.libraries().share(), text.clone()), move |(manager, text)| {
        chooser_search(&manager, kind, &text, super::LIMIT)
    });
    if changed {
        chooser.preview_at = Some(s.ui.now + PREVIEW_PAUSE);
        chooser.hits.clear();
        chooser.total = 0;
        chooser.cursor = 0;
        chooser.revealed = None;
        chooser.previewed = None;
        chooser.drawn = false;
        chooser.footprint_drawn = false;
        chooser.footprint.clear();
        chooser.symbol_status.clear();
        chooser.footprint_status = "";
        super::put_choices_first(chooser, &text);
        super::super::chooser_online::follow_filter(s);
    }
}

pub(super) fn take(s: &mut State, tx: &mut rune::Tx) -> bool {
    let (Some(chooser), Some(engine)) = (s.chooser.as_mut(), s.engine.as_ref()) else { return false };
    if let Some(updated) = chooser.lookup.listings.take()
        && engine.libraries().adopt(updated)
    {
        chooser.previewed = None;
        if !chooser.choices.is_empty() && let Some(waker) = s.waker.clone() {
            chooser.check_parts(engine.libraries(), waker);
        }
        filter(s);
        return true;
    }
    let results = chooser.lookup.results.take();
    let resolved = chooser.lookup.worker.take();
    if results.is_none() && resolved.is_none() {
        return false;
    }
    if let Some((manager, choices)) = resolved {
        engine.libraries().adopt(manager);
        chooser.choices = choices;
        chooser.previewed = None;
    }
    if let Some(results) = results {
        chooser.lookup.searching = false;
        let previous = chooser.lookup.chosen.then(|| (chooser.hit().cloned(), chooser.choice().map(|part| part.footprint.clone())));
        chooser.hits = if chooser.symbols() {
            super::with_units(engine.libraries(), results.hits, &chooser.units_open)
        } else {
            results.hits
        };
        chooser.total = results.total;
        chooser.cursor = 0;
        chooser.revealed = None;
        let text = chooser.filter.text.trim().to_owned();
        super::put_choices_first(chooser, &text);
        if let Some((Some(selected), package)) = previous {
            let row = match package {
                Some(id) => chooser.choices.iter().position(|choice| choice.footprint == id),
                None => chooser.hits.iter().enumerate().skip(chooser.choices.len()).find(|(_, hit)| {
                    hit.lib_id == selected.lib_id && hit.unit == selected.unit
                }).map(|(index, _)| index),
            };
            if let Some(at) = row {
                chooser.cursor = at;
            }
        }
        super::super::chooser_online::follow_filter(s);
    }
    let Some(chooser) = s.chooser.as_mut() else { return true };
    if chooser.lookup.waiting {
        let requested = match chooser.choice() {
            Some(choice) => choice.availability != Availability::Checking,
            None => !chooser.searching() && !s.library_load.as_ref().is_some_and(|load| load.reported()),
        };
        if requested {
            chooser.lookup.waiting = false;
            if chooser.hit().is_some_and(|hit| !hit.lib_id.is_empty()) && chooser.choice().is_none_or(|choice| chooser.placeable(choice)) {
                pick(s, None);
                super::panel::focus_canvas(s, tx);
                return true;
            }
        }
    }
    if chooser.choice().is_some() || chooser.preview_at.is_none() {
        refresh_preview(s);
    }
    true
}
