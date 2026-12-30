use std::path::Path;

use kelvin_engine::parts::archive::{Archive, ArchiveReport, Found, Pick, import_archive, plan_archive, read_archive};
use kelvin_engine::parts::check::Verification;
use kelvin_engine::parts::{FileWrite, PartError, PartLibrary, write_all};

use crate::shell::confirm::{self, Dialog, Icon, Reply};
use crate::shell::feedback::Kind;
use crate::shell::{State, View, tools};

const TITLE: &str = "Add part to this project";

fn library(s: &State) -> Result<PartLibrary, String> {
    let engine = s.engine.as_ref().ok_or("Open a project first, then drop the file again.")?;
    if engine.parts_library_has_unsaved_edits() {
        return Err("The kelvin-parts library has unsaved edits. Save it in the symbol editor, then drop the file again.".to_owned());
    }
    PartLibrary::open(&engine.design().dir).map_err(|error| error.to_string())
}

fn refuse(s: &mut State, why: impl Into<String>) {
    s.say(Kind::Refusal { near: None }, "Part not added", why.into());
}

fn checked(checks: Option<&Verification>) -> String {
    let Some(checks) = checks else { return "Pins and pads not checked".to_owned() };
    let mismatched = checks.pins_without_pad.len() + checks.pads_without_pin.len();
    let warnings = checks.symbol_messages.len() + checks.footprint_messages.len();
    let mut text = if mismatched == 0 {
        format!("{} pins match {} pads", checks.pins, checks.pads)
    } else {
        format!("Pins and pads differ: {}", checks.pins_without_pad.iter().chain(&checks.pads_without_pin).cloned().collect::<Vec<_>>().join(", "))
    };
    if warnings > 0 {
        text.push_str(&format!(", {warnings} library warning{}", if warnings == 1 { "" } else { "s" }));
    }
    text
}

fn check_of(library: &PartLibrary, archive: &Archive, part: &Found) -> String {
    let pick = Pick { part: Some(part.name.clone()), replace: true, ..Pick::default() };
    let planned = plan_archive(library, archive, &pick).ok();
    checked(planned.as_ref().and_then(|planned| planned.report.verification.as_ref()))
}

pub fn dropped(s: &mut State, file: &Path) {
    let found = library(s).and_then(|library| read_archive(file).map(|archive| (library, archive)).map_err(|error| sentence(&error)));
    let (library, archive) = match found {
        Ok(found) => found,
        Err(why) => return refuse(s, why),
    };
    let parts = archive.parts();
    let file_name = file.file_name().map_or_else(|| file.display().to_string(), |name| name.to_string_lossy().into_owned());
    let message = match parts.as_slice() {
        [part] => format!(
            "{file_name} holds {}.\nFootprint: {}\n3D model: {}\n{}\nIt goes into the project library kelvin-parts.",
            part.name,
            part.footprint.as_deref().unwrap_or("none"),
            if part.model.is_some() { "yes" } else { "none" },
            check_of(&library, &archive, part),
        ),
        _ => format!("{file_name} holds {} parts. Pick one. It goes into the project library kelvin-parts.", parts.len()),
    };
    let rows: Vec<Vec<String>> = parts.iter().map(|part| vec![part.name.clone(), check_of(&library, &archive, part)]).collect();
    let dialog = Dialog::new(TITLE, &message, move |s, answer| {
        if answer.reply != Reply::Ok {
            return;
        }
        let Some(part) = parts.get(answer.choice.unwrap_or(0)) else { return };
        add(s, archive, Pick { part: Some(part.name.clone()), ..Pick::default() });
    })
    .icon(Icon::Question)
    .buttons(&[(Reply::Ok, "Add and place"), (Reply::Cancel, "Cancel")], Some(Reply::Ok));
    let dialog = if rows.len() > 1 { dialog.choices(&["Part", "Pins and pads"], rows, 0) } else { dialog };
    confirm::show(s, dialog);
}

fn sentence(error: &PartError) -> String {
    let message = error.to_string();
    let mut letters = message.chars();
    let first: String = letters.next().map(|first| first.to_uppercase().collect()).unwrap_or_default();
    format!("{first}{}.", letters.as_str().trim_end_matches('.'))
}

fn add(s: &mut State, archive: Archive, pick: Pick) {
    let library = match library(s) {
        Ok(library) => library,
        Err(why) => return refuse(s, why),
    };
    match import_archive(&library, &archive, &pick) {
        Ok(report) => place(s, &report),
        Err(PartError::Taken(names)) => ask_taken(s, archive, pick, &names),
        Err(error) => refuse(s, sentence(&error)),
    }
}

fn ask_taken(s: &mut State, archive: Archive, pick: Pick, names: &[String]) {
    let part = pick.part.as_deref().unwrap_or_default();
    let tried = pick.name.as_deref().and_then(|name| name.rsplit_once('_')?.1.parse::<u32>().ok());
    let other = format!("{part}_{}", tried.map_or(2, |number| number + 1));
    let message = format!("The project library already has another {}. Replacing it changes what parts that use it get from the library.", names.join(" and "));
    let dialog = Dialog::new("Part already there", &message, move |s, answer| match answer.reply {
        Reply::Ok => add(s, archive, Pick { replace: true, ..pick }),
        Reply::Yes => add(s, archive, Pick { name: Some(other), ..pick }),
        _ => {}
    })
    .icon(Icon::Warning)
    .buttons(&[(Reply::Ok, "Replace"), (Reply::Yes, "Keep both"), (Reply::Cancel, "Cancel")], Some(Reply::Yes))
    .destructive(Reply::Ok);
    confirm::show(s, dialog);
}

fn place(s: &mut State, report: &ArchiveReport) {
    let Some(engine) = s.engine.as_mut() else { return };
    engine.reread_parts_library();
    let mut detail = format!("{}.", checked(report.verification.as_ref()));
    for note in &report.notes {
        let mut letters = note.chars();
        let first: String = letters.next().map(|first| first.to_uppercase().collect()).unwrap_or_default();
        detail.push_str(&format!(" {first}{}.", letters.as_str().trim_end_matches('.')));
    }
    s.say(Kind::Info, format!("Added {} to kelvin-parts", report.name), detail);
    let board = matches!(s.ui.view, View::Board | View::Footprint);
    match (&report.symbol_id, &report.footprint_id) {
        (_, Some(footprint)) if board => {
            s.set_view(View::Board);
            tools::footprint_chosen(s, footprint.clone(), None, false);
        }
        (Some(symbol), _) => {
            s.set_view(View::Schematic);
            tools::start_symbol_place_chosen(s, symbol.clone(), false, false, false, None, None);
        }
        (None, Some(footprint)) => {
            s.set_view(View::Board);
            tools::footprint_chosen(s, footprint.clone(), None, false);
        }
        (None, None) => {}
    }
}

const SCENE_SYMBOL: &str = r##"(kicad_symbol_lib (version 20241209) (generator "scene")
 (symbol "TMP102AIDRLR" (in_bom yes) (on_board yes)
  (property "Reference" "U" (at 0 8.89 0)) (property "Value" "TMP102AIDRLR" (at 0 -8.89 0))
  (property "Footprint" "SOT563" (at 0 -11.43 0) (hide yes))
  (symbol "TMP102AIDRLR_0_1" (rectangle (start -7.62 6.35) (end 7.62 -6.35) (stroke (width 0.254)) (fill (type background))))
  (symbol "TMP102AIDRLR_1_1"
   (pin input line (at -10.16 2.54 0) (length 2.54) (name "SCL") (number "1"))
   (pin passive line (at -10.16 0 0) (length 2.54) (name "GND") (number "2"))
   (pin output line (at -10.16 -2.54 0) (length 2.54) (name "ALERT") (number "3"))
   (pin input line (at 10.16 -2.54 180) (length 2.54) (name "ADD0") (number "4"))
   (pin power_in line (at 10.16 0 180) (length 2.54) (name "V+") (number "5"))
   (pin bidirectional line (at 10.16 2.54 180) (length 2.54) (name "SDA") (number "6")))))
"##;

fn scene_footprint() -> String {
    let pads: String = [(-0.75, -0.5), (-0.75, 0.0), (-0.75, 0.5), (0.75, 0.5), (0.75, 0.0), (0.75, -0.5)]
        .iter()
        .enumerate()
        .map(|(at, (x, y))| format!(" (pad \"{}\" smd rect (at {x} {y}) (size 0.67 0.3) (layers \"F.Cu\" \"F.Mask\" \"F.Paste\"))\n", at + 1))
        .collect();
    format!("(footprint \"SOT563\" (version 20241229) (generator \"scene\") (layer \"F.Cu\") (attr smd)\n{pads})\n")
}

fn scene_archive() -> Option<std::path::PathBuf> {
    let mut zip = kelvin_engine::project::zip::ZipWriter::new(Vec::new());
    let time = kelvin_engine::project::platform::LocalTime::from_dos(0x21, 0);
    zip.add("KiCad/TMP102AIDRLR.kicad_sym", time, SCENE_SYMBOL.as_bytes()).ok()?;
    zip.add("KiCad/SOT563.kicad_mod", time, scene_footprint().as_bytes()).ok()?;
    let file = std::env::temp_dir().join("kelvin-scene-part-zip").join("ul_TMP102AIDRLR.zip");
    write_all(&[FileWrite { path: file.clone(), bytes: zip.finish().ok()? }]).ok()?;
    Some(file)
}

pub fn scene(s: &mut State, placing: bool) {
    s.set_view(View::Schematic);
    let Some(file) = scene_archive() else {
        eprintln!("kelvin: scene set-up part-zip: cannot write the scene ZIP");
        return;
    };
    s.dropped_file(&file);
    if placing {
        confirm::answer(s, Reply::Ok);
        tools::sheet_cursor(s, kelvin_engine::geom::V2::new(1_200_000, 700_000));
    }
}
