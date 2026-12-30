// Port of KiCad 10.0.8 pcbnew/tools/pcb_control.cpp (PCB_CONTROL::AppendBoardFromFile: choose a board file, add its items to the board, select them and carry them with the cursor).

use std::path::Path;

use kelvin_engine::core::Call;
use rune::{FileDialogOptions, Tx};
use serde_json::json;

use super::{State, View};
use crate::shell::feedback::Kind;

impl State {
    pub(super) fn request_append_board(&mut self) {
        if self.refused_view_only("Not done") {
            return;
        }
        if self.ui.view == View::Board {
            self.append_board_requested = true;
        }
    }

    pub fn take_append_board(&mut self, tx: &mut Tx) -> bool {
        if !std::mem::take(&mut self.append_board_requested) {
            return false;
        }
        let directory = self.engine.as_ref().and_then(|engine| engine.project.as_ref()).and_then(|project| project.path.parent().map(Path::to_path_buf));
        let options = FileDialogOptions { title: "Append Board".into(), directory, ..FileDialogOptions::default() }.filter("KiCad board files", &["kicad_pcb"]);
        tx.open_file(options, |s: &mut State, result: rune::FileDialogResult, _: &mut Tx| {
            if let Ok(Some(path)) = result {
                s.append_board_file(&path);
            }
        });
        true
    }

    pub fn append_board_file(&mut self, path: &Path) {
        let call = Call { command: "board.append_board".into(), args: json!({ "file": path.to_string_lossy() }) };
        if let Err(error) = self.engine_apply(call) {
            self.say(Kind::Refusal { near: None }, "Not done", error);
            return;
        }
        let added: std::collections::HashSet<_> = std::mem::take(&mut self.last_added).into_iter().collect();
        if added.is_empty() {
            self.say(Kind::Refusal { near: None }, "Append Board", "The file has no items.");
            return;
        }
        self.set_selection(added);
        self.start_move_at_origin();
    }
}
