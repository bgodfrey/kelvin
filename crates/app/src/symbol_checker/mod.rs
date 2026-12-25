// Port of KiCad 10.0.8 eeschema/tools/sch_inspection_tool.cpp (SCH_INSPECTION_TOOL::CheckSymbol: the messages of CheckLibSymbol in an HTML message box titled "Symbol Warnings", or the information "No symbol issues found.") for the symbol editor: Inspect > Symbol Checker.

use crate::shell::feedback::Kind;

pub mod scenes;
mod view;

use rune_kit::Kit;
use serde_json::json;

pub use view::view;

use crate::shell::model::Units;
use crate::shell::State;
use crate::theme::kit;

pub const NO_ISSUES: &str = "No symbol issues found.";

pub type Line = Vec<(String, bool)>;

pub struct SymbolChecker {
    pub lines: Vec<Line>,
    pub kit: Kit,
}

impl SymbolChecker {
    pub fn plain(&self) -> Vec<String> {
        self.lines.iter().map(|line| line.iter().map(|(text, _)| text.as_str()).collect()).collect()
    }
}

fn decoded(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&")
}

pub fn styled_lines(html: &str) -> Vec<Line> {
    let mut lines: Vec<Line> = vec![Vec::new()];
    let mut bold = false;
    let mut rest = html;
    let push = |text: &str, bold: bool, lines: &mut Vec<Line>| {
        for (at, part) in decoded(text).split('\n').enumerate() {
            if at > 0 {
                lines.push(Vec::new());
            }
            if !part.is_empty() {
                lines.last_mut().expect("a line is open").push((part.to_owned(), bold));
            }
        }
    };
    while let Some(open) = rest.find('<') {
        push(&rest[..open], bold, &mut lines);
        let Some(close) = rest[open..].find('>') else { break };
        let tag = rest[open + 1..open + close].trim().to_ascii_lowercase();
        match tag.as_str() {
            "b" => bold = true,
            "/b" => bold = false,
            "br" => lines.push(Vec::new()),
            _ => {}
        }
        rest = &rest[open + close + 1..];
    }
    push(rest, bold, &mut lines);
    for line in &mut lines {
        if let Some((text, _)) = line.last_mut() {
            *text = text.trim_end().to_owned();
        }
    }
    lines
}

impl State {
    pub fn open_symbol_checker(&mut self) {
        if !self.symbol_call_ready() {
            return;
        }
        let units = match self.doc.cursor.units {
            Units::Mm => "mm",
            Units::Mil => "mils",
            Units::Inch => "in",
        };
        let (library, symbol) = self.symbol_editor.open.as_deref().and_then(|lib_id| lib_id.split_once(':')).map(|(a, b)| (a, b)).expect("a symbol is open");
        let args = json!({ "library": library, "symbol": symbol, "grid": self.grid(), "units": units });
        let answer = self.engine.as_ref().map(|engine| engine.query("lib_symbol.check", &args));
        match answer {
            Some(Ok(answer)) => {
                let messages = answer["messages"].as_array().map(Vec::as_slice).unwrap_or_default();
                let lines = if messages.is_empty() { vec![vec![(NO_ISSUES.to_owned(), false)]] } else { messages.iter().filter_map(|message| message.as_str()).flat_map(styled_lines).collect() };
                self.symbol_checker = Some(Box::new(SymbolChecker { lines, kit: kit(&self.theme.c) }));
                self.ui.palette_open = false;
            }
            Some(Err(error)) => self.say(Kind::Refusal { near: None }, "Symbol Checker", error.to_string()),
            None => {}
        }
    }

    pub fn close_symbol_checker(&mut self) {
        self.symbol_checker = None;
    }

    fn symbol_call_ready(&self) -> bool {
        self.symbol_editor.open.is_some() && self.ui.view == crate::shell::View::Symbol
    }
}
