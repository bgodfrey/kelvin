// Port of KiCad 10.0.8 common/dialogs/panel_printer_list.cpp.

pub const DEFAULT_PRINTER_LABEL: &str = "Default printer";

#[cfg(windows)]
pub fn get_printer_list() -> (Vec<String>, String) {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Graphics::Printing::{EnumPrintersW, GetDefaultPrinterW, PRINTER_ENUM_LOCAL, PRINTER_INFO_5W};

    fn text(pointer: *const u16) -> String {
        let mut length = 0;
        while unsafe { *pointer.add(length) } != 0 {
            length += 1;
        }
        String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(pointer, length) })
    }

    let mut default_buffer = [0u16; 256];
    let mut default_size = 255u32;
    let default_printer = if unsafe { GetDefaultPrinterW(default_buffer.as_mut_ptr(), &mut default_size) } != 0 {
        text(default_buffer.as_ptr())
    } else {
        String::new()
    };

    let (mut size, mut count) = (0u32, 0u32);
    unsafe { EnumPrintersW(PRINTER_ENUM_LOCAL, null(), 5, null_mut(), 0, &mut size, &mut count) };
    if size == 0 {
        return (Vec::new(), default_printer);
    }
    let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
    count = 0;
    if unsafe { EnumPrintersW(PRINTER_ENUM_LOCAL, null(), 5, buffer.as_mut_ptr().cast(), size, &mut size, &mut count) } == 0 {
        return (Vec::new(), default_printer);
    }
    let infos = buffer.as_ptr().cast::<PRINTER_INFO_5W>();
    let printers = (0..count as usize).map(|index| text(unsafe { (*infos.add(index)).pPrinterName })).collect();
    (printers, default_printer)
}

#[cfg(not(windows))]
pub fn get_printer_list() -> (Vec<String>, String) {
    (Vec::new(), String::new())
}

pub struct PanelPrinterList {
    pub printer_list: Vec<String>,
    pub default_printer_name: String,
    pub choice_printer: Option<usize>,
    pub printer_state: String,
    pub selected_printer_name: String,
}

impl PanelPrinterList {
    pub fn new(printer_list: Vec<String>, default_printer_name: String, remembered_printer_name: &str) -> PanelPrinterList {
        let mut panel = PanelPrinterList { printer_list, default_printer_name, choice_printer: None, printer_state: String::new(), selected_printer_name: remembered_printer_name.to_owned() };
        if panel.printer_list.is_empty() {
            return panel;
        }
        if !panel.selected_printer_name.is_empty() {
            panel.choice_printer = panel.printer_list.iter().position(|name| *name == panel.selected_printer_name);
        }
        if panel.choice_printer.is_none() {
            if let Some(index) = panel.printer_list.iter().position(|name| *name == panel.default_printer_name) {
                panel.choice_printer = Some(index);
                panel.selected_printer_name = panel.default_printer_name.clone();
            }
        }
        if panel.selected_printer_name == panel.default_printer_name {
            panel.printer_state = DEFAULT_PRINTER_LABEL.to_owned();
        }
        panel
    }

    pub fn from_system(remembered_printer_name: &str) -> PanelPrinterList {
        let (printer_list, default_printer_name) = get_printer_list();
        PanelPrinterList::new(printer_list, default_printer_name, remembered_printer_name)
    }

    pub fn as_printers_available(&self) -> bool {
        !self.printer_list.is_empty()
    }

    pub fn on_printer_choice(&mut self, select: usize) {
        self.printer_state = if self.printer_list[select] == self.default_printer_name { DEFAULT_PRINTER_LABEL.to_owned() } else { String::new() };
        self.choice_printer = Some(select);
        self.selected_printer_name = self.printer_list[select].clone();
    }

    pub fn get_selected_printer_name(&mut self) -> String {
        if self.as_printers_available() {
            self.selected_printer_name = self.choice_printer.map(|select| self.printer_list[select].clone()).unwrap_or_default();
        } else {
            self.selected_printer_name.clear();
        }
        self.selected_printer_name.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::PanelPrinterList;

    fn printers() -> Vec<String> {
        vec!["Office laser".to_owned(), "Microsoft Print to PDF".to_owned(), "Label printer".to_owned()]
    }

    #[test]
    fn printer_list_selection_cases() {
        let cases: [(&str, fn()); 5] = [
            ("without_a_remembered_name_the_default_printer_is_chosen_and_labelled", || {
                let panel = PanelPrinterList::new(printers(), "Microsoft Print to PDF".to_owned(), "");
                assert_eq!(panel.choice_printer, Some(1));
                assert_eq!(panel.printer_state, "Default printer");
                assert_eq!(panel.selected_printer_name, "Microsoft Print to PDF");
            }),
            ("a_remembered_printer_wins_over_the_default_and_has_no_label", || {
                let panel = PanelPrinterList::new(printers(), "Microsoft Print to PDF".to_owned(), "Label printer");
                assert_eq!(panel.choice_printer, Some(2));
                assert_eq!(panel.printer_state, "");
            }),
            ("a_remembered_printer_that_is_gone_falls_back_to_the_default", || {
                let panel = PanelPrinterList::new(printers(), "Office laser".to_owned(), "Removed printer");
                assert_eq!(panel.choice_printer, Some(0));
                assert_eq!(panel.selected_printer_name, "Office laser");
                assert_eq!(panel.printer_state, "Default printer");
            }),
            ("choosing_a_printer_updates_the_label_and_the_selected_name", || {
                let mut panel = PanelPrinterList::new(printers(), "Office laser".to_owned(), "");
                panel.on_printer_choice(2);
                assert_eq!(panel.printer_state, "");
                assert_eq!(panel.get_selected_printer_name(), "Label printer");
                panel.on_printer_choice(0);
                assert_eq!(panel.printer_state, "Default printer");
            }),
            ("without_printers_nothing_is_available_and_the_selected_name_is_empty", || {
                let mut panel = PanelPrinterList::new(Vec::new(), String::new(), "Office laser");
                assert!(!panel.as_printers_available());
                assert_eq!(panel.printer_state, "");
                assert_eq!(panel.get_selected_printer_name(), "");
            }),
        ];
        crate::test_ref::run_cases(&cases);
    }

}
