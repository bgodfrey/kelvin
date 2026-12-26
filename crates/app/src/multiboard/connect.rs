// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) kicad/multiboard/mb_sch_frame.cpp (DIALOG_ADD_CONNECTION) and
// mb_asm_frame.cpp (the new mate): the two connectors that a new connection or mate joins, and its type.

use kelvin_engine::multiboard::schematic::{Connection, ConnectionType};
use rune::{El, TextEdit, col, row, text};
use rune_kit::{SegmentedControl, Select, SelectAppearance, TextInput};

use super::diagram::kind_name;
use super::open_window;
use super::system::Picked;
use crate::shell::State;
use crate::shell::dialog_shell::{Body, Footer, Primary, Spec, Width, dialog};
use crate::theme::{space, text as ty};

const FIELD_W: f32 = 184.0;
const KINDS: [ConnectionType; 4] = [ConnectionType::Direct, ConnectionType::Wire, ConnectionType::Cable, ConnectionType::Harness];
const MENUS: [&str; 4] = ["mb-from-board", "mb-from-connector", "mb-to-board", "mb-to-connector"];

const MATES: [&str; 2] = ["Stacked", "Right angle"];

pub(super) struct Choice {
    pub board: String,
    pub connectors: Vec<Connector>,
}

pub(super) struct Connector {
    pub reference: String,
    pub about: String,
    pub used: bool,
}

pub(super) struct Connect {
    choices: Vec<Choice>,
    ends: [(String, String); 2],
    mate: bool,
    kind: usize,
    label: TextEdit,
    menu: Option<usize>,
    problem: Option<String>,
}

impl Connect {
    pub fn new(choices: Vec<Choice>, first: Option<&str>, mate: bool) -> Option<Connect> {
        let first = choices.iter().find(|choice| Some(choice.board.as_str()) == first).or(choices.first())?;
        let second = choices.iter().find(|choice| choice.board != first.board)?;
        let ends = [first, second].map(|choice| (choice.board.clone(), first_free(&choices, &choice.board)));
        Some(Connect { choices, ends, mate, kind: 0, label: TextEdit::new(""), menu: None, problem: None })
    }
}

fn first_free(choices: &[Choice], board: &str) -> String {
    let connectors = choices.iter().find(|choice| choice.board == board).map_or(&[][..], |choice| &choice.connectors);
    connectors.iter().find(|connector| !connector.used).or(connectors.first()).map(|connector| connector.reference.clone()).unwrap_or_default()
}

fn form(s: &mut State) -> &mut Connect {
    open_window(s).connect.as_mut().expect("the connection form is open")
}

fn close(s: &mut State) {
    open_window(s).connect = None;
}

fn accept(s: &mut State) {
    let Some(asked) = &open_window(s).connect else { return };
    let [from, to] = asked.ends.clone();
    let made = if asked.mate {
        let sideways = asked.kind == 1;
        s.assembly_mate(from, to, sideways)
    } else {
        let (label, kind) = (asked.label.text.trim().to_owned(), KINDS[asked.kind]);
        let ((from_module, from_entry), (to_module, to_entry)) = (from, to);
        s.system_connect(Connection { id: String::new(), label, kind, from_module, from_entry, to_module, to_entry, cable_length_mm: 0.0, wire_gauge: String::new(), pin_mappings: Vec::new() })
    };
    match made {
        Ok(()) => close(s),
        Err(problem) => form(s).problem = Some(problem),
    }
}

impl State {
    pub(super) fn system_ask_connection(&mut self) {
        let open = open_window(self);
        let Some(model) = open.system.model() else { return };
        let used = |module: &str, reference: &str| model.connections.iter().any(|connection| [&connection.from_module, &connection.from_entry] == [module, reference] || [&connection.to_module, &connection.to_entry] == [module, reference]);
        let choices = model.modules.iter().map(|module| Choice {
            board: module.id.clone(),
            connectors: module.entries.iter().map(|entry| Connector { reference: entry.reference.clone(), about: format!("{} pins", entry.pins.len()), used: used(&module.id, &entry.reference) }).collect(),
        });
        let first = match &open.system.picked {
            Some(Picked::Module(id)) => Some(id.as_str()),
            _ => None,
        };
        open.connect = Connect::new(choices.collect(), first, false);
    }
}

fn choice(s: &State, asked: &Connect, which: usize, layer: &mut Vec<El>) -> El {
    let (board, connector) = &asked.ends[which / 2];
    let is_board = which % 2 == 0;
    let (names, details): (Vec<&str>, Vec<Option<String>>) = if is_board {
        asked.choices.iter().map(|choice| (choice.board.as_str(), None)).unzip()
    } else {
        asked.choices.iter().filter(|choice| choice.board == *board).flat_map(|choice| &choice.connectors).map(|connector| (connector.reference.as_str(), Some(connector.about.clone()))).unzip()
    };
    Select::new(MENUS[which], &names)
        .details(&details)
        .appearance(SelectAppearance::Field)
        .width(FIELD_W)
        .current(Some(if is_board { board } else { connector }))
        .label(if is_board { "Board" } else { "Connector" })
        .open(asked.menu == Some(which))
        .on_toggle(move |s: &mut State| {
            let asked = form(s);
            asked.menu = if asked.menu == Some(which) { None } else { Some(which) };
        })
        .on_close(|s: &mut State| form(s).menu = None)
        .on_choose(move |s: &mut State, chosen: &str, _| {
            let asked = form(s);
            let connector = is_board.then(|| first_free(&asked.choices, chosen));
            asked.problem = None;
            match connector {
                Some(connector) => asked.ends[which / 2] = (chosen.to_owned(), connector),
                None => chosen.clone_into(&mut asked.ends[which / 2].1),
            }
        })
        .build(&s.theme.kit, layer)
}

pub(super) fn view(s: &State, asked: &Connect, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let mut layer = Vec::new();
    let name = |words: &str| text(words.to_owned()).font(ty::LABEL).color(c.ink_muted).w(72.0);
    let line = || row().min_h(space::CONTROL).gap(space::ROW_PAD).items_center();
    let ends: Vec<El> = [("From", 0), ("To", 2)].into_iter().map(|(words, which)| line().child(name(words)).child(choice(s, asked, which, &mut layer)).child(choice(s, asked, which + 1, &mut layer))).collect();
    let names: Vec<&str> = if asked.mate { MATES.to_vec() } else { KINDS.iter().map(|kind| kind_name(*kind)).collect() };
    let kind = SegmentedControl::new(&names, Some(asked.kind)).label("Type").width(Some(2.0 * FIELD_W + space::ROW_PAD)).on_pick(|s: &mut State, index, _| form(s).kind = index).build(&s.theme.kit).key("mb-new-kind");
    let placeholder = format!("{}_TO_{}", asked.ends[0].1, asked.ends[1].1);
    let label = TextInput::new(&asked.label).width(Some(2.0 * FIELD_W + space::ROW_PAD)).label("Name").placeholder(placeholder).height(space::ROW_H).on_edit(|s: &mut State| &mut form(s).label).on_submit(|s: &mut State, _| accept(s)).build(&s.theme.kit).key("mb-field-new-name");
    let content = col().px(space::DIALOG_PAD).py(space::EDGE).gap(space::ROW_PAD).children(ends).child(line().child(name("Type")).child(kind)).children((!asked.mate).then(|| line().child(name("Name")).child(label)));
    let spec = Spec {
        key: "mb-connect",
        scrim: "mb-connect-scrim",
        content: "mb-connect-content",
        width: Width::Fixed(520.0),
        ..crate::dialogs::sheet_spec(if asked.mate { "Mate two boards" } else { "Connect two boards" }, close)
    };
    let label_ok = if asked.mate { "Mate" } else { "Connect" };
    let ready = asked.ends.iter().all(|(_, connector)| !connector.is_empty());
    let primary = if ready {
        Primary::Ready { key: "mb-connect-ok".to_owned(), label: label_ok.to_owned(), press: accept }
    } else {
        Primary::Blocked { key: "mb-connect-ok".to_owned(), label: label_ok.to_owned(), reason: "One of these boards has no connector.".to_owned() }
    };
    let footer = Footer::Actions { summary: asked.problem.clone(), error: true, extra: Vec::new(), cancel: Some(("Cancel", close)), primary };
    dialog(s, window, spec, Body::Scroll(content), footer).children(layer)
}
