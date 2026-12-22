use super::{BOARD, Opening, STARTED, State, View, tools};
use kelvin_engine::core::Call;
use serde_json::json;

pub(crate) fn auxiliary_mode(arguments: &[String], paths: &[std::path::PathBuf], scripted: bool, headless: bool) -> bool {
    scripted || headless || crate::embed::on() || arguments.iter().any(|argument| matches!(argument.as_str(), "--new-drawing-sheet" | "--calculator")) || super::gerbview::is_gerber_set(paths) || paths.iter().any(|path| path.extension().is_some_and(|extension| extension == "kicad_wks"))
}

pub(crate) struct Probe {
    run: String,
    encoded_ms: Option<f64>,
}

fn elapsed() -> f64 {
    STARTED.get().expect("main sets the launch clock before creating the shell").elapsed().as_secs_f64() * 1000.0
}

fn ready(s: &State) -> bool {
    matches!(&s.opening, Opening::Ready)
        && s.ui.view == View::Board
        && s.board_drawn()
        && s.canvases[BOARD].drawn_whole
        && s.canvases[BOARD].timing.clipped.is_none()
        && s.cover_picture.is_none()
        && s.rebuilding.is_none()
        && s.board_waiting.is_none()
}

impl Probe {
    pub(crate) fn start() -> Option<Self> {
        let run = std::env::var("KELVIN_BENCH_LAUNCH").ok()?;
        let has = |flag: &str| std::env::args().any(|arg| arg == flag);
        (rune::is_headless() && has("--snap") && has("--first-pixels") && !has("--scene") && std::env::var("KELVIN_OFFLINE").as_deref() == Ok("1"))
            .then_some(Self { run, encoded_ms: None })
    }

    pub(crate) fn frame(&mut self, s: &State) {
        if ready(s) {
            self.encoded_ms = Some(elapsed());
        }
    }

    pub(crate) fn finish(self, s: &mut State) {
        match self.measure(s) {
            Ok(record) => println!("kelvin-launch {record}"),
            Err(reason) => eprintln!("kelvin: launch probe failed at {reason}"),
        }
    }

    fn measure(self, s: &mut State) -> Result<serde_json::Value, &'static str> {
        let useful_ms = elapsed();
        let encoded_ms = self.encoded_ms.ok_or("first complete board frame")?;
        if !ready(s) || s.connecting.is_some() || tools::any_active(s) {
            return Err("second frame readiness");
        }
        let engine = s.engine.as_ref().ok_or("open design")?;
        let (path, board) = engine.design().board.as_ref().ok_or("board file")?;
        if !s.pcb.as_ref().ok_or("board scene")?.holds_board(board) || !engine.modified().is_empty() || !engine.load_errors().is_empty() {
            return Err("unmodified board");
        }
        let project = engine.project.as_ref().ok_or("project")?.path.canonicalize().map_err(|_| "canonical file path")?;
        let path = path.canonicalize().map_err(|_| "canonical file path")?;
        let (index, fp) = board.footprints.iter().enumerate()
            .find(|(_, fp)| !fp.locked && !fp.pads.is_empty()).ok_or("editable footprint")?;
        let id = fp.uuid;
        let orient = fp.orient;
        let pad = &fp.pads[0];
        let picked = tools::board::point(s, pad.pos, 1000.0, tools::Modifiers::default());
        let target = |hit: &tools::select::Candidate| hit.id == id || hit.id == pad.uuid;
        let pick = if picked.kept.iter().any(target) {
            "primary"
        } else if picked.more.iter().any(target) {
            "alternate"
        } else {
            return Err("footprint or pad absent from pick candidates");
        };
        let pick_ms = elapsed();
        let engine = s.engine.as_mut().ok_or("editable design")?;
        let revision = engine.revision();
        let rotate = Call { command: "board_item.rotate".into(), args: json!({"ids": [id.to_string()], "angle": 90}) };
        let (_, rotated) = engine.preview_batch_with(&[rotate], |design, _| {
            design.pcb().footprints.get(index).is_some_and(|fp| fp.uuid == id && fp.orient != orient)
        }).map_err(|_| "rotation preview")?;
        let restored = engine.design().pcb().footprints.get(index).ok_or("restored footprint")?;
        if !rotated || restored.uuid != id || restored.orient != orient || engine.revision() != revision || !engine.modified().is_empty() {
            return Err("preview rollback");
        }
        Ok(json!({
            "run": self.run, "project": project.to_str().ok_or("project name")?, "board": path.to_str().ok_or("board name")?, "footprint": id.to_string(), "pick": pick,
            "frame_encoded_ms": encoded_ms, "useful_frame_by_ms": useful_ms, "first_pick_ms": pick_ms, "editable_by_ms": elapsed()
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::auxiliary_mode;
    use std::path::PathBuf;

    #[test]
    fn a_drawing_sheet_opened_by_name_a_calculator_and_a_scripted_run_are_not_the_main_window_that_confirms_an_update() {
        let args = |list: &[&str]| list.iter().map(|word| (*word).to_owned()).collect::<Vec<String>>();
        let sheet = [PathBuf::from("frame.kicad_wks")];
        assert!(auxiliary_mode(&args(&["kelvin-app", "frame.kicad_wks"]), &sheet, false, false), "a drawing sheet opened by its file name is a side window");
        assert!(auxiliary_mode(&args(&["kelvin-app", "--calculator"]), &[], false, false));
        assert!(auxiliary_mode(&args(&["kelvin-app", "--new-drawing-sheet"]), &[], false, false));
        assert!(auxiliary_mode(&args(&["kelvin-app"]), &[], true, false) && auxiliary_mode(&args(&["kelvin-app"]), &[], false, true));
        let project = [PathBuf::from("board.kicad_pro")];
        assert!(!auxiliary_mode(&args(&["kelvin-app", "board.kicad_pro"]), &project, false, false), "a project opens the main window");
        assert!(!auxiliary_mode(&args(&["kelvin-app"]), &[], false, false));
    }
}
