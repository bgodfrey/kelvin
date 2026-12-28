use kelvin_engine::core::Call;
use serde_json::json;

use super::{State, View, tools};

pub(super) mod part_zip;
use crate::shell::feedback::Kind;

impl State {
    pub fn open_sheet_import(&mut self) {
        match self.ui.view {
            View::Schematic => crate::dialogs::open(self, &crate::dialogs::sch::IMPORT_GRAPHICS),
            View::Symbol if self.symbol_editor.open.is_some() => crate::dialogs::open(self, &crate::dialogs::sch::LIB_IMPORT_GRAPHICS),
            _ => {}
        }
    }

    pub fn dropped_files(&mut self, files: &[std::path::PathBuf]) {
        if self.tour_closed() {
            return;
        }
        for file in files {
            self.dropped_file(file);
        }
    }

    pub fn dropped_file(&mut self, file: &std::path::Path) {
        if file.is_dir()
            && let super::os_open::OsOpen::Open(project) = super::os_open::classify(file) {
            crate::project_manager::open(self, &project, false);
            return;
        }
        if file.is_dir() && super::old_files::offer_folder(self, file) {
            return;
        }
        let Some(extension) = file.extension().and_then(|extension| extension.to_str()) else {
            if file.is_dir() {
                super::os_open::toast_no_project(self, file);
            } else {
                self.toast_cannot_use(file);
            }
            return;
        };
        if super::os_open::is_altium(file) {
            return crate::project_manager::open(self, file, false);
        }
        if extension.eq_ignore_ascii_case("zip") {
            return part_zip::dropped(self, file);
        }
        match (self.ui.view, extension) {
            _ if crate::multiboard::is_document(file) => self.multi_board_open_file(file),
            (_, "kicad_pro") => crate::project_manager::open(self, file, false),
            (_, "kicad_pcb" | "kicad_sch") if self.engine.is_none() => crate::project_manager::open(self, file, false),
            (View::Board, "kicad_pcb") => self.ask_open_or_append_board(file),
            (View::Board | View::Footprint | View::Schematic | View::Symbol, "dxf" | "svg") => self.drop_graphics_file(file),
            (View::Footprint, "pretty") => {
                self.dropped_footprint_library(file);
            }
            (View::Schematic, "kicad_sch") => tools::drop_sheet_file(self, file),
            (View::Schematic, "png" | "jpg" | "jpeg") => tools::drop_image_file(self, file),
            (View::Footprint, "kicad_mod") => self.drop_form_file("footprint.import", "file", file),
            (View::Symbol, "kicad_sym") => self.drop_form_file("symbol_library.add", "path", file),
            _ => self.toast_cannot_use(file),
        }
    }

    fn ask_open_or_append_board(&mut self, file: &std::path::Path) {
        let path = file.to_path_buf();
        let name = file.file_name().map_or_else(|| file.display().to_string(), |name| name.to_string_lossy().into_owned());
        super::confirm::show(self, super::confirm::Dialog::new("Open board file", &format!("Open {name} or add it to this board?"), move |s, answer| {
            match answer.reply {
                super::confirm::Reply::Ok => crate::project_manager::open(s, &path, false),
                super::confirm::Reply::Yes => s.append_board_file(&path),
                _ => {}
            }
        }).icon(super::confirm::Icon::Question).buttons(&[(super::confirm::Reply::Ok, "Open"), (super::confirm::Reply::Yes, "Append"), (super::confirm::Reply::Cancel, "Cancel")], Some(super::confirm::Reply::Ok)));
    }

    fn toast_cannot_use(&mut self, file: &std::path::Path) {
        let name = file.file_name().map_or_else(|| file.to_string_lossy().into_owned(), |name| name.to_string_lossy().into_owned());
        self.say(Kind::Refusal { near: None }, "Kelvin cannot use this file here.", format!("{name} is not a file that this view can import. Open a project with Open Project."));
    }

    fn drop_form_file(&mut self, form_name: &str, field: &str, file: &std::path::Path) {
        super::palette::open_form(self, form_name);
        self.ui.palette_open = true;
        if let Some(form) = self.palette.form.as_mut() {
            form.fill(field, &file.to_string_lossy());
            super::palette::form::check(self);
        }
    }

    fn drop_graphics_file(&mut self, file: &std::path::Path) {
        match self.ui.view {
            View::Board | View::Footprint => self.run(crate::shell::keymap::Action::ImportGraphics),
            _ => self.run(crate::shell::keymap::Action::ImportSheetGraphics),
        }
        if let Some(form) = self.palette.form.as_mut() {
            form.fill("file", &file.to_string_lossy());
            super::palette::form::check(self);
        }
    }

    pub fn import_sheet_graphics(&mut self, call: Call) {
        let mut args = call.args;
        if args.get("origin").is_none()
            && let Some(at) = tools::pointer_snapped(self)
        {
            args["at"] = json!([i64::from(at.x) * 100, i64::from(at.y) * 100]);
        }
        if call.command == "lib_graphics.import" {
            args["unit"] = json!(self.symbol_editor.unit);
            if args.get("at").is_some() && args.get("origin").is_none() {
                self.symbol_placed(Call { command: call.command, args });
            } else {
                self.symbol_call(&call.command, args);
            }
            return;
        }
        if call.command == "graphics.import" && args.get("origin").is_none() {
            if let Some(map) = args.as_object_mut() {
                map.remove("at");
            }
            let at = tools::pointer_snapped(self).unwrap_or(kelvin_engine::geom::V2::ZERO);
            tools::stage_sheet_import(self, Call { command: call.command, args }, at);
            return;
        }
        self.finish_sheet_import(Call { command: call.command, args });
    }

    pub fn finish_sheet_import(&mut self, call: Call) {
        match self.engine_apply(call) {
            Ok(Some((description, _))) => {
                let count = self.last_added.len();
                self.say(Kind::HiddenEdit { undo: true }, description, format!("{count} item{} imported.", if count == 1 { "" } else { "s" }));
            }
            Ok(None) => {}
            Err(error) => self.say(Kind::Refusal { near: None }, "Not done", error),
        }
        let added = std::mem::take(&mut self.last_added).into_iter().collect();
        self.set_selection(added);
    }
}

const SCENE_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="30mm" height="18mm" viewBox="0 0 30 18">
  <rect x="0.5" y="0.5" width="29" height="17" fill="none" stroke="#000000" stroke-width="0.3"/>
  <path d="M16 15 C 18 3, 24 3, 27 15" fill="none" stroke="#2c3e50" stroke-width="0.4"/>
  <circle cx="22" cy="12" r="2" fill="none" stroke="#2c3e50" stroke-width="0.3"/>
</svg>
"##;

fn scene_file(name: &str, svg: &str) -> Option<std::path::PathBuf> {
    let dir = std::env::temp_dir().join("kelvin-scene-import");
    std::fs::create_dir_all(&dir).ok()?;
    let file = dir.join(name);
    std::fs::write(&file, svg).ok()?;
    Some(file)
}

pub fn scene(s: &mut State, state: &str) {
    s.set_view(View::Schematic);
    let Some(file) = scene_file("logo.svg", SCENE_SVG) else {
        eprintln!("kelvin: scene set-up sheet-import-graphics-{state}: cannot write the scene SVG");
        return;
    };
    let file = file.to_string_lossy().into_owned();
    s.run(crate::shell::keymap::Action::ImportSheetGraphics);
    s.fill_form(|form| {
        form.fill("file", &file);
        if state != "follow" {
            form.choose("placement", "position");
            form.fill("x", "50");
            form.fill("y", "40");
        }
    });
    if state == "follow" {
        super::palette::form::apply(s);
        tools::sheet_cursor(s, kelvin_engine::geom::V2::new(1_200_000, 700_000));
        s.probe_to(kelvin_engine::geom::V2::new(1_000_000, 500_000), kelvin_engine::geom::V2::new(1_450_000, 950_000), false);
    }
    if state == "placed" {
        super::palette::form::apply(s);
        s.zoom_to_selection(false);
    }
}

const SCENE_SYMBOL_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="6mm" height="4mm" viewBox="0 0 6 4">
  <rect x="0.3" y="0.3" width="5.4" height="3.4" fill="none" stroke="#000000" stroke-width="0.2"/>
  <circle cx="3" cy="2" r="0.8" fill="none" stroke="#000000" stroke-width="0.2"/>
</svg>
"##;

pub fn symbol_scene(s: &mut State, follow: bool) {
    crate::shell::scene_table::open_symbol(s, "Device:R");
    let Some(file) = scene_file("symbol-mark.svg", SCENE_SYMBOL_SVG) else {
        eprintln!("kelvin: scene set-up symbol-import-graphics: cannot write the scene SVG");
        return;
    };
    let file = file.to_string_lossy().into_owned();
    s.ui.pointer = Some([760.0, 360.0]);
    s.run(crate::shell::keymap::Action::ImportSheetGraphics);
    s.fill_form(|form| {
        form.fill("file", &file);
    });
    if follow {
        super::palette::form::apply(s);
        tools::moved_edit(s, [820.0, 420.0]);
    }
}

pub fn is_sheet_import(command: &str) -> bool {
    matches!(command, "graphics.import" | "lib_graphics.import")
}

#[cfg(test)]
mod tests {
    

    #[test]
    fn a_dropped_board_on_an_open_board_asks_before_merging() {
        let (directory, mut s) = crate::shell::plot_board_tests::board_copy("w1c-drop-board");
        let board = s.engine.as_ref().unwrap().design().board.as_ref().map(|(file, _)| file.clone());
        assert!(board.is_some(), "the copied project has a board open");
        let other = directory.join("other.kicad_pcb");
        s.dropped_files(&[other]);
        assert!(s.confirm.is_open(), "dropping a board on an open board asks first");
        assert_eq!(s.engine.as_ref().unwrap().design().board.as_ref().map(|(file, _)| file.clone()), board, "nothing merges before the answer");
        super::super::confirm::answer(&mut s, super::super::confirm::Reply::Cancel);
        assert!(!s.confirm.is_open());
        assert_eq!(s.engine.as_ref().unwrap().design().board.as_ref().map(|(file, _)| file.clone()), board, "cancel leaves the board unchanged");
        let _ = std::fs::remove_dir_all(directory);
    }
}
