// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) eeschema/sim/simulator_frame.cpp: the simulator as a frame of its host.

use rune::{El, col, el, text};
use serde_json::{Value, json};

use super::view::{content, header_actions};
use super::{Simulator, TITLE};
use crate::shell::dialog_shell::{self, Footer};
use crate::shell::feedback::Kind;
use crate::shell::{State, View, parts};
use crate::theme::{space, text as ty};

impl Simulator {
    pub fn docked(&self) -> bool {
        !self.expanded && !crate::embed::on()
    }
}

impl State {
    pub fn simulator_framed(&self) -> bool {
        crate::embed::on() && self.ui.view == View::Schematic && self.simulator.as_ref().is_some_and(|simulator| simulator.expanded)
    }

    pub fn simulator_show_frame(&mut self) {
        if self.simulator.is_none() {
            self.open_simulator();
            self.simulator_open_first_workbook();
        }
        self.set_view(View::Schematic);
        if let Some(simulator) = self.simulator.as_mut() {
            simulator.expanded = true;
        }
    }

    pub fn simulator_leave_frame(&mut self) {
        if let Some(simulator) = self.simulator.as_mut() {
            simulator.expanded = false;
        }
    }

    pub(super) fn simulator_open_first_workbook(&mut self) {
        let named = self.engine.as_ref().and_then(|engine| {
            let project = kelvin_engine::sim::simulator::queries::simulation_input(engine).ok()?.project?;
            let name = project.get("schematic.ngspice.workbook_filename")?.as_str().filter(|name| !name.is_empty())?.to_owned();
            Some(self.workbook_file()?.with_file_name(std::path::Path::new(&name).file_name()?))
        });
        if let Some(file) = named.filter(|file| file.is_file()) {
            self.simulator.as_mut().expect("the simulator was opened").workbook = Some(file);
        }
        let file = self.workbook_file().filter(|file| file.is_file());
        let from = file.as_ref().map_or_else(|| json!({}), |file| json!({ "file": file.to_string_lossy() }));
        if let (Err(error), Some(_)) = (self.simulator_load_workbook(&from), file) {
            self.say(Kind::Refusal { near: None }, TITLE, error);
        }
        self.simulator_settled_workbook();
    }

    fn workbook_state(&self) -> Option<Value> {
        let simulator = self.simulator.as_ref()?;
        let mut state = self.workbook_content(&simulator.cursor_formats)?;
        for tab in state["tabs"].as_array_mut().into_iter().flatten() {
            tab["colors"] = Value::Null;
        }
        Some(state)
    }

    pub(super) fn simulator_settled_workbook(&mut self) {
        let state = self.workbook_state();
        if let Some(simulator) = self.simulator.as_mut() {
            simulator.saved = state;
        }
    }

    pub fn simulator_modified(&self) -> bool {
        self.simulator.as_ref().is_some_and(|simulator| simulator.saved.is_some() && simulator.saved != self.workbook_state())
    }

    pub fn simulator_title(&self) -> String {
        let file = self.workbook_file().unwrap_or_default();
        let (star, unsaved) = (if self.simulator_modified() { "*" } else { "" }, if file.is_file() { "" } else { " [Unsaved]" });
        format!("{star}{}{unsaved} \u{2014} SPICE Simulator", file.file_stem().unwrap_or_default().to_string_lossy())
    }
}

pub(super) fn frame(s: &State, window: [f32; 2], footer: Footer) -> El {
    let c = &s.theme.c;
    let body_h = (window[1] - space::HEADER_H - space::DIALOG_FOOTER_H).max(0.0);
    let mut layer = Vec::new();
    let footer = dialog_shell::foot(s, footer, window[0], &mut layer);
    let page = col().key("simulator").w_full().h_full().fill(c.raised).role("region").label(TITLE)
        .on_key(super::keys::keys).focusable(true)
        .child(parts::header_bar(c, text(TITLE).font(ty::BODY_STRONG).color(c.ink), header_actions(s, true)))
        .child(col().w_full().h(body_h).min_h(0.0).child(content(s, window[0], body_h)))
        .child(footer);
    el().key("simulator-frame").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .modal_tx(false, |s: &mut State, _| {
            if s.simulator.as_ref().is_some_and(|simulator| simulator.analysis.is_some()) {
                s.simulator_analysis_cancel();
            }
        })
        .child(page)
        .children(layer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_workbook_beside_the_sheet_is_loaded_so_that_saving_keeps_its_analyses() {
        let folder = std::env::temp_dir().join(format!("kelvin-host-workbook-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.kicad_pro"), "{}").unwrap();
        std::fs::write(folder.join("a.kicad_sch"), "(kicad_sch (version 20250114) (generator \"eeschema\") (uuid \"6f1f0b52-0a52-4c0e-9c5e-0d6f7a1b2c3d\") (paper \"A4\") (lib_symbols) (text \".tran 1u 10m\" (exclude_from_sim no) (at 50 50 0) (uuid \"6f1f0b52-0a52-4c0e-9c5e-0d6f7a1b2c3e\")) (sheet_instances (path \"/\" (page \"1\"))))").unwrap();
        let open = || {
            let mut s = State::blank();
            s.install(crate::shell::open::open(&folder.join("a.kicad_pro"), s.look(), None).unwrap());
            s.open_simulator();
            s.simulator_open_first_workbook();
            s
        };
        let mut s = open();
        assert_eq!(super::super::sim(&mut s).command.text, ".tran 1u 10m");
        assert_eq!((s.simulator_modified(), s.simulator_title()), (false, "a [Unsaved] \u{2014} SPICE Simulator".to_owned()));
        super::super::sim(&mut s).command = rune::TextEdit::new(".ac dec 10 1 1Meg");
        assert_eq!((s.simulator_modified(), s.simulator_title()), (true, "*a [Unsaved] \u{2014} SPICE Simulator".to_owned()));
        s.simulator_save_workbook();
        assert_eq!((s.simulator_modified(), s.simulator_title()), (false, "a \u{2014} SPICE Simulator".to_owned()));
        let mut s = open();
        assert_eq!(super::super::sim(&mut s).command.text, ".ac dec 10 1 1Meg");
        assert!(!s.simulator_modified());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
