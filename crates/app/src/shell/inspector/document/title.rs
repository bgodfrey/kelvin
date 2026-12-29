use std::collections::HashSet;
use std::path::PathBuf;

use kelvin_engine::core::{Call, DocId};
use kelvin_engine::drawing_sheet::{PageInfo, PageSizeType, TitleBlock};
use rune::{TextEdit, Tx};
use serde_json::{Value, json};

use crate::shell::feedback::Kind;
use crate::shell::keymap::Action;
use crate::shell::palette::Target;
use crate::shell::palette::menu::{Pick, Row, toggle_rows};
use crate::shell::{State, View, dock};

pub(super) const PAPER: &str = "document-paper";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleText {
    Title,
    Revision,
    Date,
    Company,
}

impl TitleText {
    pub(super) const ALL: [TitleText; 4] = [TitleText::Title, TitleText::Revision, TitleText::Date, TitleText::Company];

    fn arg(self) -> &'static str {
        match self {
            TitleText::Title => "title",
            TitleText::Revision => "revision",
            TitleText::Date => "date",
            TitleText::Company => "company",
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            TitleText::Title => "Title",
            TitleText::Revision => "Revision",
            TitleText::Date => "Date",
            TitleText::Company => "Company",
        }
    }

    pub(super) fn input_key(self) -> String {
        format!("document-{}-input", self.arg())
    }

    pub(super) fn cell_key(self) -> String {
        format!("document-{}-value", self.arg())
    }

    pub(super) fn of(self, title: &TitleBlock) -> &str {
        match self {
            TitleText::Title => &title.title,
            TitleText::Revision => &title.revision,
            TitleText::Date => &title.date,
            TitleText::Company => &title.company,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PaperPick {
    Size(PageSizeType),
    Portrait(bool),
}

#[derive(Clone, Debug, PartialEq)]
enum Place {
    Board,
    Sheet(PathBuf),
}

pub struct TitleDraft {
    place: Place,
    project: u64,
    pub(super) property: TitleText,
    initial: String,
    pub(in crate::shell) text: TextEdit,
    pub(in crate::shell) error: Option<String>,
    armed: bool,
}

impl State {
    fn title_place(&self) -> Option<Place> {
        match self.ui.view {
            View::Board => self.doc_board.as_ref().map(|_| Place::Board),
            View::Schematic => self.sheets.as_ref().and_then(|sheets| sheets.facts.get(sheets.current)).map(|facts| Place::Sheet(facts.file.clone())),
            _ => None,
        }
    }

    fn page_call(&self, place: &Place, mut args: Value) -> Option<Call> {
        let design = self.engine.as_ref()?.design();
        let command = match place {
            Place::Board => "board.set_page_settings",
            Place::Sheet(file) => {
                let index = design.schematic.as_ref()?.screens.iter().position(|loaded| loaded.file == *file)?;
                args["document"] = json!(design.name(DocId::Screen(index)));
                "schematic.set_page_settings"
            }
        };
        Some(Call { command: command.into(), args })
    }

    fn shown_title(&self) -> Option<&TitleBlock> {
        match self.ui.view {
            View::Board => self.doc_board.as_deref().map(|board| &board.title_block),
            View::Schematic => self.sheets.as_ref().and_then(|sheets| sheets.facts.get(sheets.current)).map(|facts| &facts.title_block),
            _ => None,
        }
    }

    pub(super) fn shown_title_draft(&self) -> Option<&TitleDraft> {
        let shown = self.title_place()?;
        self.title_draft.as_deref().filter(|draft| draft.place == shown)
    }

    pub(in crate::shell) fn begin_title_text(&mut self, property: TitleText, tx: &mut Tx) {
        if !self.commit_title_text() {
            return;
        }
        let (Some(place), Some(title)) = (self.title_place(), self.shown_title()) else { return };
        let initial = property.of(title).to_owned();
        self.title_draft = Some(Box::new(TitleDraft { place, project: self.engine_nonce, property, text: TextEdit::new(initial.clone()), initial, error: None, armed: false }));
        tx.focus_when_shown(property.input_key(), true);
    }

    pub(super) fn step_title_text(&mut self, by: isize, tx: &mut Tx) {
        let Some(property) = self.title_draft.as_ref().map(|draft| draft.property) else { return };
        let at = TitleText::ALL.iter().position(|&held| held == property).expect("every property is listed") as isize + by;
        self.begin_title_text(TitleText::ALL[at.rem_euclid(TitleText::ALL.len() as isize) as usize], tx);
    }

    pub(in crate::shell) fn title_text_waits(&self) -> bool {
        self.title_draft.as_ref().is_some_and(|draft| draft.text.text != draft.initial)
    }

    pub(in crate::shell) fn commit_title_text(&mut self) -> bool {
        let Some(draft) = self.title_draft.take() else { return true };
        if draft.text.text == draft.initial || draft.project != self.engine_nonce {
            return true;
        }
        if self.engine.is_none() {
            self.title_draft = Some(draft);
            return false;
        }
        let Some(call) = self.page_call(&draft.place, json!({ draft.property.arg(): draft.text.text })) else { return true };
        self.engine_send_checked_now(vec![call], |_| {}, move |s, error| s.refuse_title_text(draft, error));
        self.title_draft.is_none()
    }

    fn refuse_title_text(&mut self, mut draft: Box<TitleDraft>, error: String) {
        self.say(Kind::Refusal { near: None }, format!("\u{201c}{}\u{201d} was not written", draft.text.text), error.clone());
        draft.error = Some(error);
        draft.armed = false;
        if self.title_draft.as_ref().is_none_or(|open| open.text.text == open.initial) {
            self.title_draft = Some(draft);
        }
    }

    pub(in crate::shell) fn note_board_facts(&mut self) {
        if let Some(pcb) = self.pcb.as_deref() {
            self.board_facts = Some((pcb.facts, pcb.edges.len()));
        }
    }

    pub(in crate::shell) fn follow_title_text(&mut self, tx: &mut Tx) -> bool {
        let Some(draft) = self.title_draft.as_ref() else { return false };
        let key = draft.property.input_key();
        let untouched = draft.text.text == draft.initial;
        if tx.focused() == Some(key.as_str()) {
            self.title_draft.as_mut().expect("the draft is open").armed = true;
            return false;
        }
        let gone = draft.armed || untouched && self.shown_title_draft().is_none();
        if !gone || self.engine.is_none() {
            return false;
        }
        if !self.commit_title_text() && self.shown_title_draft().is_some() {
            tx.focus_when_shown(key, false);
        }
        true
    }

    pub(in crate::shell) fn commit_title_text_to_leave(&mut self) -> bool {
        let refused = self.title_draft.as_ref().is_some_and(|draft| draft.error.is_some());
        if !refused && self.commit_title_text() {
            return true;
        }
        let Some(place) = self.title_draft.as_ref().map(|draft| draft.place.clone()) else { return true };
        match place {
            Place::Board => self.set_view(View::Board),
            Place::Sheet(file) => {
                self.set_view(View::Schematic);
                let sheet = self.sheets.as_ref().filter(|sheets| sheets.facts.get(sheets.current).is_none_or(|facts| facts.file != file)).and_then(|sheets| sheets.facts.iter().position(|facts| facts.file == file));
                if let Some(index) = sheet {
                    self.go_to_sheet(index);
                }
            }
        }
        self.set_selection(HashSet::new());
        dock::set_open(self, dock::Side::Right, true, dock::via_of(self));
        false
    }

    pub(in crate::shell) fn pick_paper(&mut self, pick: PaperPick) {
        let Some(place) = self.title_place().filter(|_| self.commit_title_text()) else { return };
        let args = match pick {
            PaperPick::Size(size) => json!({ "paper": size.name() }),
            PaperPick::Portrait(portrait) => json!({ "portrait": portrait }),
        };
        self.once_back(move |s| {
            let Some(call) = s.page_call(&place, args) else { return };
            s.engine_send_checked_now(vec![call], |_| {}, |s, error| s.say(Kind::Refusal { near: None }, "Not changed", error));
        });
    }
}

pub(super) fn paper_menu(s: &mut State, page: &PageInfo) {
    let item = |label: &str, pick: Pick, checked: Option<bool>| Row::Item { label: s.tr(label).to_owned(), keys: Vec::new(), pick, disabled: None, checked };
    let mut rows: Vec<Row> = PageSizeType::names()
        .into_iter()
        .filter_map(PageSizeType::from_name)
        .filter(|size| !matches!(size, PageSizeType::User | PageSizeType::Gerber))
        .map(|size| item(size.name(), Pick::Paper(PaperPick::Size(size)), Some(size == page.page_type)))
        .collect();
    rows.push(item("Custom size\u{2026}", Pick::Run(Target::Command(Action::PageSettings)), Some(page.page_type == PageSizeType::User)));
    rows.push(Row::Separator);
    rows.extend([("Landscape", false), ("Portrait", true)].map(|(label, portrait)| item(label, Pick::Paper(PaperPick::Portrait(portrait)), Some(page.portrait == portrait))));
    toggle_rows(s, PAPER, rows);
}
