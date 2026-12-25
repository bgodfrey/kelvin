// Port of KiCad 10.0.8 eeschema/tools/sch_edit_tool.cpp (EditPageNumber for a selected sheet, CleanupSheetPins), with
// SCH_SHEET_PATH::SetPageNumber (eeschema/sch_sheet_path.cpp) and SCH_SHEET::HasUndefinedPins and CleanupSheet
// (eeschema/sch_sheet.cpp), eeschema/tools/sch_drawing_tools.cpp (AutoPlaceAllSheetPins, importHierLabels,
// createNewSheetPinFromLabel), eeschema/sync_sheet_pin/panel_sync_sheet_pins.cpp (UpdateForms, GenericSync), and
// eeschema/tools/sch_editor_control.cpp (SaveCurrSheetCopyAs) with EnsureFileExtension (common/common.cpp).

use crate::core::FileArg;
use crate::core::{Effect, ReadScope};
use std::path::Path;

use serde_json::{Value, json};

use crate::design_block::FileOp;
use crate::geom::V2;
use crate::geom::util::ki_round;
use crate::kiid::Kiid;
use crate::sch::common::KiidPath;
use crate::sch::format::mils_to_iu;
use crate::sch::label_shape_token;
use crate::sch::lib_symbol::str_num_cmp_ignore_case;
use crate::sch::label::{Label, LabelKind, LabelShape, SpinStyle, set_spin_style};
use crate::sch::screen::{SchItem, Screen};
use crate::sch::sheet::{Sheet, SheetInstance, SheetPin, SheetSide};
use crate::sch::std_sort;

use super::CommandError;
use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::queries::QueryDef;
use super::Engine;
use super::sch_properties::current_sheet;

pub(super) const SHEET_SET_PAGE_NUMBER: CommandDef = CommandDef {
    name: "sheet.set_page_number",
    effects: &[],
    title: "Set a sheet's page number",
    description: "Sets the page number of a sheet under the sheet path that the document is edited on, as KiCad's page \
                  number dialog does for a selected sheet. A page number holds letters and digits only. The root \
                  sheet's page number is not set by this command.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The sheet; without it, the root sheet."),
        ArgDef::new("page", ArgKind::Text, "The new page number.").required(),
    ],
    kicad_actions: &["eeschema.EditorControl.editPageNumber"],
    run: sheet_set_page_number,
};

pub(super) const SHEET_CLEANUP_PINS: CommandDef = CommandDef {
    name: "sheet.cleanup_pins",
    effects: &[],
    title: "Delete unreferenced sheet pins",
    description: "Deletes the pins of a sheet that no hierarchical label in the sheet's schematic matches, as KiCad's \
                  sheet pin cleanup does when its question is answered yes. The match ignores case. When every pin has \
                  a label of the same text and case, the sheet stays as it is.",
    args: &[ArgDef::new("id", ArgKind::Id, "The sheet.").required()],
    kicad_actions: &["eeschema.InteractiveEdit.cleanupSheetPins"],
    run: sheet_cleanup_pins,
};

pub(super) const SHEET_AUTOPLACE_PINS: CommandDef = CommandDef {
    name: "sheet.autoplace_pins",
    effects: &[],
    title: "Auto-place sheet pins",
    description: "Adds a sheet pin for each hierarchical label in the sheet's schematic that no pin of the sheet names,                   as KiCad's Autoplace All Sheet Pins command does. Output labels get pins on the right edge, the                   others on the left, each column sorted by text and stacked one pitch (twice the default text size,                   at least 100 mil, on the 50 mil grid) below the pins already on that edge. The sheet grows                   downwards when the new pins need it. Refused when every label has a pin.",
    args: &[ArgDef::new("id", ArgKind::Id, "The sheet.").required()],
    kicad_actions: &["eeschema.InteractiveDrawing.autoplaceAllSheetPins"],
    run: sheet_autoplace_pins,
};

pub(super) const SHEET_PIN_SYNC: QueryDef = QueryDef {
    name: "sheet.pin_sync",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Sheet pins and hierarchical labels",
    description: "Lists what KiCad's Sync Sheet Pins dialog shows for a sheet: the pairs of a hierarchical label in the \
                  sheet's schematic and a sheet pin with the same text and shape, the labels without such a pin (one \
                  per text, in natural order without case), and the pins without such a label, in pin order. Each pin has its \
                  position and the reply has the sheet's corner and size, in nanometres.",
    args: &[ArgDef::new("id", ArgKind::Id, "The sheet.").required()],
    run: sheet_pin_sync,
};

pub(super) const SHEET_SYNC_PIN: CommandDef = CommandDef {
    name: "sheet.sync_pin",
    effects: &[],
    title: "Synchronize a sheet pin and a hierarchical label",
    description: "Gives a sheet pin the text and shape of a hierarchical label in the sheet's schematic, or the label \
                  the pin's, as the two template buttons of KiCad's Sync Sheet Pins dialog do.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The sheet.").required(),
        ArgDef::new("pin", ArgKind::Id, "The sheet pin.").required(),
        ArgDef::new("label", ArgKind::Id, "The hierarchical label.").required(),
        ArgDef::new("template", ArgKind::Text, "Which item the other one copies.").values(&["label", "pin"]).required(),
    ],
    kicad_actions: &["eeschema.InteractiveDrawing.syncSheetPins", "eeschema.InteractiveDrawing.syncAllSheetsPins"],
    run: sheet_sync_pin,
};

pub(super) const SHEET_ADD_LABELS: CommandDef = CommandDef {
    name: "sheet.add_labels",
    effects: &[],
    title: "Add hierarchical labels for sheet pins",
    description: "Adds to the sheet's schematic a hierarchical label for each given pin of the sheet, with the text and                   shape of the pin, as the Add Hierarchical Labels button of KiCad's Sync Sheet Pins dialog does. The                   labels stack one pitch (twice the default text size, at least 100 mil, on the 50 mil grid) below the                   lowest hierarchical label of the schematic, in its column; a schematic without one gets them at                   100 mil from the page corner. KiCad lets the user place them with the cursor.",
    args: &[ArgDef::new("id", ArgKind::Id, "The sheet.").required(), ArgDef::new("pins", ArgKind::Ids, "The pins of the sheet.").required()],
    kicad_actions: &["eeschema.InteractiveDrawing.syncSheetPins"],
    run: sheet_add_labels,
};

pub(super) const SHEET_SAVE_COPY: CommandDef = CommandDef {
    name: "sheet.save_copy",
    effects: &[Effect::StagesFiles, Effect::ExportsSheetCopy],
    title: "Save a copy of a sheet",
    description: "Writes a schematic document as it is now to another file, as KiCad's Save Current Sheet Copy As \
                  does; the design keeps its own files. A name whose extension is not .kicad_sch gets it. The file is \
                  written at once and undo leaves it.",
    args: &[
        ArgDef::new("document", ArgKind::Text, "The schematic document, as summary names it; leave it out when the design has one."),
        ArgDef::new("path", ArgKind::Text, "The new file, absolute or relative to the project directory.").file(FileArg::Path).required(),
    ],
    kicad_actions: &["eeschema.EditorControl.saveCurrSheetCopyAs"],
    run: sheet_save_copy,
};

fn sheet_save_copy(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = super::args::schematic_document_for_commit(commit, args)?;
    let design = commit.design();
    let mut name = args.text("path").to_string();
    if name.to_lowercase().rsplit('.').next() != Some("kicad_sch") {
        if !name.ends_with('.') {
            name.push('.');
        }
        name.push_str("kicad_sch");
    }
    let given = Path::new(&name);
    let path = if given.is_absolute() { given.to_path_buf() } else { design.dir.join(given) };
    if let Some(why) = design.schematic().kept_from_writing(&path) {
        return Err(CommandError::Refused(why));
    }
    let text = design.render(doc);
    commit.stage_files(vec![FileOp::WriteText { path, text }]);
    Ok(())
}

fn sheet_of<'a>(commit: &'a Commit, id: Kiid) -> Result<(DocId, &'a Sheet), CommandError> {
    sheet_in(commit.design(), id)
}

fn sheet_in(design: &Design, id: Kiid) -> Result<(DocId, &Sheet), CommandError> {
    let (doc, _) = design.find_one(id)?;
    let found = design.sch_item(doc, id);
    match found {
        Some(SchItem::Sheet(sheet)) => Ok((doc, sheet)),
        _ => Err(CommandError::argument("id", format!("{id} is not a schematic sheet"))),
    }
}

fn current_path(design: &Design, doc: DocId) -> Result<KiidPath, CommandError> {
    current_sheet(design, doc).map(|sheet| sheet.path.clone()).ok_or_else(|| CommandError::Refused("the document is on no sheet path".to_string()))
}

fn sheet_set_page_number(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let page = args.text("page");
    if let Some(bad) = page.chars().find(|c| !c.is_alphanumeric()) {
        return Err(CommandError::argument("page", format!("{bad:?} is not a letter or a digit")));
    }
    let Some(id) = args.opt_id("id") else {
        let root = commit.design().schematic().top_levels[0].screen;
        return commit.edit_screen_settings(root, |settings| {
            settings.root_page = Some(page.to_string());
            Ok(())
        });
    };
    let (doc, sheet) = sheet_of(commit, id)?;
    let parent = current_path(commit.design(), doc)?;
    if sheet.page_number(&parent) == page {
        return Ok(());
    }
    let project_name = commit.design().schematic().project_name.clone();
    commit.modify(doc, id, |item| {
        let Item::Sch(SchItem::Sheet(sheet)) = item else { return };
        if !sheet.instances.iter().any(|instance| instance.path == parent) {
            sheet.instances.push(SheetInstance { path: parent.clone(), page_number: String::new(), project_name, variants: Default::default() });
        }
        if let Some(instance) = sheet.instances.iter_mut().find(|instance| instance.path == parent) {
            instance.page_number = page.to_string();
        }
    })
}

fn sheet_screen_index(design: &Design, doc: DocId, id: Kiid) -> Result<usize, CommandError> {
    let mut path = current_path(design, doc)?;
    path.0.push(id);
    design
        .schematic()
        .hierarchy
        .iter()
        .find(|sheet_path| sheet_path.path == path)
        .map(|sheet_path| sheet_path.screen)
        .ok_or_else(|| CommandError::Refused("the sheet's schematic is not loaded".to_string()))
}

fn sheet_screen<'a>(design: &'a Design, doc: DocId, id: Kiid) -> Result<&'a Screen, CommandError> {
    Ok(&design.schematic().screens[sheet_screen_index(design, doc, id)?].screen)
}

fn hier_labels(screen: &Screen) -> impl Iterator<Item = &Label> {
    screen.items.iter().filter_map(|item| match item {
        SchItem::Label(label) if label.kind == LabelKind::Hierarchical => Some(label),
        _ => None,
    })
}

fn nm(point: V2) -> [i64; 2] {
    [i64::from(point.x) * 100, i64::from(point.y) * 100]
}

fn sheet_pin_sync(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let id = args.id("id");
    let (doc, sheet) = sheet_in(design, id)?;
    let screen = sheet_screen(design, doc, id)?;
    let mut labels: Vec<&Label> = Vec::new();
    for label in hier_labels(screen) {
        if !labels.iter().any(|known| known.text.text == label.text.text) {
            labels.push(label);
        }
    }
    std_sort::sort_by(&mut labels, |a, b| str_num_cmp_ignore_case(&a.text.text, &b.text.text).is_lt());
    let mut pins: Vec<&SheetPin> = sheet.pins.iter().collect();
    let mut matched = Vec::new();
    let mut unmatched = Vec::new();
    for label in labels {
        match pins.iter().position(|pin| pin.text.text == label.text.text && pin.shape == label.shape) {
            Some(index) => {
                let pin = pins.remove(index);
                matched.push(json!({ "label": label.uuid, "pin": pin.uuid, "text": label.text.text, "shape": label_shape_token(label.shape), "at": nm(pin.text.pos) }));
            }
            None => unmatched.push(json!({ "id": label.uuid, "text": label.text.text, "shape": label_shape_token(label.shape) })),
        }
    }
    let pins: Vec<Value> =
        pins.iter().map(|pin| json!({ "id": pin.uuid, "text": pin.text.text, "shape": label_shape_token(pin.shape), "at": nm(pin.text.pos) })).collect();
    Ok(json!({ "matched": matched, "labels": unmatched, "pins": pins, "at": nm(sheet.position), "size": nm(sheet.size) }))
}

fn sheet_add_labels(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let (doc, sheet) = sheet_of(commit, id)?;
    let design = commit.design();
    let mut pins = Vec::new();
    for pin_id in args.ids("pins") {
        let pin = sheet.pins.iter().find(|pin| pin.uuid == *pin_id).ok_or_else(|| CommandError::argument("pins", format!("{pin_id} is not a pin of the sheet")))?;
        pins.push((pin.text.text.clone(), pin.shape));
    }
    if pins.is_empty() {
        return Err(CommandError::Refused("No sheet pins given.".to_string()));
    }
    let target = DocId::Screen(sheet_screen_index(design, doc, id)?);
    let text_size = design.drawing.default_text_size;
    let grid = mils_to_iu(50.0);
    let pitch = ki_round(f64::from(ki_round(f64::from(text_size) * 2.0).max(mils_to_iu(100.0))) / f64::from(grid)) * grid;
    let lowest = hier_labels(design.screen(target)).max_by_key(|label| label.text.pos.y);
    let (x, mut y) = lowest.map_or((mils_to_iu(100.0), mils_to_iu(100.0) - pitch), |label| (label.text.pos.x, label.text.pos.y));
    let used = design.reader_ids(target);
    let mut added: Vec<Label> = Vec::new();
    for (text, shape) in pins {
        y += pitch;
        let mut label = Label::new(LabelKind::Hierarchical);
        label.text.text = text;
        label.shape = shape;
        label.text.pos = V2::new(x, y);
        label.text.size = V2::new(text_size, text_size);
        let centers = label.centers_vertically();
        set_spin_style(&mut label.text, SpinStyle::Right, centers);
        while used.contains(&label.uuid) || added.iter().any(|other| other.uuid == label.uuid) {
            label.uuid = Kiid::random();
        }
        added.push(label);
    }
    for label in added {
        commit.add(target, Item::Sch(SchItem::Label(label)))?;
    }
    Ok(())
}

fn sheet_sync_pin(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let (doc, sheet) = sheet_of(commit, id)?;
    let pin_id = args.id("pin");
    let pin = sheet.pins.iter().find(|pin| pin.uuid == pin_id).ok_or_else(|| CommandError::argument("pin", format!("{pin_id} is not a pin of the sheet")))?;
    let label_id = args.id("label");
    let label = hier_labels(sheet_screen(commit.design(), doc, id)?)
        .find(|label| label.uuid == label_id)
        .ok_or_else(|| CommandError::argument("label", format!("{label_id} is not a hierarchical label of the sheet's schematic")))?;
    if args.text("template") == "label" {
        let (text, shape) = (label.text.text.clone(), label.shape);
        return commit.modify(doc, id, |item| {
            let Item::Sch(SchItem::Sheet(sheet)) = item else { return };
            if let Some(pin) = sheet.pins.iter_mut().find(|pin| pin.uuid == pin_id) {
                pin.text.text = text;
                pin.shape = shape;
            }
        });
    }
    let (text, shape) = (pin.text.text.clone(), pin.shape);
    let label_doc = commit.find(label_id)?;
    commit.modify(label_doc, label_id, |item| {
        if let Item::Sch(SchItem::Label(label)) = item {
            label.text.text = text;
            label.shape = shape;
        }
    })
}

fn sheet_autoplace_pins(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let (doc, sheet) = sheet_of(commit, id)?;
    let design = commit.design();
    let labels: Vec<&Label> =
        hier_labels(sheet_screen(design, doc, id)?).filter(|label| !sheet.pins.iter().any(|pin| pin.text.text == label.text.text)).collect();
    if labels.is_empty() {
        return Err(CommandError::Refused("No new hierarchical labels found.".to_string()));
    }
    let grid = mils_to_iu(50.0);
    let text_size = design.drawing.default_text_size;
    let pitch = ki_round(f64::from(ki_round(f64::from(text_size) * 2.0).max(mils_to_iu(100.0))) / f64::from(grid)) * grid;
    let margin = pitch;
    let mut sheet = sheet.clone();
    let left_x = sheet.position.x;
    let right_x = sheet.position.x + sheet.size.x;
    let top_y = sheet.position.y;
    let mut left_y = top_y + margin - pitch;
    let mut right_y = top_y + margin - pitch;
    for pin in &sheet.pins {
        match pin.side {
            SheetSide::Right => right_y = right_y.max(pin.text.pos.y),
            SheetSide::Left => left_y = left_y.max(pin.text.pos.y),
            SheetSide::Top | SheetSide::Bottom => {}
        }
    }
    let (mut right_labels, mut left_labels): (Vec<&Label>, Vec<&Label>) = labels.into_iter().partition(|label| label.shape == LabelShape::Output);
    std_sort::sort_by(&mut left_labels, |a, b| a.text.text < b.text.text);
    std_sort::sort_by(&mut right_labels, |a, b| a.text.text < b.text.text);
    let bot_left = left_y + left_labels.len() as i32 * pitch;
    let bot_right = right_y + right_labels.len() as i32 * pitch;
    let need_bot = bot_left.max(bot_right) + margin;
    if need_bot > top_y + sheet.size.y {
        sheet.size.y = need_bot - top_y;
    }
    let used = design.reader_ids(doc);
    let mut new_pins = Vec::new();
    for (column, x, start_y) in [(&left_labels, left_x, left_y), (&right_labels, right_x, right_y)] {
        let mut y = ki_round(f64::from(start_y) / f64::from(grid)) * grid;
        for label in column {
            y += pitch;
            let mut pin = sheet.new_pin(&label.text.text);
            pin.text.size = V2::new(text_size, text_size);
            sheet.constrain_on_edge(&mut pin, V2::new(x, y));
            pin.shape = label.shape;
            while used.contains(&pin.uuid) || new_pins.iter().any(|other: &SheetPin| other.uuid == pin.uuid) {
                pin.uuid = Kiid::random();
            }
            new_pins.push(pin);
        }
    }
    sheet.pins.extend(new_pins);
    commit.modify(doc, id, |item| *item = Item::Sch(SchItem::Sheet(sheet)))
}

fn eq_no_case(a: &str, b: &str) -> bool {
    a.chars().flat_map(char::to_lowercase).eq(b.chars().flat_map(char::to_lowercase))
}

fn sheet_cleanup_pins(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let (doc, sheet) = sheet_of(commit, id)?;
    let design = commit.design();
    let labels: Vec<&str> = sheet_screen(design, doc, id)?
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Hierarchical => Some(label.text.text.as_str()),
            _ => None,
        })
        .collect();
    if sheet.pins.iter().all(|pin| labels.contains(&pin.text.text.as_str())) {
        return Ok(());
    }
    let kept: Vec<bool> = sheet.pins.iter().map(|pin| labels.iter().any(|label| eq_no_case(&pin.text.text, label))).collect();
    commit.modify(doc, id, |item| {
        let Item::Sch(SchItem::Sheet(sheet)) = item else { return };
        let mut index = 0;
        sheet.pins.retain(|_| {
            index += 1;
            kept[index - 1]
        });
    })
}
