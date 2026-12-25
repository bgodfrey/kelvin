mod board;
mod copper;
mod frame;
mod schematic;

use serde_json::{Map, Value};

pub use board::brief_boards;
pub use schematic::{brief_cross, brief_schematics};

const REPLY_BYTES: usize = 3_000;
const SCALES: [usize; 6] = [100, 70, 45, 28, 16, 8];
const NAMES_AFTER_CUT: usize = 12;

pub(super) fn mm(iu: f64) -> String {
    let text = format!("{:.3}", iu / super::BOARD_IU_PER_MM);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".into() } else { text.into() }
}

pub(super) struct Section {
    key: &'static str,
    rows: Vec<(String, String)>,
    most: usize,
}

#[derive(Default)]
pub(super) struct Report {
    head: Vec<(&'static str, Value)>,
    sections: Vec<Section>,
    tail: Vec<(&'static str, Value)>,
}

impl Report {
    pub(super) fn head(&mut self, key: &'static str, value: impl Into<Value>) {
        self.head.push((key, value.into()));
    }

    pub(super) fn tail(&mut self, key: &'static str, value: impl Into<Value>) {
        self.tail.push((key, value.into()));
    }

    pub(super) fn rows(&mut self, key: &'static str, most: usize, rows: Vec<(String, String)>) {
        if !rows.is_empty() {
            self.sections.push(Section { key, rows, most });
        }
    }

    pub(super) fn lines(&mut self, key: &'static str, most: usize, lines: Vec<String>) {
        self.rows(key, most, lines.into_iter().map(|line| (String::new(), line)).collect());
    }

    pub(super) fn is_empty(&self) -> bool {
        self.sections.is_empty()
    }

    pub(super) fn finish(self) -> Value {
        let mut built = self.build(SCALES[0]);
        for scale in &SCALES[1..] {
            if built.to_string().len() <= REPLY_BYTES {
                break;
            }
            built = self.build(*scale);
        }
        built
    }

    fn build(&self, scale: usize) -> Value {
        let mut out = Map::new();
        let mut cut = false;
        for (key, value) in &self.head {
            out.insert((*key).into(), value.clone());
        }
        for section in &self.sections {
            let most = (section.most * scale / 100).max(2);
            let mut lines: Vec<Value> = section.rows.iter().take(most).map(|(_, line)| Value::from(line.as_str())).collect();
            if section.rows.len() > most {
                cut = true;
                let rest = &section.rows[most..];
                let mut names: Vec<&str> = rest.iter().map(|(name, _)| name.as_str()).filter(|name| !name.is_empty()).collect();
                let unnamed = names.len().saturating_sub(NAMES_AFTER_CUT);
                names.truncate(NAMES_AFTER_CUT);
                let mut line = format!("and {} more", rest.len());
                if !names.is_empty() {
                    line = format!("{line}: {}{}", names.join(" "), if unnamed > 0 { " \u{2026}" } else { "" });
                }
                lines.push(line.into());
            }
            out.insert(section.key.into(), Value::Array(lines));
        }
        for (key, value) in &self.tail {
            out.insert((*key).into(), value.clone());
        }
        if cut {
            out.insert("cut".into(), "kelvin.diff(a, b, {detail: true}) lists every change".into());
        }
        Value::Object(out)
    }
}
