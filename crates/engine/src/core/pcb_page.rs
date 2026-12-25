// Port of KiCad 10.0.8 common/dialogs/dialog_page_settings.cpp (SavePageSettings) and pcbnew/dialogs/dialog_pcb_page_settings.cpp: the paper and the title block of the board.

use crate::drawing_sheet::{PageInfo, PageSizeType};
use crate::core::FileArg;
use serde_json::json;

use crate::project::embedded_sheet::embedded_sheet_path;
use crate::project::{EMBED_PREFIX, read_drawing_sheet};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::CommandError;

const MIN_USER_SIZE_MM: f64 = 25.4;
const MAX_USER_SIZE_MM: f64 = 48_000.0 * 0.0254;
const COMMENTS: [&str; 9] = ["comment1", "comment2", "comment3", "comment4", "comment5", "comment6", "comment7", "comment8", "comment9"];

pub(super) const SET_PAGE_SETTINGS: CommandDef = CommandDef {
    name: "board.set_page_settings",
    effects: &[],
    title: "Set the paper and the title block of the board",
    description: "Sets the paper size and orientation and the title block of the board, as KiCad's Page Settings dialog does. \
                  An argument that is absent leaves its setting as it is. Example: {\"paper\":\"User\",\"width\":300,\"height\":200,\"title\":\"Power board\"}.",
    args: &[
        ArgDef::new("paper", ArgKind::Text, "The paper size. Omit to keep the present size. User takes width and height.").values(&["A5", "A4", "A3", "A2", "A1", "A0", "A", "B", "C", "D", "E", "USLetter", "USLegal", "USLedger", "User"]),
        ArgDef::new("width", ArgKind::Number, "Width of a User paper in millimetres, clamped to 25.4 to 1219.2. For User paper, chosen by this call or already set; refused on any other paper. Omit to keep the present sheet width."),
        ArgDef::new("height", ArgKind::Number, "Height of a User paper in millimetres, clamped to 25.4 to 1219.2. For User paper, chosen by this call or already set; refused on any other paper. Omit to keep the present sheet height."),
        ArgDef::new("portrait", ArgKind::Bool, "True for portrait, false for landscape; on User paper it swaps width and height, and it is refused when it contradicts a paper \"User\", width or height of the same call. Omit to keep the present orientation."),
        ArgDef::new("title", ArgKind::Text, "The title; empty text clears it. Omit to keep the present value."),
        ArgDef::new("date", ArgKind::Text, "The issue date; empty text clears it. Omit to keep the present value."),
        ArgDef::new("revision", ArgKind::Text, "The revision; empty text clears it. Omit to keep the present value."),
        ArgDef::new("company", ArgKind::Text, "The company; empty text clears it. Omit to keep the present value."),
        ArgDef::new("comment1", ArgKind::Text, "Comment 1; empty text clears it. Omit to keep the present value."),
        ArgDef::new("comment2", ArgKind::Text, "Comment 2; empty text clears it. Omit to keep the present value."),
        ArgDef::new("comment3", ArgKind::Text, "Comment 3; empty text clears it. Omit to keep the present value."),
        ArgDef::new("comment4", ArgKind::Text, "Comment 4; empty text clears it. Omit to keep the present value."),
        ArgDef::new("comment5", ArgKind::Text, "Comment 5; empty text clears it. Omit to keep the present value."),
        ArgDef::new("comment6", ArgKind::Text, "Comment 6; empty text clears it. Omit to keep the present value."),
        ArgDef::new("comment7", ArgKind::Text, "Comment 7; empty text clears it. Omit to keep the present value."),
        ArgDef::new("comment8", ArgKind::Text, "Comment 8; empty text clears it. Omit to keep the present value."),
        ArgDef::new("comment9", ArgKind::Text, "Comment 9; empty text clears it. Omit to keep the present value."),
        ArgDef::new("drawing_sheet", ArgKind::Text, "The drawing sheet file of the project, relative to the project folder, or kicad-embed://<name> for a file in the embedded files of the board; empty text selects the default drawing sheet. Omit to keep the present sheet.").file(FileArg::Worksheet),
        ArgDef::new("drawing_sheet_embed", ArgKind::Text, "A .kicad_wks file to embed in the board; the drawing sheet of the project becomes the embedded copy. Overrides drawing_sheet. Omit to embed nothing.").file(FileArg::Reads),
    ],
    kicad_actions: &[],
    run: set_page_settings,
};

const BOARD_KEY: &str = "pcbnew.page_layout_descr_file";

pub(super) fn set_drawing_sheet_file(commit: &mut Commit, key: &str, name: &str) -> Result<(), CommandError> {
    if commit.project_file().ok().and_then(|file| file.get(key)).and_then(|value| value.as_str()).unwrap_or_default() == name {
        return Ok(());
    }
    if !name.is_empty() {
        let project = commit.project().ok_or_else(|| CommandError::Refused("the design has no project file (.kicad_pro), so it has no drawing sheet file".to_string()))?;
        let path = match name.strip_prefix(EMBED_PREFIX) {
            Some(embedded) => {
                let design = commit.design();
                let found = embedded_sheet_path(name, |wanted| {
                    if key == BOARD_KEY {
                        design.board.as_ref()?.1.embedded_files.get(wanted).map(|file| (file.data_hash.clone(), file.compressed_encoded_data.clone()))
                    } else {
                        design.schematic.as_ref()?.embedded_files.get(wanted).map(|file| (file.data_hash.clone(), file.compressed_encoded_data.clone()))
                    }
                });
                let (_, path) = found.ok_or_else(|| CommandError::argument("drawing_sheet", format!("there is no embedded file {embedded}")))?;
                Some(path)
            }
            None => project.drawing_sheet_path(name),
        };
        read_drawing_sheet(path.as_deref()).map_err(|error| CommandError::argument("drawing_sheet", format!("the drawing sheet {name} does not load: {error}")))?;
    }
    commit.edit_project(|file| {
        file.set(key, json!(name));
        Ok(())
    })
}

fn set_page_settings(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    if let Some(file) = args.opt_text("drawing_sheet_embed") {
        let name = super::pcb_embedded::embed_board_file(commit, file)?;
        set_drawing_sheet_file(commit, BOARD_KEY, &format!("{EMBED_PREFIX}{name}"))?;
    } else if let Some(name) = args.opt_text("drawing_sheet") {
        set_drawing_sheet_file(commit, BOARD_KEY, name)?;
    }
    commit.edit_board_settings(|settings| {
        let current = settings.page.clone();
        let named = args.opt_text("paper");
        let mut page = match named {
            Some(name) => PageInfo::from_name(name).ok_or_else(|| CommandError::argument("paper", format!("{name} is not a paper size")))?,
            None => current.clone(),
        };
        let user = page.page_type == PageSizeType::User;
        let mils = |mm: f64| mm.clamp(MIN_USER_SIZE_MM, MAX_USER_SIZE_MM) * 1000.0 / 25.4;
        let (width, height) = (args.opt_number("width"), args.opt_number("height"));
        if let Some(argument) = width.map(|_| "width").or(height.map(|_| "height")).filter(|_| !user) {
            return Err(CommandError::argument(argument, format!("only User paper takes a size: give paper \"User\" with it, not {}", page.type_as_string())));
        }
        if user && named.is_some() {
            page.set_width_mils(mils(width.unwrap_or(current.width_mils * 0.0254)));
            page.set_height_mils(mils(height.unwrap_or(current.height_mils * 0.0254)));
        } else {
            if let Some(width) = width {
                page.set_width_mils(mils(width));
            }
            if let Some(height) = height {
                page.set_height_mils(mils(height));
            }
        }
        let portrait = args.opt_bool("portrait");
        if user && (named.is_some() || width.is_some() || height.is_some()) {
            if portrait.is_some_and(|portrait| portrait != page.portrait) {
                return Err(CommandError::argument("portrait", "it contradicts the width and height, which set the orientation of User paper".to_string()));
            }
        } else if named.is_some() {
            page.set_portrait(portrait.unwrap_or(current.portrait));
        } else if let Some(portrait) = portrait {
            page.set_portrait(portrait);
        }
        settings.page = page;
        patch_title(&mut settings.title_block, args);
        Ok(())
    })
}

pub(super) fn patch_title(block: &mut crate::drawing_sheet::TitleBlock, args: &Args) {
    let set = |name: &str, field: &mut String| {
        if let Some(value) = args.opt_text(name) {
            *field = value.to_string();
        }
    };
    set("title", &mut block.title);
    set("date", &mut block.date);
    set("revision", &mut block.revision);
    set("company", &mut block.company);
    for (index, name) in COMMENTS.into_iter().enumerate() {
        set(name, &mut block.comments[index]);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::pcb_tests::{board, call};

    #[test]
    fn changing_the_revision_keeps_the_title_and_notes_unless_replacement_is_explicit() {
        let mut engine = board("title-patch", "");
        let start = json!({"title": "Sensor", "date": "2026-12-17", "comment1": "Owner", "comment9": "TOP"});
        engine.apply_batch(&[
            call("board.set_page_settings", start),
            call("board.set_title_block", json!({"revision":"B", "comment1":""})),
        ]).unwrap();
        let block = engine.design().pcb().title_block.clone();
        assert_eq!((&*block.title, &*block.date, &*block.revision), ("Sensor", "2026-12-17", "B"));
        assert_eq!((&*block.comments[0], &*block.comments[8]), ("", "TOP"));
        engine.apply_batch(&[call("board.set_title_block", json!({"company":"HQ", "replace":true}))]).unwrap();
        assert_eq!(engine.design().pcb().title_block, crate::drawing_sheet::TitleBlock { company: "HQ".into(), ..Default::default() });
        engine.undo().unwrap();
        assert_eq!(engine.design().pcb().title_block, block);
    }

    #[test]
    fn the_board_page_settings_set_the_paper_and_the_title_block_and_undo_as_one_step() {
        let mut engine = board("pcb-page", "");
        let before = engine.design().board.as_ref().unwrap().1.page.clone();
        engine.apply_batch(&[call("board.set_page_settings", json!({ "paper": "A3", "portrait": true, "title": "Filter", "comment2": "checked" }))]).unwrap();
        let (_, board) = engine.design().board.as_ref().unwrap();
        assert_eq!((board.page.type_as_string(), board.page.portrait, board.page.width_mils), ("A3", true, 11693.0));
        assert_eq!((board.title_block.title.as_str(), board.title_block.comments[1].as_str()), ("Filter", "checked"));
        engine.apply_batch(&[call("board.set_page_settings", json!({ "paper": "User", "width": 100.0, "height": 50.0 }))]).unwrap();
        let (_, board) = engine.design().board.as_ref().unwrap();
        assert_eq!((board.page.type_as_string(), board.page.portrait), ("User", false));
        assert!((board.page.width_mils - 3937.007874).abs() < 1e-3);
        assert_eq!(board.title_block.title, "Filter");
        engine.undo().unwrap();
        engine.undo().unwrap();
        assert_eq!(engine.design().board.as_ref().unwrap().1.page, before);
    }

    #[test]
    fn a_page_size_or_orientation_that_cannot_take_effect_is_refused() {
        let mut engine = board("pcb-page-ignored", "");
        let before = engine.design().pcb().page.clone();
        for (args, argument) in [
            (json!({ "width": 100.0 }), "width"),
            (json!({ "paper": "A3", "height": 100.0 }), "height"),
            (json!({ "paper": "User", "width": 100.0, "height": 50.0, "portrait": true }), "portrait"),
        ] {
            let error = engine.apply_batch(&[call("board.set_page_settings", args)]).unwrap_err().error.to_string();
            assert!(error.contains(&format!("'{argument}'")), "{error}");
        }
        assert_eq!(engine.design().pcb().page, before);
        engine.apply_batch(&[call("board.set_page_settings", json!({ "paper": "User", "width": 100.0, "height": 50.0 }))]).unwrap();
        engine.apply_batch(&[call("board.set_page_settings", json!({ "height": 80.0 }))]).unwrap();
        let page = &engine.design().pcb().page;
        assert!((page.width_mils - 3937.007874).abs() < 1e-3 && (page.height_mils - 3149.606299).abs() < 1e-3, "{page:?}");
    }
}
