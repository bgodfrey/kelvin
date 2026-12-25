use crate::shell::chrome::Cut;
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::SystemTime;

use kelvin_engine::kiid::Kiid;
use kelvin_engine::settings::bom_settings::BomPreset;
use kelvin_engine::settings::params::ParamValue;
use rune::{Color, Cursor, El, col, el, row, text};
use serde_json::{Value, json};

use super::super::keymap::Action;
use super::super::open::Opening;
use super::super::{State, View, chrome};
use crate::theme::{Colors, motion, radius, size, space, text as ty};
use crate::shell::feedback::Kind;

const PART_NUMBER_FIELDS: [&str; 14] = [
    "LCSC Part #", "LCSC Part", "LCSC PN", "LCSC P/N", "LCSC Part No.", "LCSC Part Number",
    "JLCPCB Part #", "JLCPCB Part", "JLCPCB PN", "JLCPCB P/N", "JLCPCB Part No.", "JLCPCB Part Number",
    "LCSC", "JLC",
];
const CACHE_VARIABLE: &str = "KELVIN_PARTS_CACHE";
const DAY_SECONDS: u64 = 24 * 60 * 60;

#[derive(Default)]
pub struct Bom {
    pub open: bool,
    table: Option<Table>,
}

pub struct Table {
    key: (PathBuf, u64),
    pub lines: Vec<Line>,
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub quantity: u32,
    pub value: String,
    pub footprint: String,
    pub references: String,
    pub part_number: Option<String>,
    pub offer: Offer,
    pub symbols: Vec<Kiid>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Offer {
    NoPartNumber,
    NotCached,
    Cached { stock: u64, unit_price: Option<f64>, days_old: u64 },
}

impl Bom {
    pub fn lines(&self) -> &[Line] {
        self.table.as_ref().map_or(&[], |table| &table.lines)
    }
}

impl Line {
    pub fn total(&self) -> Option<f64> {
        match self.offer {
            Offer::Cached { unit_price: Some(price), .. } => Some(price * f64::from(self.quantity)),
            _ => None,
        }
    }
}

pub fn toggle(s: &mut State) {
    if s.engine.is_none() {
        s.say(Kind::Refusal { near: None }, "No bill of materials", "Open a project first.");
        return;
    }
    s.workspace.bom.open = !s.workspace.bom.open;
    refresh(s);
}

pub fn refresh(s: &mut State) {
    if !s.workspace.bom.open {
        return;
    }
    let file = super::opened_file(s);
    let Some(engine) = s.engine.as_ref() else { return };
    let key = (file.unwrap_or_else(|| engine.design().dir.clone()), engine.revision());
    if s.workspace.bom.table.as_ref().is_some_and(|table| table.key == key) {
        return;
    }
    let table = match engine.design().schematic.is_some() {
        false => Table { key, lines: Vec::new(), problem: Some("This project has no schematic, so it has no bill of materials.".to_owned()) },
        true => match engine.query("symbol.fields_table", &json!({ "preset": BomPreset::grouped_by_value_footprint().to_json(), "resolve": true })) {
            Ok(answer) => Table { key, lines: lines_of(&answer, &cache_dir()), problem: None },
            Err(error) => Table { key, lines: Vec::new(), problem: Some(error.to_string()) },
        },
    };
    s.workspace.bom.table = Some(table);
}

fn column(answer: &Value, name: &str) -> Option<usize> {
    answer["columns"].as_array()?.iter().position(|column| column["name"].as_str().is_some_and(|found| found.eq_ignore_ascii_case(name)))
}

pub fn lines_of(answer: &Value, cache: &Option<PathBuf>) -> Vec<Line> {
    let at = |name: &str| column(answer, name);
    let (reference, value, footprint, quantity) = (at("Reference"), at("Value"), at("Footprint"), at("${QUANTITY}"));
    let numbers: Vec<usize> = PART_NUMBER_FIELDS.iter().filter_map(|name| at(name)).collect();
    let cell = |cells: &[Value], index: Option<usize>| index.and_then(|index| cells.get(index)).and_then(Value::as_str).unwrap_or_default().to_owned();
    answer["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| {
            let cells = row["cells"].as_array().map_or(&[][..], Vec::as_slice);
            let symbols: Vec<Kiid> = row["symbols"].as_array().into_iter().flatten().filter_map(|symbol| Kiid::parse(symbol["id"].as_str()?)).collect();
            let part_number = numbers.iter().map(|&index| cell(cells, Some(index))).find(|number| !number.trim().is_empty() && number.trim() != "-").map(|number| number.trim().to_owned());
            let quantity = cell(cells, quantity).trim().parse().unwrap_or(symbols.len() as u32);
            let offer = match &part_number {
                None => Offer::NoPartNumber,
                Some(number) => cached_offer(cache, number, quantity),
            };
            Line { quantity, value: cell(cells, value), footprint: short_footprint(&cell(cells, footprint)), references: cell(cells, reference), part_number, offer, symbols }
        })
        .collect()
}

fn short_footprint(full: &str) -> String {
    full.split_once(':').map_or(full, |(_, name)| name).to_owned()
}

pub fn cache_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(CACHE_VARIABLE).filter(|dir| !dir.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    if kelvin_engine::project::user_settings_protected() {
        return None;
    }
    Some(kelvin_engine::project::pcm::user_cache_base()?.join("kelvin").join("parts"))
}

fn cached_offer(cache: &Option<PathBuf>, number: &str, quantity: u32) -> Offer {
    let Some(path) = cache.as_ref().map(|dir| dir.join("data").join(format!("{}.json", number.to_ascii_uppercase()))) else { return Offer::NotCached };
    let Ok(bytes) = std::fs::read(&path) else { return Offer::NotCached };
    let days_old = std::fs::metadata(&path).and_then(|meta| meta.modified()).ok().and_then(|modified| SystemTime::now().duration_since(modified).ok()).map_or(0, |age| age.as_secs() / DAY_SECONDS);
    offer_in(&bytes, number, quantity).map_or(Offer::NotCached, |(stock, unit_price)| Offer::Cached { stock, unit_price, days_old })
}

pub fn offer_in(bytes: &[u8], number: &str, quantity: u32) -> Option<(u64, Option<f64>)> {
    let root: Value = serde_json::from_slice(bytes).ok()?;
    if root["code"].as_i64() != Some(200) {
        return None;
    }
    let entry = root["data"]["componentPageInfo"]["list"].as_array()?.iter().find(|entry| entry["componentCode"].as_str().is_some_and(|code| code.eq_ignore_ascii_case(number)))?;
    let breaks: Vec<(u64, f64)> = entry["componentPrices"].as_array().into_iter().flatten().filter_map(|price| Some((price["startNumber"].as_u64()?, price["productPrice"].as_f64()?))).collect();
    let first = breaks.iter().min_by_key(|(from, _)| *from).map(|(_, price)| *price);
    let at_quantity = breaks.iter().filter(|(from, _)| *from <= u64::from(quantity)).max_by_key(|(from, _)| *from).map(|(_, price)| *price);
    Some((entry["stockCount"].as_u64().unwrap_or(0), at_quantity.or(first)))
}

fn select(s: &mut State, symbols: &[Kiid]) {
    let ids: HashSet<Kiid> = symbols.iter().copied().collect();
    s.set_selection(ids);
    s.probe_other = true;
    if matches!(s.ui.view, View::Board | View::Schematic) {
        s.cross_probe(false);
    }
}

pub fn price_text(value: f64) -> String {
    if value >= 1.0 {
        return format!("${value:.2}");
    }
    let digits = format!("{value:.4}");
    format!("${}", digits.trim_end_matches('0').trim_end_matches('.'))
}

fn offer_cells(c: &Colors, line: &Line) -> (El, El, El) {
    let muted = |words: &str| text(words).font(ty::LABEL).color(c.ink_muted);
    let figure = |words: String, color: Color| text(words).font(ty::FIGURE).color(color);
    match line.offer {
        Offer::NoPartNumber => (muted("No part number"), el(), el()),
        Offer::NotCached => (muted("Not fetched"), el(), el()),
        Offer::Cached { stock, unit_price, .. } => {
            let stock_color = if stock < u64::from(line.quantity) { c.error } else { c.ink };
            let unit = unit_price.map_or_else(|| muted("No price"), |price| figure(price_text(price), c.ink));
            let total = line.total().map_or_else(el, |total| figure(price_text(total), c.ink));
            (figure(format!("{stock}"), stock_color), unit, total)
        }
    }
}

#[derive(Clone, Copy)]
struct Columns {
    stock: bool,
    prices: bool,
}

fn cells(columns: Columns, qty: El, value: El, footprint: El, references: El, stock: El, unit: El, total: El) -> El {
    let priced = |row: El| if columns.prices { row.child(el().w(size::COLUMN_S).child(unit)).child(el().w(size::COLUMN_S).child(total)) } else { row };
    let row = row().gap(space::EDGE)
        .items_center()
        .w_full()
        .child(el().w(size::COLUMN_XS).child(qty))
        .child(el().w(size::COLUMN_L).min_w(0.0).child(value))
        .child(el().w(size::COLUMN_XL).min_w(0.0).child(footprint))
        .child(el().grow(1.0).min_w(0.0).child(references))
        .children(columns.stock.then(|| el().w(size::COLUMN_M).child(stock)));
    priced(row)
}

fn columns(table: &Table) -> Columns {
    Columns { stock: table.lines.iter().any(|line| line.offer != Offer::NoPartNumber), prices: table.lines.iter().any(|line| matches!(line.offer, Offer::Cached { .. })) }
}

fn header(c: &Colors, columns: Columns) -> El {
    let label = |words: &str| text(words).font(ty::MICRO).color(c.ink_muted);
    cells(columns, label("Qty"), label("Value"), label("Footprint"), label("References"), label("Stock"), label("Unit"), label("Line")).h(space::ROW_H).px(space::ROW_PAD + space::STRIP_PAD)
}

fn line_row(s: &State, columns: Columns, index: usize, line: &Line) -> El {
    let c = &s.theme.c;
    let picked = !line.symbols.is_empty() && line.symbols.iter().all(|id| s.selected.contains(id));
    let (stock, unit, total) = offer_cells(c, line);
    let symbols = line.symbols.clone();
    cells(
        columns,
        text(format!("{}", line.quantity)).font(ty::FIGURE).color(c.ink),
        Cut::Middle.text(line.value.clone()).font(ty::LABEL).color(c.ink),
        Cut::Middle.text(line.footprint.clone()).font(ty::LABEL).color(c.ink_muted),
        Cut::Middle.text(line.references.clone()).font(ty::MONO).color(c.ink),
        stock,
        unit,
        total,
    )
    .key(format!("bom-line-{index}"))
    .h(space::ROW_H)
    .px(space::ROW_PAD)
    .radius(radius::ROW)
    .fill(if picked { c.active } else { Color::TRANSPARENT })
    .role("row")
    .label(format!("{} × {} {}", line.quantity, line.value, line.references))
    .focus_selected(picked)
    .cursor(Cursor::Pointer)
    .hover(c.hover)
    .press(c.pressed)
    .motion(motion::FAST)
    .on_press_tx(move |s: &mut State, tx| {
        tx.instant();
        select(s, &symbols);
    })
}

fn summary(c: &Colors, table: &Table) -> El {
    let parts: u32 = table.lines.iter().map(|line| line.quantity).sum();
    let priced: Vec<f64> = table.lines.iter().filter_map(Line::total).collect();
    let unpriced = table.lines.len() - priced.len();
    let mut words = format!("{} lines · {parts} parts", table.lines.len());
    if !priced.is_empty() {
        words.push_str(&format!(" · {} for one board", price_text(priced.iter().sum())));
    }
    if unpriced > 0 && !priced.is_empty() {
        words.push_str(&format!(", {unpriced} lines without a price"));
    }
    let oldest = table.lines.iter().filter_map(|line| if let Offer::Cached { days_old, .. } = line.offer { Some(days_old) } else { None }).max();
    let source = match oldest {
        Some(0) => "Stock and prices from the parts cache, fetched today.".to_owned(),
        Some(1) => "Stock and prices from the parts cache, up to 1 day old.".to_owned(),
        Some(days) => format!("Stock and prices from the parts cache, up to {days} days old."),
        None => "No stock or price is cached. Import a part by its LCSC number to fetch them.".to_owned(),
    };
    row().h(space::ROW_H).px(space::ROW_PAD).gap(space::EDGE).items_center().child(text(words).font(ty::FIGURE).color(c.ink)).child(el().grow(1.0)).child(Cut::Tail.text(source).font(ty::LABEL).color(c.ink_muted).min_w(0.0))
}

fn shown(s: &State) -> bool {
    s.workspace.bom.open && matches!(s.opening, Opening::Ready) && matches!(s.ui.view, View::Board | View::Schematic)
}

pub fn view(s: &State) -> Option<El> {
    let bom = &s.workspace.bom;
    if !shown(s) {
        return None;
    }
    let c = &s.theme.c;
    let title = row().h(space::CONTROL).pl(space::EDGE).pr(space::STRIP_PAD).gap(space::BUTTON_GAP).items_center()
        .child(text("Bill of materials").font(ty::LABEL_STRONG).color(c.ink))
        .child(el().grow(1.0))
        .child(chrome::caps(c, &s.keymap.caps(Action::ToggleBom)))
        .child(chrome::icon_button(c, "bom-close".into(), &rune_kit::glyphs::CLOSE, space::ROW_H, false).role("button").label("Close the bill of materials").on_press(|s: &mut State| s.run(Action::ToggleBom)));
    let body = match bom.table.as_ref() {
        None => col().padding(space::DIALOG_PAD).child(text("Reading the schematic").font(ty::LABEL).color(c.ink_muted)),
        Some(table) if table.problem.is_some() => col().padding(space::DIALOG_PAD).gap(space::STRIP_PAD).child(text("No bill of materials").font(ty::BODY_STRONG).color(c.ink)).child(text(table.problem.clone().unwrap_or_default()).font(ty::LABEL).color(c.ink_muted).wrap()),
        Some(table) if table.lines.is_empty() => col().padding(space::DIALOG_PAD).child(text("The schematic has no symbols that go on the board.").font(ty::LABEL).color(c.ink_muted)),
        Some(table) => col().w_full().min_h(0.0).grow(1.0)
            .child(header(c, columns(table)))
            .child(el().h(0.5).w_full().fill(c.rule))
            .child(crate::shell::chrome::scrolled(col().key("bom-lines").w_full().px(space::STRIP_PAD).py(space::STRIP_PAD).grow(1.0).min_h(0.0)).reveal_selected(true).children(table.lines.iter().enumerate().map(|(index, line)| line_row(s, columns(table), index, line))))
            .child(el().h(0.5).w_full().fill(c.rule))
            .child(summary(c, table)),
    };
    Some(
        chrome::surface(c)
            .key("bom")
            .role("region")
            .label("Bill of materials")
            .w_full()
            .max_w(if super::super::hud::compact() { rune::memo::layout_size("shell").map_or(size::DRAWER_W, |[w, _]| w) } else { size::DRAWER_W })
            .h(size::DRAWER_H)
            .clip_rounded(radius::PANEL)
            .transition(motion::fade(motion::MODERATE, motion::FAST_EXIT))
            .child(title)
            .child(el().h(0.5).w_full().fill(c.rule))
            .child(body),
    )
}
