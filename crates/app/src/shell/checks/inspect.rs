// Port of KiCad 10.0.8 pcbnew/tools/board_inspection_tool.cpp for the checks panel: the book reporter dialogs of
// InspectDRCError, InspectClearance and InspectConstraints, as a report under the marker detail.

use kelvin_engine::pcb::drc::code::DrcCode;
use kelvin_engine::pcb::drc::inspection::{InspectKind, Inspector};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::lib_symbol::LibSymbol;
use kelvin_engine::sch::screen::SchItem;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_render::library::{footprints_preview_tinted, symbol_preview};
use serde_json::{Value, json};

use super::super::model::Units;
use super::super::{PREVIEW, State, View};
use super::Checker;
use crate::theme::schematic::{sheet_colors, to_color4d};

pub const VISUAL_W: f32 = 248.0;
pub const VISUAL_H: f32 = 200.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Schematic,
    Both,
    Library,
}

#[derive(Clone, Debug, PartialEq)]
pub enum VisualSubject {
    Symbol { schematic: LibSymbol, library: LibSymbol, unit: i32, body_style: i32 },
    Footprint { board: Box<Footprint>, library: Box<Footprint> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct VisualDiff {
    pub subject: VisualSubject,
    pub shown: Shown,
    pub blend: u8,
    pub drawn: bool,
}

pub const BLEND_BOARD: u8 = 0;
pub const BLEND_BOTH: u8 = 50;
pub const BLEND_LIBRARY: u8 = 100;

fn blend_of(shown: Shown) -> u8 {
    match shown {
        Shown::Schematic => BLEND_BOARD,
        Shown::Both => BLEND_BOTH,
        Shown::Library => BLEND_LIBRARY,
    }
}

fn forced_transparency(blend: u8) -> [u8; 2] {
    let pct = f64::from(blend.min(100)) / 100.0;
    let dip = 30.0 * (1.0 - (2.0 * pct - 1.0).abs());
    let board = (pct * 100.0 - dip).clamp(0.0, 100.0);
    let library = ((1.0 - pct) * 100.0 - dip).clamp(0.0, 100.0);
    [board, library].map(|value| value.round() as u8)
}

fn packed(color: kelvin_engine::settings::color4d::Color4d) -> u32 {
    let byte = |value: f64| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    (byte(color.r) << 16) | (byte(color.g) << 8) | byte(color.b)
}

impl VisualDiff {
    pub fn is_shown(&self, shown: Shown) -> bool {
        self.shown == shown
    }

    pub fn first_label(&self) -> &'static str {
        match self.subject {
            VisualSubject::Symbol { .. } => "Schematic",
            VisualSubject::Footprint { .. } => "Board",
        }
    }

    pub fn caption(&self) -> String {
        match &self.subject {
            VisualSubject::Symbol { library, .. } => {
                let shown = library.lib_id.format();
                if shown.is_empty() { library.name.clone() } else { shown }
            }
            VisualSubject::Footprint { board, .. } => board.fpid.format(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading(String),
    Item(String),
    Text(String),
    Link { before: String, label: String, target: String },
    Gap,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InspectPage {
    pub title: String,
    pub blocks: Vec<Block>,
    pub layers: Vec<(String, Vec<Block>)>,
}

impl InspectPage {
    pub fn shown(&self, layer: usize) -> &[Block] {
        self.layers.get(layer).map_or(&self.blocks, |(_, blocks)| blocks)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Inspection {
    pub title: String,
    pub pages: Vec<InspectPage>,
    pub page: usize,
    pub layer: usize,
    pub marker: Option<u32>,
    pub visual: Option<VisualDiff>,
}

impl Inspection {
    pub fn shown(&self) -> Option<&InspectPage> {
        self.pages.get(self.page)
    }

    pub fn compare_identical(&self) -> bool {
        self.pages
            .iter()
            .find(|page| page.title == "Summary")
            .is_some_and(|page| page.blocks.iter().any(|block| matches!(block, Block::Text(text) if text == "No relevant differences detected.")))
    }

    pub fn compare_verdict(&self) -> Option<String> {
        if self.compare_identical() {
            return Some("Identical \u{2014} 0 differences".to_owned());
        }
        let page = self.pages.iter().find(|page| page.title == "Summary")?;
        let mut count = 0;
        for block in &page.blocks {
            match block {
                Block::Text(message) if message.starts_with("The library") => return Some(message.clone()),
                Block::Link { before, target, .. } if target == "CONFIG" => return Some(before.clone()),
                Block::Text(_) => count += 1,
                _ => {}
            }
        }
        match count {
            0 => Some("No comparison result available.".to_owned()),
            1 => Some("1 difference".to_owned()),
            n => Some(format!("{n} differences")),
        }
    }

    pub fn answer(&self) -> Vec<String> {
        const STARTS: [&str; 7] = ["Resolved", "Items belong", "Min clearance", "No '", "Item ", "Zone clearance", "Assertion"];
        let Some(page) = self.shown().filter(|page| page.title != "Summary") else { return Vec::new() };
        page.shown(self.layer)
            .iter()
            .filter_map(|block| match block {
                Block::Text(text) if STARTS.iter().any(|start| text.starts_with(start)) => Some(text.clone()),
                _ => None,
            })
            .collect()
    }
}

fn unescape(text: &str) -> String {
    text.replace("&nbsp;", " ").replace("&nbsp", " ").replace("&quot;", "\"").replace("&apos;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

fn strip_tags(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => plain.push(c),
            _ => {}
        }
    }
    crate::shell::net_name::display_net(&unescape(&plain))
}

pub fn blocks(lines: &[String]) -> Vec<Block> {
    let mut blocks = Vec::new();
    for line in lines {
        if line.is_empty() {
            if !matches!(blocks.last(), Some(Block::Gap) | None) {
                blocks.push(Block::Gap);
            }
        } else if let Some(title) = line.strip_prefix("<h7>").and_then(|rest| rest.strip_suffix("</h7>")) {
            blocks.push(Block::Heading(strip_tags(title)));
        } else if line.starts_with("<ul>") {
            blocks.extend(line.split("<li>").skip(1).map(|item| Block::Item(strip_tags(item.split("</li>").next().unwrap_or("")))));
        } else if let Some((before, rest)) = line.split_once("<a href='$") {
            let (target, rest) = rest.split_once("'>").unwrap_or((rest, ""));
            let label = rest.split("</a>").next().unwrap_or("");
            blocks.push(Block::Link { before: strip_tags(before).trim().to_owned(), label: strip_tags(label), target: target.to_owned() });
        } else {
            blocks.push(Block::Text(strip_tags(line)));
        }
    }
    while matches!(blocks.last(), Some(Block::Gap)) {
        blocks.pop();
    }
    blocks
}

pub fn pages(reply: &Value) -> Vec<InspectPage> {
    let lines = |value: &Value| -> Vec<String> { value.as_array().map(|lines| lines.iter().filter_map(|l| l.as_str().map(str::to_owned)).collect()).unwrap_or_default() };
    reply["pages"]
        .as_array()
        .map(|pages| {
            pages
                .iter()
                .map(|page| InspectPage {
                    title: crate::shell::net_name::display_net(page["title"].as_str().unwrap_or_default()),
                    blocks: blocks(&lines(&page["lines"])),
                    layers: page["layers"]
                        .as_array()
                        .map(|layers| layers.iter().map(|l| (l["name"].as_str().unwrap_or_default().to_owned(), blocks(&lines(&l["lines"])))).collect())
                        .unwrap_or_default(),
                })
                .collect()
        })
        .unwrap_or_default()
}

const COMPARE_FOOTPRINT: &str = "Compare Footprint with Library";
const COMPARE_SYMBOL: &str = "Compare Symbol with Library";
const BUS_SYNTAX_HELP: &str = "Show Bus Syntax Help";

pub fn kind_of(shown: Checker, code: &str) -> Option<&'static str> {
    if shown == Checker::Electrical {
        return match code {
            "lib_symbol_mismatch" => Some(COMPARE_SYMBOL),
            "bus_to_net_conflict" => Some(BUS_SYNTAX_HELP),
            _ => None,
        };
    }
    let code = DrcCode::from_settings_key(code).filter(|code| *code != DrcCode::StarvedThermal)?;
    match Inspector::inspect_menu_kind(code)? {
        InspectKind::Clearance => Some("Clearance Resolution"),
        InspectKind::Constraints => Some("Constraints Resolution"),
        InspectKind::DiffFootprint => Some(COMPARE_FOOTPRINT),
    }
}

impl State {
    fn frame_args(&self, mut args: Value, layer: bool) -> Value {
        let object = args.as_object_mut().expect("the arguments are an object");
        if layer {
            let name = self.doc.layer(self.doc.active_layer).map(|l| l.name.clone()).unwrap_or_else(|| "F.Cu".to_owned());
            object.insert("layer".to_owned(), json!(name));
        }
        object.insert("units".to_owned(), json!(match self.doc.cursor.units {
            Units::Mm => "mm",
            Units::Mil => "mils",
            Units::Inch => "in",
        }));
        args
    }

    fn show_inspection(&mut self, checker: Checker, title: &str, query: &str, args: Value, marker: Option<u32>) {
        let Some(engine) = self.engine.as_ref() else { return };
        match engine.query(query, &args) {
            Ok(reply) => {
                let pages = pages(&reply);
                self.ui.checks_open = true;
                self.show_checker(checker);
                self.checks.inspection = Some(Inspection { title: title.to_owned(), pages, page: 0, layer: 0, marker, visual: None });
            }
            Err(error) => self.say(super::super::feedback::Kind::Refusal { near: None }, "No report", error.to_string()),
        }
    }

    pub fn inspect_violation(&mut self, id: u32) {
        let Some(subject) = self.checks.subject(id) else { return };
        let Some(kind) = kind_of(self.checks.shown, subject.code) else { return };
        if kind == BUS_SYNTAX_HELP {
            self.show_bus_syntax_help();
            return;
        }
        let Some(violation) = self.doc.violations.iter().find(|v| v.id == id) else { return };
        let Some(first) = violation.ids.first().copied() else { return };
        match kind {
            COMPARE_FOOTPRINT => self.diff_footprint(first, Some(id)),
            COMPARE_SYMBOL => self.diff_symbol(first, Some(id)),
            _ => {
                let items: Vec<String> = violation.ids.iter().map(|id| id.to_string()).collect();
                let args = self.frame_args(json!({ "code": subject.code, "items": items }), true);
                self.show_inspection(Checker::Design, kind, "board.inspect_violation", args, Some(id));
            }
        }
    }

    pub fn inspect_clearance(&mut self) {
        if self.ui.view != View::Board {
            return;
        }
        let ids: Vec<Kiid> = self.selected.iter().copied().collect();
        match ids[..] {
            [a, b] => self.inspect_clearance_of(a, b),
            [] => super::super::tools::start_inspect_pick(self, true, None),
            [first] => super::super::tools::start_inspect_pick(self, true, Some(first)),
            _ => super::super::tools::start_inspect_pick(self, true, None),
        }
    }

    pub fn inspect_clearance_of(&mut self, a: Kiid, b: Kiid) {
        let args = self.frame_args(json!({ "a": a.to_string(), "b": b.to_string() }), true);
        self.show_inspection(Checker::Design, "Clearance Resolution", "board.inspect_clearance", args, None);
    }

    pub fn inspect_constraints(&mut self) {
        if self.ui.view != View::Board {
            return;
        }
        let ids: Vec<Kiid> = self.selected.iter().copied().collect();
        match ids[..] {
            [item] => self.inspect_constraints_of(item),
            [] => super::super::tools::start_inspect_pick(self, false, None),
            _ => self.say(super::super::feedback::Kind::Refusal { near: None }, "Constraints resolution", "Select a single item for a constraints resolution report."),
        }
    }

    pub fn inspect_constraints_of(&mut self, item: Kiid) {
        let args = self.frame_args(json!({ "item": item.to_string() }), false);
        self.show_inspection(Checker::Design, "Constraints Resolution", "board.inspect_constraints", args, None);
    }

    pub fn diff_footprint(&mut self, footprint: Kiid, marker: Option<u32>) {
        let args = self.frame_args(json!({ "item": footprint.to_string() }), false);
        self.show_inspection(Checker::Design, COMPARE_FOOTPRINT, "board.diff_footprint", args, marker);
        let visual = self.engine.as_ref().and_then(|engine| engine.footprint_diff_pair(footprint)).map(|(board, library)| VisualDiff {
            subject: VisualSubject::Footprint { board: Box::new(board), library: Box::new(library) },
            shown: Shown::Both,
            blend: BLEND_BOTH,
            drawn: false,
        });
        if let Some(report) = self.checks.inspection.as_mut().filter(|_| visual.is_some()) {
            report.pages.push(InspectPage { title: "Visual".to_owned(), blocks: Vec::new(), layers: Vec::new() });
            report.visual = visual;
        }
        self.refresh_visual_diff();
    }

    pub fn diff_selected_footprint(&mut self) {
        let ids = self.shown_selection();
        if self.ui.view != View::Board || ids.len() != 1 {
            self.say(super::super::feedback::Kind::Refusal { near: None }, "Compare footprint", "Select a footprint to diff with its library equivalent.");
            return;
        }
        self.diff_footprint(ids[0], None);
    }

    pub fn diff_symbol(&mut self, symbol: Kiid, marker: Option<u32>) {
        self.show_inspection(Checker::Electrical, COMPARE_SYMBOL, "sch.diff_symbol", json!({ "item": symbol.to_string() }), marker);
        let visual = self.engine.as_ref().and_then(|engine| visual_of(engine, symbol));
        if let Some(report) = self.checks.inspection.as_mut().filter(|_| visual.is_some()) {
            report.pages.push(InspectPage { title: "Visual".to_owned(), blocks: Vec::new(), layers: Vec::new() });
            report.visual = visual;
        }
        self.refresh_visual_diff();
    }

    pub fn set_visual_shown(&mut self, shown: Shown) {
        if let Some(visual) = self.checks.inspection.as_mut().and_then(|report| report.visual.as_mut()) {
            visual.shown = shown;
            visual.blend = blend_of(shown);
        }
        self.refresh_visual_diff();
    }

    pub fn set_visual_blend(&mut self, blend: u8) {
        if let Some(visual) = self.checks.inspection.as_mut().and_then(|report| report.visual.as_mut()) {
            visual.blend = blend.min(BLEND_LIBRARY);
            visual.shown = Shown::Both;
        }
        self.refresh_visual_diff();
    }

    pub fn toggle_visual_ab(&mut self) {
        if let Some(visual) = self.checks.inspection.as_mut().and_then(|report| report.visual.as_mut()) {
            if visual.blend == BLEND_BOARD {
                visual.blend = BLEND_LIBRARY;
                visual.shown = Shown::Library;
            } else {
                visual.blend = BLEND_BOARD;
                visual.shown = Shown::Schematic;
            }
        } else {
            return;
        }
        self.refresh_visual_diff();
    }

    fn refresh_visual_diff(&mut self) {
        let Some(visual) = self.checks.inspection.as_ref().and_then(|report| report.visual.clone()) else { return };
        let identical = self.checks.inspection.as_ref().is_some_and(|report| report.compare_identical());
        let size = (VISUAL_W as u32, VISUAL_H as u32);
        let preview = match &visual.subject {
            VisualSubject::Symbol { schematic, library, unit, body_style } => {
                let shown = match visual.shown {
                    Shown::Schematic => schematic.clone(),
                    Shown::Library => library.clone(),
                    Shown::Both if identical => schematic.clone(),
                    Shown::Both => {
                        let mut both = schematic.clone();
                        both.items.extend(library.items.iter().cloned());
                        both
                    }
                };
                let overriding = self.override_item_colors();
                let colors = sheet_colors(self.ui.layer_colors, &self.theme.c, self.ui.user_theme.as_deref());
                let appearance = &self.ui.eeschema;
                let unit = if *unit == 0 { 1 } else { *unit };
                let body_style = if *body_style == 0 { 1 } else { *body_style };
                symbol_preview(&shown, unit, body_style, size, |render| {
                    render.apply_appearance(appearance);
                    render.layer_colors = colors.into_iter().collect();
                    render.override_item_colors = overriding;
                })
            }
            VisualSubject::Footprint { board, library } => {
                let [board_fade, library_fade] = forced_transparency(visual.blend);
                let board_tint = packed(to_color4d(self.theme.c.error));
                let library_tint = packed(to_color4d(self.theme.c.accent));
                footprints_preview_tinted(
                    &[(&**board, board_fade, board_tint), (&**library, library_fade, library_tint)],
                    self.ui.layer_colors.board(self.theme.c.appearance),
                    size,
                )
            }
        };
        let drawn = preview.is_some();
        if let Some(preview) = preview {
            let canvas = &mut self.canvases[PREVIEW];
            canvas.scene = preview.scene;
            canvas.jump_to((preview.camera.center, preview.camera.pixels_per_nm));
        }
        if let Some(visual) = self.checks.inspection.as_mut().and_then(|report| report.visual.as_mut()) {
            visual.drawn = drawn;
        }
    }

    pub fn compared_symbol(&self) -> Option<Kiid> {
        self.selected.iter().copied().find(|id| self.doc.components.iter().any(|c| c.symbols.iter().any(|s| s.id == *id)))
    }

    pub fn diff_selected_symbol(&mut self) {
        let Some(symbol) = self.compared_symbol() else {
            self.say(super::super::feedback::Kind::Refusal { near: None }, "Compare symbol", "Select a symbol to diff against its library equivalent.");
            return;
        };
        self.diff_symbol(symbol, None);
    }
}

fn visual_of(engine: &kelvin_engine::core::Engine, id: Kiid) -> Option<VisualDiff> {
    let schematic = engine.design().schematic.as_ref()?;
    let (screen, symbol) = schematic.screens.iter().find_map(|screen| {
        screen.screen.items.iter().find_map(|item| match item {
            SchItem::Symbol(symbol) if symbol.uuid == id => Some((screen, symbol)),
            _ => None,
        })
    })?;
    let mut placed = screen.screen.lib_symbols.get(&symbol.sch_symbol_library_name())?.clone();
    placed.fields = symbol
        .fields
        .iter()
        .map(|field| {
            let mut moved = field.clone();
            moved.text.pos = moved.text.pos - symbol.position;
            moved
        })
        .collect();
    let library = engine.libraries().symbol(&format!("{}:{}", symbol.lib_id.lib_nickname, symbol.lib_id.item_name)).ok()?;
    Some(VisualDiff { subject: VisualSubject::Symbol { schematic: placed, library, unit: symbol.unit, body_style: symbol.body_style }, shown: Shown::Both, blend: BLEND_BOTH, drawn: false })
}
