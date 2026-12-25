// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_board_reannotate.cpp (BuildFootprintList, BuildUnavailableRefsList, BuildChangeArray, ReannotateBoard) with its log. Differences: the sort of the footprints is stable (std::sort is not); a selected footprint is one whose uuid is in `selection`; the question "Reannotate anyway?" is the argument accept_invalid.

use std::cmp::Ordering;
use std::collections::HashSet;

use serde_json::{Value, json};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::libeval::units::{EdaDataType, EdaUnits, PCB_IU_SCALE};
use crate::pcb::layer::F_CU;
use crate::pcb::sort::str_num_cmp;
use crate::pcb::text::FieldId;
use crate::properties::units::message_text_from_value;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_item::BoardItem;
use super::CommandError;

const MINGRID: i64 = 1000;
const MAXERROR: i32 = 10;
const SORT_Y_FIRST: u8 = 0b100;
const DESCENDING_FIRST: u8 = 0b010;
const DESCENDING_SECOND: u8 = 0b001;
const FRONT_DIRECTIONS: [u8; 8] = [0b100, 0b101, 0b110, 0b111, 0b000, 0b001, 0b010, 0b011];
const BACK_DIRECTIONS: [u8; 8] = [0b101, 0b100, 0b111, 0b110, 0b010, 0b011, 0b000, 0b001];

pub(super) const REANNOTATE: CommandDef = CommandDef {
    name: "board.reannotate",
    effects: &[],
    title: "Reannotate PCB",
    description: "Renumbers the reference designators of the footprints by their position, as KiCad's Geographical \
                  Reannotation dialog does. sort is the direction, 0 to 7 as the dialog lists them (down then right, right \
                  then down, down then left, left then down, up then right, right then up, up then left, left then up; the \
                  back side mirrors left and right). The footprints are sorted by the position of the footprint or of its \
                  reference text (location), rounded to the grid (grid_x and grid_y in nanometres). The front and the back \
                  are numbered one after the other, each from its start number; a start number of 0 continues the numbers of \
                  the front. scope is all, front, back or selection. Footprints that are locked (exclude_locked), whose \
                  prefix is in exclude_list or whose reference matches a pattern that ends in * keep their reference and \
                  their number stays unused. A prefix is added (or removed with remove_front_prefix and remove_back_prefix) \
                  to the type of each footprint. The output holds the report: the prefixes, the change log and the errors. \
                  Empty or invalid references stop the command unless accept_invalid. Duplicate references after the change \
                  are an error and nothing changes. With dry_run nothing changes.",
    args: &[
        ArgDef::new("sort", ArgKind::Integer, "The direction of the numbering, 0 to 7.").default("0"),
        ArgDef::new("location", ArgKind::Text, "Sort by the position of the footprint or of its reference text.").values(&["footprint", "reference"]).default("\"footprint\""),
        ArgDef::new("grid_x", ArgKind::Integer, "The sort grid in x, in nanometres; 0 rounds to 1000 nm.").default("0"),
        ArgDef::new("grid_y", ArgKind::Integer, "The sort grid in y, in nanometres; 0 rounds to 1000 nm.").default("0"),
        ArgDef::new("scope", ArgKind::Text, "The footprints to renumber.").values(&["all", "front", "back", "selection"]).default("\"all\""),
        ArgDef::new("selection", ArgKind::Ids, "The footprint ids to renumber when scope is selection; ignored otherwise. Omit with scope selection to select none."),
        ArgDef::new("exclude_locked", ArgKind::Bool, "Keep the reference of locked footprints.").default("false"),
        ArgDef::new("exclude_list", ArgKind::Text, "Prefixes (R) or patterns (U1*) to keep, separated by commas or spaces. Omit to exclude none."),
        ArgDef::new("front_start", ArgKind::Integer, "The first number on the front; 0 continues from the existing numbers.").default("1"),
        ArgDef::new("back_start", ArgKind::Integer, "The first number on the back; 0 continues from the front.").default("1"),
        ArgDef::new("front_prefix", ArgKind::Text, "A prefix to add to front references, or with remove_front_prefix to remove. Omit for none."),
        ArgDef::new("back_prefix", ArgKind::Text, "A prefix to add to back references, or with remove_back_prefix to remove. Omit for none."),
        ArgDef::new("remove_front_prefix", ArgKind::Bool, "Remove front_prefix instead of adding it.").default("false"),
        ArgDef::new("remove_back_prefix", ArgKind::Bool, "Remove back_prefix instead of adding it.").default("false"),
        ArgDef::new("accept_invalid", ArgKind::Bool, "Go on when the board has empty or invalid references.").default("false"),
        ArgDef::new("dry_run", ArgKind::Bool, "Report the changes and make none.").default("false"),
    ],
    kicad_actions: &["pcbnew.ReannotateTool.ShowReannotateDialog"],
    run: reannotate,
};

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Update,
    Empty,
    Invalid,
    Exclude,
}

#[derive(Clone)]
struct Info {
    uuid: Kiid,
    front: bool,
    reference: String,
    prefix: String,
    fpid: String,
    at: V2,
    rounded: V2,
    action: Action,
}

struct Change {
    uuid: Kiid,
    new_reference: String,
    old_reference: String,
    action: Action,
}

struct PrefixInfo {
    prefix: String,
    last_used: i64,
    unavailable: HashSet<i64>,
}

struct Options {
    sort: usize,
    grid: (i64, i64),
    use_footprint_location: bool,
    scope: String,
    selection: HashSet<Kiid>,
    exclude_locked: bool,
    excluded: Vec<String>,
    front: Side,
    back: Side,
}

struct Side {
    start: i64,
    prefix: String,
    remove_prefix: bool,
}

#[derive(Default)]
struct Run {
    prefixes: Vec<PrefixInfo>,
    changes: Vec<Change>,
    rows: Vec<Value>,
}

fn round_to_grid(coordinate: i32, grid: i64) -> i32 {
    let grid = if grid == 0 { MINGRID } else { grid };
    let coordinate = i64::from(coordinate);
    let rounder = coordinate % grid;
    let mut coordinate = coordinate - rounder;
    if rounder.abs() > grid / 2 {
        coordinate += if coordinate < 0 { -grid } else { grid };
    }
    coordinate as i32
}

fn compare(left: &Info, right: &Info, code: u8) -> Ordering {
    let (mut x0, mut x1, mut y0, mut y1) = (left.rounded.x, right.rounded.x, left.rounded.y, right.rounded.y);
    if code & SORT_Y_FIRST != 0 {
        std::mem::swap(&mut x0, &mut y0);
        std::mem::swap(&mut x1, &mut y1);
    }
    if code & DESCENDING_FIRST != 0 {
        std::mem::swap(&mut x0, &mut x1);
    }
    if code & DESCENDING_SECOND != 0 {
        std::mem::swap(&mut y0, &mut y1);
    }
    x0.cmp(&x1).then(y0.cmp(&y1))
}

fn reference_number(reference: &str) -> i64 {
    reference.find(|c: char| c.is_ascii_digit()).and_then(|first| reference[first..].parse::<i64>().ok()).unwrap_or(-1)
}

fn wildcard(text: &str, pattern: &str) -> bool {
    super::sch_find::wildcard_matches(&text.chars().collect::<Vec<_>>(), &pattern.chars().collect::<Vec<_>>())
}

fn coordinates(at: V2) -> String {
    let text = |value: i32| message_text_from_value(&PCB_IU_SCALE, EdaUnits::Mm, f64::from(value), true, EdaDataType::Distance);
    format!("{}, {}", text(at.x), text(at.y))
}

fn shown(reference: &str) -> &str {
    if reference.is_empty() { "unannotated footprint" } else { reference }
}

impl Run {
    fn report(&mut self, severity: &str, message: String) {
        self.rows.push(json!({ "severity": severity, "message": message }));
    }

    fn prefix_info(&mut self, prefix: &str, start: i64) -> usize {
        if let Some(at) = self.prefixes.iter().position(|info| info.prefix == prefix) {
            return at;
        }
        self.prefixes.push(PrefixInfo { prefix: prefix.to_owned(), last_used: (start - 1).max(0), unavailable: HashSet::new() });
        self.prefixes.len() - 1
    }

    fn log_footprints(&mut self, footprints: &[Info], use_footprint_location: bool) {
        let side = if footprints[0].front { "Front Footprints" } else { "Back Footprints" };
        let by = if use_footprint_location { "(sorted by footprint location)" } else { "(sorted by reference designator location)" };
        self.report("info", format!("{side} {by}"));
        for (index, footprint) in footprints.iter().enumerate() {
            self.report("info", format!("{} {} at {} (rounded to {})", index + 1, shown(&footprint.reference), coordinates(footprint.at), coordinates(footprint.rounded)));
        }
    }

    fn build_change_array(&mut self, footprints: &[Info], side: &Side, use_footprint_location: bool, bad: &mut Vec<Info>) {
        let have_prefix = !side.prefix.is_empty();
        let add_prefix = have_prefix && !side.remove_prefix;
        let remove_prefix = side.remove_prefix && have_prefix;
        self.log_footprints(footprints, use_footprint_location);
        if side.start != 0 {
            for info in &mut self.prefixes {
                info.last_used = side.start - 1;
            }
        }
        for footprint in footprints {
            let mut footprint = footprint.clone();
            let mut change = Change { uuid: footprint.uuid, new_reference: footprint.reference.clone(), old_reference: footprint.reference.clone(), action: footprint.action };
            if footprint.reference.is_empty() {
                footprint.action = Action::Empty;
            }
            if matches!(change.action, Action::Empty | Action::Invalid) {
                self.changes.push(change);
                bad.push(footprint);
                continue;
            }
            if change.action == Action::Update {
                let present = footprint.prefix.starts_with(&side.prefix);
                if add_prefix && !present {
                    footprint.prefix.insert_str(0, &side.prefix);
                }
                if remove_prefix && present {
                    footprint.prefix.replace_range(..side.prefix.len(), "");
                }
                let at = self.prefix_info(&footprint.prefix, side.start);
                let info = &mut self.prefixes[at];
                let mut number = info.last_used + 1;
                while info.unavailable.contains(&number) {
                    number += 1;
                }
                change.new_reference = format!("{}{number}", info.prefix);
                info.last_used = number;
            }
            self.changes.push(change);
        }
    }

    fn log_change_plan(&mut self, excluded: &[String]) {
        self.report("info", "Reference Designator Prefixes in Use".to_owned());
        let prefixes: Vec<&str> = self.prefixes.iter().map(|info| info.prefix.as_str()).collect();
        let lines: Vec<String> = prefixes.chunks(16).map(|chunk| chunk.join(" ")).collect();
        for line in lines {
            self.report("info", line);
        }
        if !excluded.is_empty() {
            self.report("info", format!("(Excluding {} from reannotation.)", excluded.join(" ")));
        }
        let lines: Vec<String> = self
            .changes
            .iter()
            .map(|change| {
                let old = shown(&change.old_reference);
                match change.action {
                    Action::Update => format!("{old} -> {}", if change.new_reference.is_empty() { "unannotated footprint" } else { &change.new_reference }),
                    Action::Empty => format!("{old}  (not updated)"),
                    Action::Invalid => format!("{old}  (unannotated; not updated)"),
                    Action::Exclude => format!("{old}  (excluded)"),
                }
            })
            .collect();
        for line in lines {
            self.report("action", line);
        }
    }
}

fn build_footprint_list(commit: &Commit, options: &Options, run: &mut Run, bad: &mut Vec<Info>) -> bool {
    let board = commit.design().pcb();
    let (mut front, mut back) = (Vec::new(), Vec::new());
    for footprint in &board.footprints {
        let at = if options.use_footprint_location { footprint.pos } else { footprint.field(FieldId::Reference).text.base.pos };
        let reference = footprint.reference().to_owned();
        let first_number = reference.find(|c: char| c.is_ascii_digit());
        let mut action = match (reference.is_empty(), first_number) {
            (true, _) => Action::Empty,
            (false, None) => Action::Invalid,
            (false, Some(_)) => Action::Update,
        };
        let prefix = reference[..first_number.unwrap_or(reference.len())].to_owned();
        for excluded in &options.excluded {
            if excluded.ends_with('*') {
                if wildcard(&reference, excluded) {
                    action = Action::Exclude;
                    break;
                }
            } else if *excluded == prefix {
                action = Action::Exclude;
                break;
            }
        }
        if footprint.locked && options.exclude_locked {
            action = Action::Exclude;
        } else if options.scope == "selection" {
            action = if options.selection.contains(&footprint.uuid) { Action::Update } else { Action::Exclude };
        } else if options.scope == "front" {
            action = if footprint.layer == F_CU { Action::Update } else { Action::Exclude };
        } else if options.scope == "back" {
            action = if footprint.layer == F_CU { Action::Exclude } else { Action::Update };
        }
        let info = Info {
            uuid: footprint.uuid,
            front: footprint.layer == F_CU,
            reference,
            prefix,
            fpid: if footprint.fpid.library.is_empty() || footprint.fpid.item.is_empty() { String::new() } else { footprint.fpid.format() },
            at,
            rounded: V2::new(round_to_grid(at.x, options.grid.0), round_to_grid(at.y, options.grid.1)),
            action,
        };
        if info.front { front.push(info) } else { back.push(info) }
    }
    let sort = options.sort.min(7);
    front.sort_by(|left, right| compare(left, right, FRONT_DIRECTIONS[sort]));
    back.sort_by(|left, right| compare(left, right, BACK_DIRECTIONS[sort]));

    for footprint in front.iter().chain(back.iter()).filter(|footprint| footprint.action == Action::Exclude) {
        let at = run.prefix_info(&footprint.prefix, 1);
        run.prefixes[at].unavailable.insert(reference_number(&footprint.reference));
    }
    if !front.is_empty() {
        run.build_change_array(&front, &options.front, options.use_footprint_location, bad);
    }
    if !back.is_empty() {
        run.build_change_array(&back, &options.back, options.use_footprint_location, bad);
    }
    run.changes.sort_by(|left, right| str_num_cmp(&left.old_reference, &right.old_reference).cmp(&0));
    run.log_change_plan(&options.excluded);

    let mut errors = 0;
    'scan: for i in 0..run.changes.len() {
        if !matches!(run.changes[i].action, Action::Empty | Action::Invalid) {
            for j in i + 1..run.changes.len() {
                if run.changes[i].new_reference == run.changes[j].new_reference {
                    let message = format!("Duplicate instances of {}", run.changes[j].new_reference);
                    run.report("error", message);
                    errors += 1;
                    if errors - 1 > MAXERROR {
                        run.report("error", "Aborted: too many errors".to_owned());
                        break;
                    }
                }
            }
        }
        if errors > MAXERROR {
            break 'scan;
        }
    }
    errors == 0
}

fn reannotate(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    commit.design().loaded_board()?;
    let scope = args.opt_text("scope").filter(|scope| !scope.is_empty()).unwrap_or("all").to_owned();
    if !["all", "front", "back", "selection"].contains(&scope.as_str()) {
        return Err(CommandError::argument("scope", "expected all, front, back or selection".to_string()));
    }
    let location = args.opt_text("location").filter(|location| !location.is_empty()).unwrap_or("footprint");
    if !["footprint", "reference"].contains(&location) {
        return Err(CommandError::argument("location", "expected footprint or reference".to_string()));
    }
    let side = |start: &str, prefix: &str, remove: &str| Side { start: args.opt_int(start).unwrap_or(1).max(0), prefix: args.opt_text(prefix).unwrap_or("").to_owned(), remove_prefix: args.bool(remove) };
    let options = Options {
        sort: args.opt_int("sort").unwrap_or(0).clamp(0, 7) as usize,
        grid: (args.opt_int("grid_x").unwrap_or(0), args.opt_int("grid_y").unwrap_or(0)),
        use_footprint_location: location == "footprint",
        scope,
        selection: args.opt_ids("selection").unwrap_or_default().iter().copied().collect(),
        exclude_locked: args.bool("exclude_locked"),
        excluded: args.opt_text("exclude_list").unwrap_or("").split(|c: char| c == ',' || c.is_whitespace()).filter(|token| !token.is_empty()).map(str::to_owned).collect(),
        front: side("front_start", "front_prefix", "remove_front_prefix"),
        back: side("back_start", "back_prefix", "remove_back_prefix"),
    };
    let mut run = Run::default();
    let mut bad = Vec::new();
    if !build_footprint_list(commit, &options, &mut run, &mut bad) {
        run.report("error", "The selected options gave errors. Change them and try again.".to_owned());
        commit.output(json!({ "report": run.rows, "applied": false }));
        return Ok(());
    }
    if !bad.is_empty() {
        run.report("warning", format!("The board has {} empty or invalid reference designations.", bad.len()));
        run.report("warning", "You may wish to run DRC with 'Test for parity between PCB and schematic' checked.".to_owned());
        for footprint in &bad {
            let fpid = if footprint.fpid.is_empty() { "unknown" } else { footprint.fpid.as_str() };
            run.report("warning", format!("    RefDes: {}; footprint: {fpid} at {} on PCB.", shown(&footprint.reference), coordinates(footprint.at)));
        }
        if !args.bool("accept_invalid") {
            run.report("error", "Reannotate anyway? Nothing is changed.".to_owned());
            commit.output(json!({ "report": run.rows, "applied": false }));
            return Ok(());
        }
    }
    if !args.bool("dry_run") {
        let ids: Vec<Kiid> = commit.design().pcb().footprints.iter().map(|footprint| footprint.uuid).collect();
        for id in ids {
            let change = run.changes.iter().find(|change| change.uuid == id).ok_or_else(|| CommandError::Refused("a footprint is not in the change list".to_string()))?;
            let renamed = change.new_reference.clone();
            commit.modify_changed(DocId::Board, id, |item| {
                if let Item::Board(BoardItem::Footprint(footprint)) = item {
                    for field in footprint.fields.iter_mut().filter(|field| field.id == FieldId::Reference) {
                        field.text.base.text = renamed.clone();
                    }
                }
            })?;
        }
        run.report("action", "Board reannotated".to_owned());
        run.report("warning", "PCB annotation changes should be synchronized with schematic using \"Update Schematic from PCB\".".to_owned());
    }
    commit.output(json!({ "report": run.rows, "applied": !args.bool("dry_run") }));
    Ok(())
}
