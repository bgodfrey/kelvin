// Port of KiCad 10.0.8 eeschema/dialogs/dialog_sim_command.cpp (the pages and the fields of the Simulation Analysis dialog, and the command that they write).

use std::collections::{BTreeMap, BTreeSet};

use rune::TextEdit;
use serde_json::{Value, json};

use kelvin_engine::library::pattern::CombinedMatcher;
use kelvin_engine::sim::spice_value::{PFX_NONE, SpiceValue};

use super::plot::Margins;
use super::{DEFAULT_OPTIONS, Simulator, TITLE, sim};
use crate::shell::State;
use crate::shell::feedback::Kind;

pub const MARGIN_SIDES: [&str; 4] = ["top", "right", "bottom", "left"];

const TEXTS: [&str; 19] = [
    "ac.points", "ac.start", "ac.stop", "sp.points", "sp.start", "sp.stop", "dc.start1", "dc.stop1", "dc.incr1", "dc.start2", "dc.stop2", "dc.incr2", "tran.step", "tran.final", "tran.initial", "tran.max_step", "noise.points", "noise.start", "noise.stop",
];

pub const OPTION_FLAGS: [(&str, u32); 5] = [("options.paths", 0x10), ("options.voltages", 0x40), ("options.currents", 0x80), ("options.dissipations", 0x100), ("options.events", 0x800)];

pub fn plain_name(page: &str) -> &'static str {
    match page {
        "tran" => "Over time (transient)",
        "ac" => "Over frequency (AC)",
        "dc" => "Sweep a source (DC)",
        "op" => "Steady values (operating point)",
        "noise" => "Noise over frequency",
        "sp" => "S-parameters",
        "pz" => "Poles and zeros",
        "fft" => "Spectrum (FFT)",
        _ => "Custom commands",
    }
}

pub fn page_of_command(command: &str) -> &'static str {
    match command.split_whitespace().next().unwrap_or_default().to_lowercase().as_str() {
        ".tran" => "tran",
        ".ac" => "ac",
        ".dc" => "dc",
        ".op" => "op",
        ".noise" => "noise",
        ".sp" => "sp",
        ".pz" => "pz",
        "fft" | "linearize" => "fft",
        _ => "custom",
    }
}

pub struct Form {
    pub new_tab: bool,
    pub title: String,
    pub types: Vec<(String, String)>,
    pub page: String,
    pub texts: BTreeMap<String, TextEdit>,
    pub flags: BTreeMap<String, bool>,
    pub choices: BTreeMap<String, String>,
    pub custom: TextEdit,
    pub filter: TextEdit,
    pub nets: Vec<String>,
    pub sources: BTreeMap<String, Vec<String>>,
    pub noise_sources: Vec<String>,
    pub signals: Vec<String>,
    pub selected: BTreeSet<String>,
    pub error: Option<String>,
    pub previous: String,
    pub axes: Vec<(usize, String)>,
}

impl Form {
    fn load(reply: &Value, previous: &str, signals: Vec<String>) -> Form {
        let list = |value: &Value| -> Vec<String> { value.as_array().into_iter().flatten().filter_map(|item| item.as_str().map(str::to_owned)).collect() };
        let mut form = Form {
            new_tab: reply["new_tab"].as_bool().unwrap_or(false),
            title: reply["title"].as_str().unwrap_or(TITLE).to_owned(),
            types: reply["types"].as_array().into_iter().flatten().map(|kind| (kind["page"].as_str().unwrap_or_default().to_owned(), kind["label"].as_str().unwrap_or_default().to_owned())).collect(),
            page: reply["page"].as_str().unwrap_or("op").to_owned(),
            texts: BTreeMap::new(),
            flags: BTreeMap::new(),
            choices: BTreeMap::new(),
            custom: TextEdit::new(""),
            filter: TextEdit::new(""),
            nets: list(&reply["nets"]),
            sources: reply["sources"].as_object().into_iter().flatten().map(|(kind, names)| (kind.clone(), list(names))).collect(),
            noise_sources: list(&reply["noise_sources"]),
            signals,
            selected: BTreeSet::new(),
            error: None,
            previous: previous.to_owned(),
            axes: Vec::new(),
        };
        for (page, fields) in reply["fields"].as_object().into_iter().flatten() {
            for (name, value) in fields.as_object().into_iter().flatten() {
                let key = format!("{page}.{name}");
                match value {
                    Value::Bool(flag) => {
                        form.flags.insert(key, *flag);
                    }
                    Value::Array(_) => form.selected = list(value).into_iter().collect(),
                    Value::String(text) if key == "custom.text" => form.custom = TextEdit::new(text),
                    Value::String(text) if TEXTS.contains(&key.as_str()) => {
                        form.texts.insert(key, TextEdit::new(text));
                    }
                    Value::String(text) => {
                        form.choices.insert(key, text.clone());
                    }
                    _ => {}
                }
            }
        }
        form
    }

    fn settings_from(&mut self, simulator: &Simulator) {
        for (key, bit) in OPTION_FLAGS {
            self.flags.insert(key.to_owned(), simulator.options & bit != 0);
        }
        let look = simulator.look;
        self.flags.insert("plot.grid".to_owned(), !look.hide_grid);
        self.flags.insert("plot.legend".to_owned(), look.legend);
        self.flags.insert("plot.dotted".to_owned(), look.dotted);
        self.choices.insert("options.compat".to_owned(), simulator.compat.to_string());
        for (side, value) in MARGIN_SIDES.into_iter().zip([look.margins.top, look.margins.right, look.margins.bottom, look.margins.left]) {
            self.texts.insert(format!("plot.margin_{side}"), TextEdit::new(format!("{}", value.round())));
        }
        if self.new_tab {
            return;
        }
        let Some(run) = simulator.run.as_ref() else { return };
        for slot in 0..3 {
            if !run.traces.iter().any(|trace| trace.axis == slot) {
                continue;
            }
            let fixed = look.fixed[slot];
            let shown = |value: Option<f64>| value.map_or_else(String::new, |value| SpiceValue::new(value, PFX_NONE).to_spice_string());
            self.axes.push((slot, run.titles.y[slot].split(" (").next().unwrap_or_default().to_owned()));
            self.flags.insert(format!("plot.lock{slot}"), fixed.is_some());
            self.texts.insert(format!("plot.min{slot}"), TextEdit::new(shown(fixed.map(|range| range.0))));
            self.texts.insert(format!("plot.max{slot}"), TextEdit::new(shown(fixed.map(|range| range.1))));
        }
    }

    pub fn matching_signals(&self) -> impl Iterator<Item = &String> {
        let matcher = CombinedMatcher::for_signal(&if self.filter.text.is_empty() { "*".to_owned() } else { self.filter.text.to_uppercase() });
        self.signals.iter().filter(move |signal| matcher.find(&signal.to_uppercase()).is_some())
    }

    pub fn text(&self, key: &str) -> &str {
        self.texts.get(key).map_or("", |edit| edit.text.as_str())
    }

    pub fn choice(&self, key: &str) -> &str {
        self.choices.get(key).map_or("", String::as_str)
    }

    pub fn flag(&self, key: &str) -> bool {
        self.flags.get(key).copied().unwrap_or(false)
    }

    pub fn fields(&self) -> Value {
        let page = self.page.as_str();
        let mut fields = serde_json::Map::new();
        let own = |key: &&String| key.starts_with(page) && key[page.len()..].starts_with('.');
        for key in self.texts.keys().filter(own) {
            fields.insert(key[page.len() + 1..].to_owned(), json!(self.text(key)));
        }
        for (key, value) in self.choices.iter().filter(|(key, _)| own(key)) {
            fields.insert(key[page.len() + 1..].to_owned(), json!(value));
        }
        for (key, value) in self.flags.iter().filter(|(key, _)| own(key)) {
            fields.insert(key[page.len() + 1..].to_owned(), json!(value));
        }
        match page {
            "fft" => {
                fields.insert("signals".to_owned(), json!(self.signals.iter().filter(|signal| self.selected.contains(*signal)).collect::<Vec<_>>()));
            }
            "custom" => {
                fields.insert("text".to_owned(), json!(self.custom.text));
            }
            _ => {}
        }
        Value::Object(fields)
    }
}

impl State {
    pub fn simulator_analysis_open(&mut self, new_tab: bool) {
        let simulator = sim(self);
        let current = simulator.run.as_ref().map_or(simulator.command.text.trim(), |run| run.command.as_str()).to_owned();
        let command = if new_tab || current.is_empty() { "*".to_owned() } else { current.clone() };
        let signals = simulator.run.as_ref().map(|run| run.signals.clone()).unwrap_or_default();
        let reply = self.engine.as_ref().map(|engine| engine.query("sim.command_form", &json!({ "command": command })));
        match reply {
            Some(Ok(reply)) => {
                let mut form = Form::load(&reply, if new_tab { "" } else { &current }, signals);
                if !form.new_tab {
                    form.title = plain_name(&form.page).to_owned();
                }
                form.settings_from(sim(self));
                sim(self).analysis = Some(Box::new(form));
            }
            Some(Err(error)) => self.say(Kind::Refusal { near: None }, TITLE, self.refusal_words(&error)),
            None => {}
        }
    }

    fn analysis_mut(&mut self) -> Option<&mut Form> {
        sim(self).analysis.as_deref_mut()
    }

    pub fn simulator_analysis_page(&mut self, page: &str) {
        if let Some(form) = self.analysis_mut() {
            form.page = page.to_owned();
            form.error = None;
        }
    }

    pub fn simulator_analysis_choose(&mut self, key: &str, value: &str) {
        if let Some(form) = self.analysis_mut() {
            form.choices.insert(key.to_owned(), value.to_owned());
        }
    }

    pub fn simulator_analysis_flip(&mut self, key: &str) {
        if let Some(form) = self.analysis_mut() {
            let flag = form.flag(key);
            form.flags.insert(key.to_owned(), !flag);
        }
    }

    pub fn simulator_analysis_signal(&mut self, signal: &str) {
        if let Some(form) = self.analysis_mut() {
            if !form.selected.remove(signal) {
                form.selected.insert(signal.to_owned());
            }
        }
    }

    pub fn simulator_analysis_swap(&mut self) {
        let Some(form) = self.analysis_mut() else { return };
        for name in ["start", "stop", "incr"] {
            let (first, second) = (format!("dc.{name}1"), format!("dc.{name}2"));
            let (a, b) = (form.text(&first).to_owned(), form.text(&second).to_owned());
            form.texts.insert(first, TextEdit::new(&b));
            form.texts.insert(second, TextEdit::new(&a));
        }
        for name in ["type", "source"] {
            let (first, second) = (format!("dc.{name}1"), format!("dc.{name}2"));
            let (a, b) = (form.choice(&first).to_owned(), form.choice(&second).to_owned());
            form.choices.insert(first, b);
            form.choices.insert(second, a);
        }
    }

    fn simulator_apply_settings(&mut self, form: &Form) {
        let simulator = sim(self);
        let mut options = DEFAULT_OPTIONS;
        for (key, bit) in OPTION_FLAGS {
            if !form.flag(key) {
                options &= !bit;
            }
        }
        simulator.options = options;
        simulator.look.hide_grid = !form.flag("plot.grid");
        simulator.look.legend = form.flag("plot.legend");
        simulator.look.docked = form.flag("plot.legend");
        simulator.look.dotted = form.flag("plot.dotted");
        simulator.compat = form.choice("options.compat").parse().unwrap_or(simulator.compat);
        let margin = |side: &str| form.text(&format!("plot.margin_{side}")).trim().parse::<f32>().map_or(0.0, f32::trunc);
        simulator.look.margins = Margins { top: margin("top"), right: margin("right"), bottom: margin("bottom"), left: margin("left") };
        let number = |key: String| Some(form.text(&key)).filter(|text| !text.is_empty()).map(|text| SpiceValue::parse(text).to_double());
        for (slot, _) in &form.axes {
            let range = number(format!("plot.min{slot}")).zip(number(format!("plot.max{slot}")));
            simulator.look.fixed[*slot] = range.filter(|_| form.flag(&format!("plot.lock{slot}")));
        }
    }

    pub fn simulator_analysis_cancel(&mut self) {
        sim(self).analysis = None;
    }

    pub fn simulator_analysis_apply(&mut self) {
        let Some(form) = sim(self).analysis.as_deref() else { return };
        let arguments = json!({ "page": form.page, "fields": form.fields(), "previous": form.previous });
        let new_tab = form.new_tab;
        let Some(reply) = self.engine.as_ref().map(|engine| engine.query("sim.command_build", &arguments)) else { return };
        match reply {
            Err(error) => {
                let message = match error {
                    kelvin_engine::core::CommandError::Argument { reason, .. } => reason.into_owned(),
                    other => other.to_string(),
                };
                if let Some(form) = self.analysis_mut() {
                    form.error = Some(message);
                }
            }
            Ok(reply) => {
                let command = reply["command"].as_str().unwrap_or_default().to_owned();
                let form = sim(self).analysis.take();
                if new_tab {
                    self.simulator_new_tab();
                }
                if let Some(form) = form {
                    self.simulator_apply_settings(&form);
                }
                sim(self).command = TextEdit::new(&command);
                self.simulator_run();
            }
        }
    }
}
