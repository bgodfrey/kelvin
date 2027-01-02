// Port of KiCad 10.0.8 pcbnew/tools/generator_tool.cpp (RegenerateAllOfType, RegenerateSelected and GenEditAction),
// of the lone-generator branch of EDIT_TOOL::doMoveSelection in pcbnew/tools/edit_tool_move_fct.cpp, of the table
// of pcbnew/dialogs/dialog_generators.cpp (DIALOG_GENERATORS::RebuildModels, PCB_TUNING_PATTERN::GetRowData), and of
// the clicks of DRAWING_TOOL::PlaceTuningPattern in pcbnew/generators/pcb_tuning_pattern.cpp.

use crate::core::ReadScope;
use std::collections::BTreeMap;

use serde_json::{json, Value as Json};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::libeval::units::{EdaDataType, EdaUnits, PCB_IU_SCALE};
use crate::pcb::generator::{TuningMode, TuningPattern, TuningStatus};
use crate::pcb::track::BoardTrack;
use crate::properties::units::message_text_from_value;
use crate::router::pcb_tuning_pattern::{self, regenerate, PatternChange, PatternEdit, PlaceOptions, Regenerated};

use super::queries::QueryDef;
use super::{CommandError, Engine};
use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item, RulesText};
use super::pcb_align::refuse_locked;
use super::pcb_item::BoardItem;
use super::pcb_route::point;

pub(super) const REGENERATE: CommandDef = CommandDef {
    name: "board.regenerate_generators",
    effects: &[],
    title: "Rebuild tuning patterns",
    description: "Rebuilds the tracks of tuning patterns, as KiCad's Rebuild All Generators and Rebuild Selected \
                  Generators do: the line of each pattern goes back to the pattern's base line, and the meander \
                  placer tunes it again between the pattern's ends, to the target of the net's length or skew rule \
                  unless the pattern overrides the rules. The tracks within the pattern's outline become its members. \
                  Without ids, every generator of the board is rebuilt in board order. The output gives each \
                  generator's tuning status and tuned length in nanometres. A pattern without valid base lines gets \
                  them from the tracks at its ends first. A pattern that tunes in the time domain is rebuilt when its layer has a delay for its net class, and refused with the reason otherwise.",
    args: &[ArgDef::new("ids", ArgKind::Ids, "The generators to rebuild, in order (KiCad's selection order); without it, all of them.")],
    kicad_actions: &["pcbnew.Generator.showManager", "pcbnew.Generator.regenerateAll", "pcbnew.Generator.regenerateAllTuning", "pcbnew.Generator.regenerateSelected"],
    run: regenerate_generators,
};

pub(super) const MOVE: CommandDef = CommandDef {
    name: "board.move_tuning_pattern",
    effects: &[],
    title: "Move a tuning pattern",
    description: "Moves one tuning pattern by an offset, as KiCad's Move tool does with a lone pattern: the pattern's \
                  ends move, its tracks and base lines stay, and the router tunes the line again between the moved \
                  ends, so that the pattern slides along its line. A locked pattern makes KiCad move nothing, and \
                  the command is refused. A time-domain pattern is rebuilt when its layer has a delay for its net class, and refused with the reason otherwise. \
                  board_item.move_exact moves a pattern with its tracks. The output gives the pattern's tuning \
                  status and tuned length in nanometres.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The tuning pattern.").required(),
        ArgDef::new("dx", ArgKind::Integer, "The offset to the right, in nanometres.").default("0"),
        ArgDef::new("dy", ArgKind::Integer, "The offset down, in nanometres.").default("0"),
    ],
    kicad_actions: &["pcbnew.Generator.genStartEdit", "pcbnew.Generator.genUpdateEdit", "pcbnew.Generator.genFinishEdit"],
    run: move_tuning_pattern,
};

pub(super) const EDIT: CommandDef = CommandDef {
    name: "board.edit_tuning_pattern",
    effects: &[],
    title: "Edit a tuning pattern",
    description: "Edits the settings of one tuning pattern and tunes it again, as the OK of KiCad's Tuning Pattern                   Properties does. Omitted settings keep the pattern's values. A target argument is allowed when the                   pattern already overrides the custom rules or when this call sets override_custom_rules true. A                   locked pattern is refused. A time-domain pattern is rebuilt when its layer has a delay for its net                   class, and refused with the reason otherwise; then nothing on the board changes. The output gives                   the pattern's tuning status and tuned length in nanometres, with the tuned delay in picoseconds for                   a time-domain pattern.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The tuning pattern.").required(),
        ArgDef::new("min_amplitude", ArgKind::Integer, "Least meander amplitude in nanometres, not above max_amplitude. Omit to keep the pattern's value."),
        ArgDef::new("max_amplitude", ArgKind::Integer, "Greatest meander amplitude in nanometres. Omit to keep the pattern's value."),
        ArgDef::new("spacing", ArgKind::Integer, "Spacing between meanders in nanometres. Omit to keep the pattern's value."),
        ArgDef::new("corner_style", ArgKind::Text, "Corner style of a meander. Omit to keep the pattern's value.").values(&["chamfer", "round"]),
        ArgDef::new("corner_radius_percentage", ArgKind::Integer, "Corner radius in percent, clamped to 0 to 100. Omit to keep the pattern's value."),
        ArgDef::new("single_sided", ArgKind::Bool, "Put the meanders on one side only. Omit to keep the pattern's value."),
        ArgDef::new("override_custom_rules", ArgKind::Bool, "True takes your target in place of the net's length rule. Omit to keep the pattern's value."),
        ArgDef::new("target_length", ArgKind::Integer, "Target length in nanometres; needs override_custom_rules unless the pattern already overrides the rules. Omit to keep the pattern's value."),
        ArgDef::new("time_domain", ArgKind::Bool, "Tune delay instead of length. Omit to keep the pattern's value."),
        ArgDef::new("target_delay", ArgKind::Integer, "Target delay in picoseconds, 0 to 2147; needs override_custom_rules unless the pattern already overrides the rules. Omit to keep the pattern's value."),
        ArgDef::new("target_skew", ArgKind::Integer, "Target skew in nanometres; needs override_custom_rules unless the pattern already overrides the rules. Omit to keep the pattern's value."),
        ArgDef::new("target_skew_delay", ArgKind::Integer, "Target skew in picoseconds, 0 to 2147; needs override_custom_rules unless the pattern already overrides the rules. Omit to keep the pattern's value."),
    ],
    kicad_actions: &[],
    run: edit_tuning_pattern,
};

pub(super) const PLACE: CommandDef = CommandDef {
    name: "board.place_tuning_pattern",
    effects: &[],
    title: "Tune a track",
    description: "Places a tuning pattern on a track, as KiCad's length tuning tools do with a first click on the \
                  track at `at` and a second click at `to`. The pattern starts at the track's point nearest to `at`, \
                  its base line runs along the track's line to the point nearest to `to`, and its meanders go to the \
                  side of the line that `to` lies on. The router tunes the line between the ends to the target of \
                  the net's length rule (the skew rule in diff_pair_skew mode), with the board's tuning pattern \
                  defaults for the mode; a pair mode tunes the track's net with its coupled net. The tracks within \
                  the pattern's outline become its members. A track inside a tuning pattern is refused. A time-domain pattern is rebuilt when \
                  its layer has a delay for its net class, and refused with the reason otherwise. The output gives the new pattern's id, tuning status and \
                  tuned length in nanometres. Example: {\"track\":\"<track id>\",\"at\":[100000000,80000000],\"to\":[110000000,81000000]}.",
    args: &[
        ArgDef::new("track", ArgKind::Id, "The track or arc to tune.").required(),
        ArgDef::new("at", ArgKind::Point, "The first click [x, y] in nanometres, at or near the track.").required(),
        ArgDef::new("to", ArgKind::Point, "The second click [x, y] in nanometres: it sets the pattern end and side.").required(),
        ArgDef::new("mode", ArgKind::Text, "The tuning mode.")
            .values(&["single", "diff_pair", "diff_pair_skew"])
            .default("\"single\""),
        ArgDef::new("spacing_steps", ArgKind::Integer, "Key presses of Increase Spacing (positive) or Decrease Spacing (negative) before the second click.").default("0"),
        ArgDef::new("amplitude_steps", ArgKind::Integer, "Key presses of Increase Amplitude (positive) or Decrease Amplitude (negative) before the second click.").default("0"),
        ArgDef::new("min_amplitude", ArgKind::Integer, "Least meander amplitude in nanometres, not above max_amplitude. Omit to use the board's tuning defaults for the mode."),
        ArgDef::new("max_amplitude", ArgKind::Integer, "Greatest meander amplitude in nanometres. Omit to use the board's tuning defaults for the mode."),
        ArgDef::new("spacing", ArgKind::Integer, "Spacing between meanders in nanometres. Omit to use the board's tuning defaults for the mode."),
        ArgDef::new("corner_style", ArgKind::Text, "Corner style of a meander. Omit to use the board's tuning defaults for the mode.").values(&["chamfer", "round"]),
        ArgDef::new("corner_radius_percentage", ArgKind::Integer, "Corner radius in percent, clamped to 0 to 100. Omit to use the board's tuning defaults for the mode."),
        ArgDef::new("single_sided", ArgKind::Bool, "Put the meanders on one side only. Omit to use the board's tuning defaults for the mode."),
        ArgDef::new("override_custom_rules", ArgKind::Bool, "True takes your target in place of the net's length rule; required by every target_ argument. Omit for false."),
        ArgDef::new("target_length", ArgKind::Integer, "Target length in nanometres; needs override_custom_rules. Omit to use the rule."),
        ArgDef::new("time_domain", ArgKind::Bool, "Tune delay instead of length. Omit to use the board's tuning defaults for the mode."),
        ArgDef::new("target_delay", ArgKind::Integer, "Target delay in picoseconds, 0 to 2147; needs override_custom_rules. Omit to use the rule."),
        ArgDef::new("target_skew", ArgKind::Integer, "Target skew in nanometres; needs override_custom_rules. Omit to use the rule."),
        ArgDef::new("target_skew_delay", ArgKind::Integer, "Target skew in picoseconds, 0 to 2147; needs override_custom_rules. Omit to use the rule."),
    ],
    kicad_actions: &[
        "pcbnew.LengthTuner.TuneSingleTrack",
        "pcbnew.LengthTuner.TuneDiffPair",
        "pcbnew.LengthTuner.TuneDiffPairSkew",
        "pcbnew.lengthTuner.SpacingIncrease",
        "pcbnew.lengthTuner.SpacingDecrease",
        "pcbnew.lengthTuner.AmplIncrease",
        "pcbnew.lengthTuner.AmplDecrease",
        "pcbnew.LengthTuner.Settings",
    ],
    run: place_tuning_pattern,
};

fn router_settings(commit: &Commit) -> (Option<RulesText>, bool) {
    let use_connected_track_width =
        commit.project().and_then(|p| p.local_settings.as_ref()).is_none_or(|settings| settings.board().auto_track_width);
    (Some(commit.design().rules_source().to_owned()), use_connected_track_width)
}

fn is_generator(commit: &Commit, id: Kiid) -> bool {
    commit.design().pcb().generators.iter().any(|generator| generator.uuid == id)
}

fn run_edit(commit: &mut Commit, uuid: Kiid, edit: PatternEdit) -> Result<Json, CommandError> {
    let (rules, use_connected_track_width) = router_settings(commit);
    let board = commit.design().pcb();
    let generator = board.generators.iter().find(|generator| generator.uuid == uuid).expect("the generator is on the board");
    let project_file = commit.project().map(|p| &p.file);
    let regenerated = regenerate(board, project_file, rules.as_ref(), use_connected_track_width, generator, edit)
        .map_err(|reason| CommandError::Refused(format!("generator {uuid}: {reason}")))?;

    let entry = tuning_entry(uuid, &regenerated.generator.pattern, regenerated.delay);
    stage_edited(commit, regenerated)?;
    Ok(entry)
}

pub(super) fn stage_edited(commit: &mut Commit, edited: Regenerated) -> Result<(), CommandError> {
    let members = stage_changes(commit, edited.changes)?;
    let pattern = edited.generator.pattern;
    commit.modify(DocId::Board, edited.generator.uuid, |slot| {
        if let Item::Board(BoardItem::Generator(generator)) = slot {
            generator.pattern = pattern;
            generator.members.extend(members);
        }
    })
}

pub(super) fn stage_placed(commit: &mut Commit, placed: Regenerated) -> Result<(), CommandError> {
    let mut generator = placed.generator;
    generator.members = stage_changes(commit, placed.changes)?;
    commit.add(DocId::Board, Item::Board(BoardItem::Generator(generator)))
}

fn stage_changes(commit: &mut Commit, changes: Vec<PatternChange>) -> Result<Vec<Kiid>, CommandError> {
    let mut members = Vec::new();
    for change in changes {
        match change {
            PatternChange::Remove(id) => commit.remove(DocId::Board, id)?,
            PatternChange::Add { item, member } => {
                let id = item.uuid();
                commit.add(DocId::Board, Item::Board(BoardItem::Track(item)))?;
                if member {
                    members.push(id);
                }
            }
        }
    }
    Ok(members)
}

fn tuning_entry(uuid: Kiid, pattern: &TuningPattern, delay: Option<i64>) -> Json {
    let status = match pattern.status {
        TuningStatus::TooLong => "too_long",
        TuningStatus::TooShort => "too_short",
        TuningStatus::Tuned => "tuned",
    };
    let mut entry = json!({ "id": uuid, "status": status, "tuning_length": pattern.tuning_length });
    if pattern.is_time_domain && let Some(delay) = delay {
        entry["delay_ps"] = json!((delay as f64 / 1000.0).round() / 1000.0);
    }
    entry
}

fn regenerate_generators(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let ids: Vec<Kiid> = match args.opt_ids("ids") {
        Some(ids) => {
            if let Some(id) = ids.iter().find(|id| !is_generator(commit, **id)) {
                return Err(CommandError::argument("ids", format!("{id} is not a generator of the board")));
            }
            ids.to_vec()
        }
        None => commit.design().pcb().generators.iter().map(|generator| generator.uuid).collect(),
    };

    let mut report = Vec::new();
    for uuid in ids {
        report.push(run_edit(commit, uuid, PatternEdit::Rebuild)?);
    }

    commit.output(json!({ "generators": report }));
    Ok(())
}

fn move_tuning_pattern(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    if !is_generator(commit, id) {
        return Err(CommandError::argument("id", format!("{id} is not a generator of the board")));
    }
    refuse_locked(commit, &[id])?;
    let movement = commit.design().offset(DocId::Board, args.int("dx"), args.int("dy"))?;
    let entry = run_edit(commit, id, PatternEdit::Move(movement))?;
    commit.output(entry);
    Ok(())
}

pub(super) fn move_point(commit: &mut Commit, id: Kiid, index: usize, to: V2) -> Result<(), CommandError> {
    let entry = run_edit(commit, id, PatternEdit::MovePoint { index, to })?;
    commit.output(entry);
    Ok(())
}

fn edit_tuning_pattern(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    if !is_generator(commit, id) {
        return Err(CommandError::argument("id", format!("{id} is not a generator of the board")));
    }
    refuse_locked(commit, &[id])?;
    let pattern = &commit.design().pcb().generators.iter().find(|generator| generator.uuid == id).expect("the generator is on the board").pattern;
    let options = tuning_options(args, pattern.override_custom_rules)?;
    let least = options.min_amplitude.unwrap_or(pattern.min_amplitude);
    let greatest = options.max_amplitude.unwrap_or(pattern.max_amplitude);
    if least > greatest {
        return Err(CommandError::bad_argument("min_amplitude", "The least amplitude is more than the greatest."));
    }
    let entry = run_edit(commit, id, PatternEdit::Edit(Box::new(options)))?;
    commit.output(entry);
    Ok(())
}

pub(super) fn remove_generators(commit: &mut Commit, ids: &[Kiid]) -> Result<(), CommandError> {
    let (rules, use_connected_track_width) = router_settings(commit);

    for &uuid in ids {
        let board = commit.design().pcb();
        let generator = board.generators.iter().find(|generator| generator.uuid == uuid).expect("the generator is on the board");
        let project_file = commit.project().map(|p| &p.file);
        let changes = pcb_tuning_pattern::remove(board, project_file, rules.as_ref(), use_connected_track_width, generator)
            .map_err(|reason| CommandError::Refused(format!("generator {uuid}: {reason}")))?;

        commit.remove(DocId::Board, uuid)?;
        stage_changes(commit, changes)?;
    }

    Ok(())
}

fn tuning_options(args: &Args, already_overrides: bool) -> Result<PlaceOptions, CommandError> {
    let length = |name: &str| -> Result<Option<i32>, CommandError> {
        args.opt_int(name)
            .map(|value| i32::try_from(value).ok().filter(|&v| v >= 0).ok_or_else(|| CommandError::argument(name, format!("{value} is not a length"))))
            .transpose()
    };
    let delay = |name: &str| -> Result<Option<i32>, CommandError> {
        args.opt_int(name)
            .map(|value| {
                value.checked_mul(1_000_000).and_then(|femtoseconds| i32::try_from(femtoseconds).ok()).filter(|&v| v >= 0).ok_or_else(|| CommandError::argument(name, format!("{value} ps is not a delay from 0 to 2,147")))
            })
            .transpose()
    };
    let options = PlaceOptions {
        spacing_steps: args.opt_int("spacing_steps").unwrap_or(0).clamp(-1000, 1000) as i32,
        amplitude_steps: args.opt_int("amplitude_steps").unwrap_or(0).clamp(-1000, 1000) as i32,
        min_amplitude: length("min_amplitude")?,
        max_amplitude: length("max_amplitude")?,
        spacing: length("spacing")?,
        rounded: args.opt_text("corner_style").map(|style| style == "round"),
        corner_radius_percentage: args.opt_int("corner_radius_percentage").map(|value| value.clamp(0, 100) as i32),
        single_sided: args.opt_bool("single_sided"),
        override_custom_rules: args.opt_bool("override_custom_rules"),
        target_length: args.opt_int("target_length"),
        time_domain: args.opt_bool("time_domain"),
        target_delay: delay("target_delay")?.map(i64::from),
        target_skew: length("target_skew")?,
        target_skew_delay: delay("target_skew_delay")?,
    };
    for (name, given) in [
        ("target_length", options.target_length.is_some()),
        ("target_delay", options.target_delay.is_some()),
        ("target_skew", options.target_skew.is_some()),
        ("target_skew_delay", options.target_skew_delay.is_some()),
    ] {
        if given && options.override_custom_rules != Some(true) && !already_overrides {
            return Err(CommandError::argument(name, format!("A {} needs override_custom_rules.", name.replace('_', " "))));
        }
    }
    if options.min_amplitude.zip(options.max_amplitude).is_some_and(|(least, greatest)| least > greatest) {
        return Err(CommandError::bad_argument("min_amplitude", "The least amplitude is more than the greatest."));
    }
    Ok(options)
}

fn place_tuning_pattern(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("track");
    let (at, to) = (point(args, "at")?, point(args, "to")?);
    let mode = match args.text("mode") {
        "diff_pair" => TuningMode::DiffPair,
        "diff_pair_skew" => TuningMode::DiffPairSkew,
        _ => TuningMode::Single,
    };
    let options = tuning_options(args, false)?;
    let (rules, use_connected_track_width) = router_settings(commit);
    let board = commit.design().pcb();
    let picked = board.tracks.iter().find_map(|track| match track {
        BoardTrack::Track(track) if track.uuid == id => Some(track),
        _ => None,
    });
    let Some(picked) = picked else {
        return Err(CommandError::argument("track", format!("{id} is not a track or arc of the board")));
    };
    if board.generators.iter().any(|generator| generator.members.contains(&id)) {
        return Err(CommandError::Refused("Unable to tune segments inside other tuning patterns.".to_string()));
    }

    let project_file = commit.project().map(|p| &p.file);
    let placed = pcb_tuning_pattern::place(
        board,
        project_file,
        rules.as_ref(),
        use_connected_track_width,
        picked,
        mode,
        at,
        to,
        &options,
    )
        .map_err(|reason| CommandError::Refused(format!("the tuning pattern: {reason}")))?;

    commit.output(tuning_entry(placed.generator.uuid, &placed.generator.pattern, placed.delay));
    stage_placed(commit, placed)
}

pub(super) const GENERATORS: QueryDef = QueryDef {
    name: "board.generators",
    effects: &[],
    scope: ReadScope::Board,
    title: "Generators",
    description: "The board's generators as KiCad's Generators Manager lists them: one table for each generator name, \
                  in name order, with one row for each generator in uuid order. A tuning pattern's row gives the net \
                  of its last tuning and the tuning text, the tuned length in millimetres (picoseconds in the time \
                  domain) and the status; the text is empty when the file gave no tuned length. \
                  board.regenerate_generators does what the dialog's rebuild buttons do.",
    args: &[],
    run: generators,
};

fn tuning_info(pattern: &TuningPattern) -> String {
    if pattern.tuning_length == 0 {
        return String::new();
    }
    let status = match pattern.status {
        TuningStatus::TooLong => "too long",
        TuningStatus::TooShort => "too short",
        TuningStatus::Tuned => "tuned",
    };
    let units = if pattern.is_time_domain { EdaUnits::Ps } else { EdaUnits::Mm };
    let length = message_text_from_value(&PCB_IU_SCALE, units, pattern.tuning_length as f64, true, EdaDataType::Distance);
    format!("{length} ({status})")
}

fn generators(engine: &Engine, _: &Args) -> Result<Json, CommandError> {
    let design = engine.design();
    design.open_connectivity()?;
    let mut tables: BTreeMap<&str, BTreeMap<Kiid, Json>> = BTreeMap::new();
    for generator in &design.pcb().generators {
        let row = json!({
            "id": generator.uuid,
            "net": generator.pattern.last_net_name,
            "tuning": tuning_info(&generator.pattern),
        });
        tables.entry(generator.name.as_str()).or_default().insert(generator.uuid, row);
    }
    let tables: Vec<Json> =
        tables.into_iter().map(|(name, rows)| json!({ "name": name, "rows": rows.into_values().collect::<Vec<_>>() })).collect();
    Ok(json!({ "tables": tables }))
}
