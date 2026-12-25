// Port of KiCad 10.0.8 pcb_calculator/calculator_panels/panel_regulator.cpp (list and data file handling) and pcb_calculator/dialogs/dialog_regulator_form.cpp.

use std::fs;
use std::path::Path;

use kelvin_engine::calc::regulator::RegulatorType;
use kelvin_engine::calc::regulator_data::{self, RegulatorData, RegulatorList};
use kelvin_engine::pcb::export::{BUILD_VERSION, DateTime};
use kelvin_engine::pcb::units::format_g;
use rune::TextEdit;

use super::format::double_from_string;

pub const DATA_FILE_EXTENSION: &str = "pcbcalc";
pub const REMOVE_AT: usize = 100;
pub const SELECT: usize = 200;
const NO_FILE: &str = "No data file is chosen to save the changes in.";
const ALREADY_LISTED: &str = "This regulator is already in list. Aborted";

pub struct RegulatorForm {
    pub editing: bool,
    pub name: TextEdit,
    pub vref: [TextEdit; 3],
    pub iadj: [TextEdit; 2],
    pub kind: usize,
    pub invalid: bool,
}

impl RegulatorForm {
    pub fn new() -> RegulatorForm {
        RegulatorForm { editing: false, name: TextEdit::new(""), vref: [TextEdit::new(""), TextEdit::new(""), TextEdit::new("")], iadj: [TextEdit::new(""), TextEdit::new("")], kind: 0, invalid: false }
    }

    pub fn from_data(item: &RegulatorData) -> RegulatorForm {
        let shown = |value: f64| TextEdit::new(format_g(value, 3));
        RegulatorForm {
            editing: true,
            name: TextEdit::new(&item.name),
            vref: [shown(item.vref_min), shown(item.vref_typ), shown(item.vref_max)],
            iadj: [shown(item.iadj_typ), shown(item.iadj_max)],
            kind: usize::from(item.regulator_type == RegulatorType::ThreeTerminal),
            invalid: false,
        }
    }

    fn three_terminal(&self) -> bool {
        self.kind == 1
    }

    pub fn is_valid(&self) -> bool {
        let mut success = !self.name.text.is_empty();
        for value in &self.vref {
            if value.text.is_empty() || double_from_string(&value.text).abs() < 0.1 {
                success = false;
            }
        }
        if self.three_terminal() {
            for value in &self.iadj {
                match value.text.trim_start().parse::<i64>() {
                    Ok(iadj) if iadj.abs() >= 1 => {}
                    _ => success = false,
                }
            }
        }
        success
    }

    pub fn build(&self) -> RegulatorData {
        let three_terminal = self.three_terminal();
        RegulatorData {
            name: self.name.text.clone(),
            regulator_type: if three_terminal { RegulatorType::ThreeTerminal } else { RegulatorType::FourTerminal },
            vref_min: double_from_string(&self.vref[0].text),
            vref_typ: double_from_string(&self.vref[1].text),
            vref_max: double_from_string(&self.vref[2].text),
            iadj_typ: if three_terminal { double_from_string(&self.iadj[0].text) } else { 0.0 },
            iadj_max: if three_terminal { double_from_string(&self.iadj[1].text) } else { 0.0 },
        }
    }
}

pub enum Dialog {
    Regulator(Box<RegulatorForm>),
    Remove,
    Replace,
}

pub struct Book {
    pub list: RegulatorList,
    pub selected: String,
    pub file: TextEdit,
    pub changed: bool,
    pub dialog: Option<Dialog>,
    pub message: String,
}

impl Default for Book {
    fn default() -> Book {
        Book { list: RegulatorList::default(), selected: String::new(), file: TextEdit::new(""), changed: false, dialog: None, message: String::new() }
    }
}

impl Book {
    pub fn data_filename(&self) -> String {
        with_extension(&self.file.text)
    }

    pub fn set_data_filename(&mut self, name: &str) {
        self.file.replace_text(with_extension(name));
    }

    pub fn selected_index(&self) -> Option<usize> {
        if self.selected.is_empty() {
            return None;
        }
        self.list.list.iter().position(|regulator| regulator.name == self.selected)
    }

    pub fn read_data_file(&mut self) -> bool {
        let text = match fs::read_to_string(self.data_filename()) {
            Ok(text) => text,
            Err(error) => {
                self.message = format!("The data file '{}' could not be read: {error}. Fix the file or choose another data file.", self.data_filename());
                return false;
            }
        };
        self.list.list.clear();
        match regulator_data::parse(&text) {
            Ok(list) => {
                self.list = list;
                true
            }
            Err(error) => {
                self.message = format!("The regulator data file could not be read: {error}. Fix the file or choose another data file.");
                false
            }
        }
    }

    pub fn write_data_file(&mut self) -> bool {
        let tool = format!("kelvin {BUILD_VERSION}");
        let text = regulator_data::format(&self.list, &DateTime::now().iso8601(), &tool);
        if let Err(error) = kelvin_engine::atomic_file::write(self.data_filename().as_ref(), text.as_bytes()) {
            self.message = format!("The data file '{}' could not be written: {error}. Choose another file.", self.data_filename());
            return false;
        }
        self.changed = false;
        true
    }

    fn list_changed(&mut self) {
        self.changed = true;
        if self.data_filename().is_empty() {
            self.message = NO_FILE.to_owned();
        } else {
            self.write_data_file();
        }
    }

    pub fn add(&mut self, item: RegulatorData) {
        if self.list.get_reg(&item.name).is_some() {
            self.message = ALREADY_LISTED.to_owned();
            return;
        }
        self.selected = item.name.clone();
        self.list.add(item);
        self.list_changed();
    }

    pub fn replace(&mut self, item: RegulatorData) {
        self.list.replace(item);
        self.list_changed();
    }

    pub fn remove(&mut self, name: &str) {
        self.list.remove(name);
        if self.selected == name {
            self.selected.clear();
        }
        self.list_changed();
    }

    pub fn open_data_file(&mut self) {
        let name = self.file.text.clone();
        if name.is_empty() {
            return;
        }
        self.set_data_filename(&name);
        if Path::new(&self.data_filename()).is_file() && !self.list.list.is_empty() {
            self.dialog = Some(Dialog::Replace);
            return;
        }
        self.load_data_file();
    }

    pub fn load_data_file(&mut self) {
        self.message.clear();
        if self.read_data_file() {
            self.changed = false;
        } else if self.message.is_empty() {
            self.message = format!("The data file '{}' could not be read. Fix the file or choose another data file.", self.data_filename());
            if self.changed {
                self.list_changed();
            }
        }
    }
}

fn with_extension(name: &str) -> String {
    if name.is_empty() {
        return String::new();
    }
    Path::new(name).with_extension(DATA_FILE_EXTENSION).to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(name: &str, vref: [&str; 3], iadj: [&str; 2], kind: usize) -> RegulatorForm {
        let mut form = RegulatorForm::new();
        form.name.replace_text(name);
        for (edit, text) in form.vref.iter_mut().zip(vref) {
            edit.replace_text(text);
        }
        for (edit, text) in form.iadj.iter_mut().zip(iadj) {
            edit.replace_text(text);
        }
        form.kind = kind;
        form
    }

    #[test]
    fn a_list_written_to_the_data_file_reads_back_and_rewrites_byte_identical() {
        let dir = crate::test_ref::scratch("regulator-book");
        let mut book = Book::default();
        book.set_data_filename(&dir.join("regs.txt").to_string_lossy());
        assert!(book.data_filename().ends_with("regs.pcbcalc"));
        book.add(form("TLV1117", ["1.2", "1.25", "1.3"], ["", ""], 0).build());
        book.add(form("LM317", ["1.2", "1.25", "1.3"], ["50", "100"], 1).build());
        assert_eq!(book.list.get_reg_list(), ["LM317", "TLV1117"]);
        assert!(!book.changed);
        let first = fs::read(book.data_filename()).unwrap();
        let mut again = Book::default();
        again.set_data_filename(&book.data_filename());
        assert!(again.read_data_file());
        assert_eq!(again.list, book.list);
        let text = String::from_utf8(first.clone()).unwrap();
        let date = text.split("(date \"").nth(1).and_then(|rest| rest.split('"').next()).unwrap();
        let rewritten = regulator_data::format(&again.list, date, &format!("kelvin {BUILD_VERSION}"));
        assert_eq!(rewritten.as_bytes(), first.as_slice());
        book.add(form("lm317", ["1.2", "1.25", "1.3"], ["50", "100"], 1).build());
        assert_eq!(book.message, ALREADY_LISTED);
        kelvin_engine::fs_retry::remove_dir_all(&dir).unwrap();
    }
}
