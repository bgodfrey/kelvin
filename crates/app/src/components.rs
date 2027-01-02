mod review;

use std::borrow::Cow;

use kelvin_engine::library::LibraryKind;
use kelvin_engine::component_library::{Component, ComponentLibrary, Status, registry};
use rune::{El, GrowthSpec, Key, KeyEvent, Latest, TextEdit, Tx, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, TextInput};

use crate::library_list::{self, Line, ROW_H};
use crate::shell::chrome::{Cut, group_label, scrolled};
use crate::shell::dialog_shell::{self, Body, Footer, Primary};
use crate::shell::{State, View, tools};
use crate::theme::{kit, text as ty};

#[derive(Clone)]
pub struct Choice {
    pub library: String,
    pub id: String,
    pub mpn: String,
    pub revision: String,
    pub stock_preview: Option<(String, String)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Column {
    Component,
    Symbol,
    Footprint,
}

impl Column {
    fn title(self) -> &'static str {
        match self {
            Self::Component => "Components",
            Self::Symbol => "Symbols",
            Self::Footprint => "Footprints",
        }
    }

    fn value(self, part: &Component) -> &str {
        match self {
            Self::Component => &part.id,
            Self::Symbol => &part.symbol,
            Self::Footprint => &part.footprint,
        }
    }
}

struct Source {
    library: ComponentLibrary,
    revision: String,
}

type Load = Result<Vec<Source>, String>;

fn load() -> Load {
    let mut sources = Vec::new();
    for lib in registry::listed().map_err(|error| error.to_string())? {
        if sources.iter().any(|s: &Source| s.library.name == lib.name) {
            return Err(format!("Two libraries have the name {}. Give them distinct names before placing parts.", lib.name));
        }
        sources.push(Source { revision: lib.revision(), library: lib });
    }
    Ok(sources)
}

pub struct Browser {
    sources: Vec<Source>,
    results: Vec<(usize, usize)>,
    related: std::collections::BTreeMap<(usize, String), Vec<usize>>,
    selected: usize,
    reference: usize,
    column: Column,
    filter: TextEdit,
    worker: Latest<Load>,
    waiting: bool,
    error: Option<String>,
    review: Option<review::Review>,
}

impl Browser {
    fn refresh(&mut self) {
        self.results.clear();
        self.related.clear();
        self.selected = 0;
        self.reference = 0;
        let query = self.filter.text.to_lowercase();
        let words: Vec<_> = query.split_whitespace().collect();
        for (index, source) in self.sources.iter().enumerate() {
            for (at, part) in source.library.components.iter().enumerate() {
                let fields = [&source.library.name, &part.category, &part.id, &part.value, &part.symbol, &part.footprint, &part.description];
                if words.iter().all(|word| fields.iter().any(|s| s.to_lowercase().contains(word))
                    || part.references.iter().any(|r| r.mpn.to_lowercase().contains(word) || r.manufacturer.to_lowercase().contains(word))
                    || part.fields.values().any(|s| s.to_lowercase().contains(word))) {
                    if self.column != Column::Component {
                        let name = self.column.value(part);
                        if name.is_empty() {
                            continue;
                        }
                        let group = self.related.entry((index, name.to_owned())).or_default();
                        group.push(at);
                        if group.len() > 1 {
                            continue;
                        }
                    }
                    self.results.push((index, at));
                }
            }
        }
        let column = self.column;
        self.results.sort_by_key(|&(lib, at)| {
            let part = &self.sources[lib].library.components[at];
            (column.value(part), part.id.as_str())
        });
        self.pick(0);
    }

    fn receive(&mut self, result: Load) {
        self.waiting = false;
        match result {
            Ok(sources) => {
                self.sources = sources;
                self.refresh();
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn pick(&mut self, at: usize) {
        self.selected = at;
        self.reference = self.get(at).and_then(|(_, part)| {
            part.references.iter().position(|r| r.mpn.eq_ignore_ascii_case(self.filter.text.trim()))
        }).unwrap_or(0);
    }

    fn links(&self, at: usize) -> Option<&[usize]> {
        let &(lib, part) = self.results.get(at)?;
        let name = self.column.value(&self.sources[lib].library.components[part]);
        self.related.get(&(lib, name.to_owned())).map(Vec::as_slice)
    }

    fn get(&self, at: usize) -> Option<(&Source, &Component)> {
        let &(lib, part) = self.results.get(at)?;
        let source = &self.sources[lib];
        Some((source, &source.library.components[part]))
    }
}

pub fn open(s: &mut State) {
    let mut v = Browser {
        sources: Vec::new(), results: Vec::new(), related: Default::default(), selected: 0, reference: 0,
        column: Column::Component, filter: TextEdit::new(""), worker: Latest::default(),
        waiting: true, error: None, review: None,
    };
    if let Some(waker) = s.waker.clone() {
        v.worker.set_waker(waker);
        v.worker.request((), |()| load());
    } else {
        v.receive(load());
    }
    s.components = Some(Box::new(v));
}

pub fn poll(s: &mut State) -> bool {
    let Some(v) = s.components.as_mut() else { return false };
    let Some(result) = v.worker.take() else { return false };
    v.receive(result);
    true
}

fn add(_: &mut State, tx: &mut Tx) {
    let options = rune::FileDialogOptions { title: "Choose a component library folder".into(), ..Default::default() };
    tx.open_folder(options, |s: &mut State, result, _| {
        let Some(v) = s.components.as_mut() else { return };
        match result {
            Ok(Some(folder)) => {
                v.error = None;
                v.waiting = true;
                v.sources.clear();
                v.refresh();
                v.worker.request(folder, |dir| {
                    registry::add(&dir).map_err(|e| e.to_string())?;
                    load()
                });
            }
            Ok(None) => {}
            Err(error) => v.error = Some(error.to_string()),
        }
    });
}

fn close(s: &mut State) {
    s.components = None;
}

fn place(s: &mut State) {
    let Some(v) = s.components.as_ref() else { return };
    let Some((source, part)) = v.get(v.selected) else { return };
    if v.waiting || v.review.is_some() || part.status != Status::Approved || s.sheets.is_none() || s.view_only() {
        return;
    }
    let Some(reference) = part.references.get(v.reference) else { return };
    let symbol = part.symbol.clone();
    let stock_preview = (!source.library.owns_symbol(&symbol)).then(|| (part.value.clone(), part.footprint.clone()));
    let choice = Choice { stock_preview, library: source.library.name.clone(), id: part.id.clone(), revision: source.revision.clone(), mpn: reference.mpn.clone() };
    close(s);
    s.set_view(View::Schematic);
    tools::start_component(s, symbol, choice);
}

fn edit(s: &mut State, symbol: bool) {
    let Some(v) = s.components.as_ref() else { return };
    let Some((source, part)) = v.get(v.selected) else { return };
    let id = if symbol { &part.symbol } else { &part.footprint }.clone();
    let Some((nickname, _)) = id.split_once(':') else { return };
    let kind = if symbol { LibraryKind::Symbol } else { LibraryKind::Footprint };
    let Some(engine) = s.engine.as_ref() else { return };
    let target = engine.libraries().library_path(kind, nickname);
    let owned = if symbol {
        source.library.owns_symbol(&id).then(|| source.library.path.join("symbols").join(format!("{nickname}.kicad_sym")))
    } else {
        source.library.owns_footprint(&id).then(|| source.library.path.join("footprints").join(format!("{nickname}.pretty")))
    };
    if let Some(path) = owned && target.as_ref().ok() != Some(&path) {
        if let Some(v) = s.components.as_mut() {
            v.error = Some(format!("Register {} as {nickname} in the project before editing.", path.display()));
        }
        return;
    }
    close(s);
    if symbol {
        if s.ui.view != View::Symbol { s.show_symbol_editor(); }
        s.open_library_symbol(id, true);
    } else {
        if s.ui.view != View::Footprint { s.show_footprint_editor(); }
        s.open_library_footprint(id, true);
    }
}

fn keys(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(v) = s.components.as_mut() else { return false };
    match ev.key {
        Key::Down if v.selected + 1 < v.results.len() => v.pick(v.selected + 1),
        Key::Up if v.selected > 0 => v.pick(v.selected - 1),
        Key::Enter => place(s),
        _ => return false,
    }
    if let Some(v) = s.components.as_ref() {
        tx.scroll_into_view(row_key(s, v.selected).into_owned());
    }
    tx.instant();
    true
}

fn row_key(s: &State, at: usize) -> Cow<'_, str> {
    let Some((source, part)) = s.components.as_ref().and_then(|v| v.get(at)) else { return Cow::Borrowed("") };
    let name = s.components.as_ref().map_or(part.id.as_str(), |v| v.column.value(part));
    Cow::Owned(format!("component-{}:{}-{name}", source.library.name.len(), source.library.name))
}

fn item(s: &State, at: usize) -> El {
    let Some(v) = s.components.as_ref() else { return el() };
    let Some((source, part)) = v.get(at) else { return el() };
    let c = &s.theme.c;
    let name = v.column.value(part);
    let label = if v.column == Column::Component {
        format!("{} · {} · {} · {}", source.library.name, part.id, part.value, part.status)
    } else {
        format!("{} · {name}", source.library.name)
    };
    let (other, tag) = match v.links(at) {
        Some(group) => (source.library.name.clone(), group.len().to_string()),
        None => (part.value.clone(), part.status.to_string()),
    };
    library_list::line(c, Line { name, label, on: at == v.selected, wash: c.selected_wash, keys })
        .on_press(move |s: &mut State| if let Some(v) = s.components.as_mut() { v.pick(at); })
        .on_double_press(move |s: &mut State| {
            if let Some(v) = s.components.as_mut() { v.pick(at); }
            place(s);
        })
        .child(Cut::Middle.text(other).font(ty::LABEL).color(c.ink).w(104.0))
        .child(text(tag).font(ty::LABEL).color(c.ink).w(68.0))
}

fn detail(s: &State, v: &Browser) -> El {
    let c = &s.theme.c;
    let kit = kit(c);
    let mut panel = scrolled(col().grow(1.0).min_w(0.0).min_h(0.0).px(16.0).py(16.0).gap(12.0));
    let Some((source, part)) = v.get(v.selected) else {
        let words = if v.waiting { "Loading libraries…" } else if let Some(error) = &v.error { error }
            else if v.sources.is_empty() { "Choose Add library and select a folder containing library.json." }
            else { "No components match the search." };
        return panel.child(text(words.to_owned()).font(ty::LABEL).color(c.ink_muted).wrap());
    };
    let field = |label: &str, value: &str| row().gap(8.0)
        .child(text(label.to_owned()).w(92.0).font(ty::LABEL).color(c.ink_muted))
        .child(text(value.to_owned()).font(ty::LABEL).color(c.ink).grow(1.0).min_w(0.0).wrap());
    if let Some(group) = v.links(v.selected) {
        panel = panel.child(group_label(c, "Used by"));
        let mut options = scrolled(col().max_h(108.0));
        for &at in group {
            let other = &source.library.components[at];
            let on = part.id == other.id;
            options = options.child(Button::new(format!("{} · {} · {}", other.id, other.value, other.status))
                .variant(if on { ButtonVariant::Neutral } else { ButtonVariant::Ghost })
                .on_press(move |s: &mut State| if let Some(v) = s.components.as_mut() {
                    v.results[v.selected].1 = at;
                    v.pick(v.selected);
                }).build(&kit).key(format!("component-linked-{at}")).checked(on));
        }
        panel = panel.child(options);
    }
    panel = panel.child(group_label(c, &format!("{} / {}", source.library.name, part.category)))
        .child(text(part.id.clone()).font(ty::LABEL_STRONG).color(c.ink).wrap())
        .child(text(part.description.clone()).font(ty::LABEL).color(c.ink_muted).wrap())
        .child(field("Value", &part.value)).child(field("Symbol", &part.symbol)).child(field("Footprint", &part.footprint));
    for (name, value) in &part.fields {
        panel = panel.child(field(name, value));
    }
    panel = panel.child(row().gap(8.0)
        .child(Button::new("Edit symbol").on_press(|s: &mut State| edit(s, true)).build(&kit).key("component-symbol"))
        .child(Button::new("Edit footprint").disabled(part.footprint.is_empty()).on_press(|s: &mut State| edit(s, false)).build(&kit).key("component-footprint")));
    for (at, reference) in part.references.iter().enumerate() {
        let chosen = at == v.reference;
        panel = panel.child(Button::new(format!("{} · {}", reference.manufacturer, reference.mpn))
            .variant(if chosen { ButtonVariant::Neutral } else { ButtonVariant::Ghost })
            .on_press(move |s: &mut State| if let Some(v) = s.components.as_mut() { v.reference = at; })
            .build(&kit).key(format!("component-mpn-{at}")).checked(chosen));
        if chosen {
            for supplier in &reference.suppliers {
                panel = panel.child(field(&supplier.supplier, &supplier.sku));
            }
        }
    }
    panel
}

pub fn view(s: &State, v: &Browser, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let kit = kit(c);
    if let Some(review) = &v.review {
        return review::view(s, v, review, window);
    }
    let filter = TextInput::new(&v.filter).width(None).label("Find a component").placeholder("Search parts, drawings or manufacturer numbers")
        .height(32.0).on_edit(|s: &mut State| &mut s.components.as_mut().unwrap().filter)
        .on_change(|s: &mut State, _| if let Some(v) = s.components.as_mut() { v.refresh(); })
        .on_key(keys).build(&kit).key("component-filter").autofocus();
    let mut tabs = row().items_center().gap(4.0).px(12.0).py(8.0);
    for column in [Column::Component, Column::Symbol, Column::Footprint] {
        let selected = v.column == column;
        tabs = tabs.child(Button::new(column.title()).variant(if selected { ButtonVariant::Neutral } else { ButtonVariant::Ghost })
            .on_press(move |s: &mut State| if let Some(v) = s.components.as_mut() {
                v.column = column;
                v.refresh();
            }).build(&kit).key(format!("components-{}", column.title())).checked(selected));
    }
    tabs = tabs.child(spacer())
        .child(Button::new("Review project").disabled(v.waiting || s.sheets.is_none()).on_press(review::open).build(&kit).key("components-review"))
        .child(Button::new("Add library").disabled(v.waiting).on_press_tx(add).build(&kit).key("components-add"))
        .child(Button::new("Reload").disabled(v.waiting).on_press(open).build(&kit).key("components-reload"));
    let rows = col().key("component-rows").growth(GrowthSpec::default()).virtual_rows(v.results.len(), ROW_H, row_key, item);
    let list = library_list::pane(c, v.column.title(), (window[0] * 0.42).clamp(300.0, 505.0), col().px(12.0).py(8.0).child(filter), rows, None);
    let body = col().w_full().h_full().min_h(0.0).child(tabs).child(row().grow(1.0).min_h(0.0).child(list).child(detail(s, v)));
    let spec = spec("Component Library");
    let selected = v.get(v.selected);
    let reason = match selected {
        None => Some("Choose a component."),
        Some((_, part)) if part.status != Status::Approved => Some("Only approved components can be placed."),
        _ if s.sheets.is_none() => Some("Open a schematic to place this component."),
        _ if s.view_only() => Some("The project is read-only."),
        _ => None,
    };
    let key = "component-place".to_owned();
    let label = "Place in schematic".to_owned();
    let primary = match reason {
        Some(reason) => Primary::Blocked { key, label, reason: reason.to_owned() },
        None => Primary::Ready { key, label, press: place },
    };
    let count = v.results.len();
    let noun = if count == 1 { v.column.title().trim_end_matches('s') } else { v.column.title() };
    let footer = Footer::Actions {
        summary: Some(v.error.clone().unwrap_or_else(|| format!("{count} {}", noun.to_lowercase()))), error: v.error.is_some(), extra: Vec::new(),
        cancel: Some(("Close", close)), primary,
    };
    dialog_shell::dialog(s, window, spec, Body::Fill(body), footer)
}

fn spec(title: &'static str) -> dialog_shell::Spec {
    dialog_shell::Spec {
        key: "component-library", scrim: "component-scrim", content: "component-body",
        width: dialog_shell::Width::Wide { ideal: 1020.0, max: 1220.0 }, height_hint: Some(560.0),
        ..crate::dialogs::sheet_spec(title, close)
    }
}
