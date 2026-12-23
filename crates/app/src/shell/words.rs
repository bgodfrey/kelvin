use kelvin_engine::core::CommandError;
use kelvin_engine::core::design::Design;
use kelvin_engine::kiid::Kiid;

use super::State;
use super::model::ComponentEntry;

pub(crate) const NOTHING_CHANGED: &str = "Nothing changed: the design was already up to date.";

const REPORTS_NO_OP: [&str; 9] = [
    "schematic.annotate",
    "board.update_from_schematic",
    "schematic.update_from_board",
    "zone.fill",
    "board.cleanup_tracks_and_vias",
    "board.optimize_tracks",
    "board.cleanup_graphics",
    "footprint.cleanup_graphics",
    "sheet.cleanup_pins",
];

const ANSWERED_IN_PLACE: [&str; 33] = [
    "zone.merge_filled",
    "board.add_",
    "board_item.",
    "footprint_item.",
    "item.",
    "wire.",
    "bus.",
    "bus_entry.",
    "junction.",
    "no_connect.",
    "label.",
    "line.",
    "shape.",
    "text.",
    "text_box.",
    "table.",
    "image.",
    "rule_area.",
    "sheet_pin.",
    "symbol.place",
    "symbol.add_power_flag",
    "symbol.set_footprint_defaults",
    "board.tidy_silkscreen",
    "design_block.place",
    "sheet.add",
    "clipboard.paste",
    "circuit.paste",
    "lib_item.paste",
    "lib_item.duplicate",
    "zone.duplicate",
    "footprint.paste",
    "footprint.duplicate",
    "lib_symbol.duplicate",
];

pub(crate) fn answers_in_place(command: &str) -> bool {
    !matches!(command, "item.move_to_sheet") && !command.ends_with(".delete") && !command.contains("autoplace") && ANSWERED_IN_PLACE.iter().any(|prefix| command.starts_with(prefix))
}

pub(crate) fn no_op_title(command: &str) -> Option<&'static str> {
    REPORTS_NO_OP.contains(&command).then(|| kelvin_engine::core::commands::find_command(command).map(|def| def.title)).flatten()
}

pub(crate) struct Names<'a> {
    pub components: &'a [ComponentEntry],
    pub design: Option<&'a Design>,
}

impl Names<'_> {
    pub(crate) fn reference(&self, id: Kiid) -> Option<String> {
        if let Some(component) = self.components.iter().find(|c| c.footprint_id == Some(id) || c.symbols.iter().any(|r| r.id == id)) {
            return Some(component.reference.clone());
        }
        let (_, board) = self.design?.board.as_ref()?;
        board.footprints.iter().find(|footprint| footprint.uuid == id).map(|footprint| footprint.reference().to_owned())
    }

    fn parent(&self, id: Kiid) -> Option<Kiid> {
        match self.design?.find_one(id) {
            Err(CommandError::InsideItem { parent, .. }) => Some(parent),
            _ => None,
        }
    }

    fn of(&self, id: Kiid) -> String {
        if let Some(reference) = self.reference(id) {
            return reference;
        }
        match self.parent(id).and_then(|parent| self.reference(parent)) {
            Some(reference) => format!("an item of {reference}"),
            None => "the item".to_owned(),
        }
    }
}

impl State {
    pub(crate) fn names(&self) -> Names<'_> {
        Names { components: &self.doc.components, design: self.engine.as_ref().map(|engine| engine.design()) }
    }

    pub(crate) fn command_error_words(&self, command: &str, error: &CommandError) -> String {
        eprintln!("kelvin: {command} refused: {error}");
        match error {
            CommandError::Internal(_) => format!("{command} hit an internal error and was undone. Nothing changed. The details are in the log."),
            _ => command_error(&self.names(), error),
        }
    }

    pub(crate) fn refusal_words(&self, message: impl std::fmt::Display) -> String {
        let message = message.to_string();
        eprintln!("kelvin: refused: {message}");
        refusal(&self.names(), &message)
    }

    pub(crate) fn show_save_failed(&mut self, error: &str) {
        eprintln!("kelvin: save failed: {error}");
        super::confirm::display_save_error(self, &save_failure(error, false));
    }
}

pub(crate) fn command_error(names: &Names, error: &CommandError) -> String {
    match error {
        CommandError::UnknownCommand(_) => "Kelvin cannot do this yet.".to_owned(),
        CommandError::Argument { reason, .. } => sentence(&clean(names, reason)),
        CommandError::Arguments(_) => command_error(names, &error.clone().leading()),
        CommandError::UnknownDocument(_) => "The document of this item is not open. Open the project again.".to_owned(),
        CommandError::UnknownItem(_) => "The item is no longer in the design. Select it again.".to_owned(),
        CommandError::InsideItem { parent, .. } => {
            let parent = names.reference(*parent).unwrap_or_else(|| "its parent".to_owned());
            format!("This item is part of {parent}. Select {parent} to change it.")
        }
        CommandError::AmbiguousItem(_) | CommandError::DuplicateItem(_) => "Two items in the design share one ID. Run Repair Board, then try again.".to_owned(),
        CommandError::Text(_) => "The text is not a KiCad item, so nothing changed.".to_owned(),
        CommandError::Refused(message) => sentence(&clean(names, message)),
        CommandError::UnknownProperty(name) => format!("This item has no property \u{201c}{name}\u{201d}."),
        CommandError::ReadOnlyProperty(name) => format!("\u{201c}{name}\u{201d} cannot be changed."),
        CommandError::PropertyNotAvailable(name) => format!("\u{201c}{name}\u{201d} does not apply to this item now."),
        CommandError::PropertyOutOfRange { name, reason } => format!("{name}: {}", sentence(&clean(names, reason))),
        CommandError::Interrupted => "The run was stopped, so nothing changed.".to_owned(),
        CommandError::Internal(_) => "The command hit an internal error and was undone. Nothing changed. The details are in the log.".to_owned(),
    }
}

pub(crate) fn refusal(names: &Names, message: &str) -> String {
    sentence(&clean(names, message))
}

pub(crate) fn field_note(names: &Names, message: &str) -> String {
    let note = clean(names, message);
    if message.trim_end().ends_with('.') { format!("{note}.") } else { note }
}

const BACKUP_FAILED: &str = "Kelvin could not write its backup";

pub(super) fn io_reason(reason: &str) -> String {
    if reason.starts_with(BACKUP_FAILED) {
        return reason.trim_end_matches('.').to_owned();
    }
    let reason = reason.split(" (os error").next().unwrap_or(reason).trim().trim_end_matches('.');
    let lower = reason.to_lowercase();
    let plain = if lower.contains("access is denied") || lower.contains("permission denied") || lower.contains("read-only") {
        "the file or its folder is read-only, or another program holds the file"
    } else if lower.contains("not enough space") || lower.contains("no space") || lower.contains("disk is full") {
        "the disk is full"
    } else if lower.contains("cannot find the path") || lower.contains("no such file or directory") {
        "the folder does not exist"
    } else if lower.contains("being used by another process") {
        "another program holds the file"
    } else {
        return reason.to_owned();
    };
    plain.to_owned()
}

pub(crate) fn save_failure(error: &str, save_as: bool) -> String {
    let (file, reason) = match error.split_once(": ") {
        Some((path, reason)) => (std::path::Path::new(path).file_name().map_or_else(|| path.to_owned(), |name| name.to_string_lossy().into_owned()), io_reason(reason)),
        None => ("The file".to_owned(), io_reason(error)),
    };
    let next = if save_as { " Save it to another folder with Save As\u{2026}" } else { "" };
    format!("{file} was not saved: {reason}.{next}")
}

fn is_uuid(word: &str) -> bool {
    word.len() == 36 && word.char_indices().all(|(i, c)| if matches!(i, 8 | 13 | 18 | 23) { c == '-' } else { c.is_ascii_hexdigit() })
}

fn is_engine_name(word: &str) -> bool {
    let word = word.trim_matches(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'));
    word.contains('.') && (kelvin_engine::core::commands::find_command(word).is_some() || kelvin_engine::core::find_query(word).is_some())
}

fn with_names(names: &Names, clause: &str) -> String {
    let mut out = String::with_capacity(clause.len());
    let mut rest = clause;
    while !rest.is_empty() {
        let start = rest.find(|c: char| c.is_ascii_hexdigit()).unwrap_or(rest.len());
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest.find(|c: char| !(c.is_ascii_hexdigit() || c == '-')).unwrap_or(rest.len());
        let word = &rest[..end];
        match Kiid::parse(word).filter(|_| is_uuid(word)) {
            Some(id) => out.push_str(&names.of(id)),
            None => out.push_str(word),
        }
        rest = &rest[end..];
    }
    out
}

fn not_yet(clause: &str) -> String {
    let Some(what) = clause.strip_suffix(" is not ported").or_else(|| clause.strip_suffix(" are not ported")) else { return clause.to_owned() };
    match what.rsplit_once(": ") {
        Some((who, what)) if who != "the item" => format!("Kelvin cannot do this yet for {who}: {what}"),
        Some((_, what)) => format!("Kelvin cannot do this yet: {what}"),
        None => format!("Kelvin cannot do this yet: {what}"),
    }
}

fn clean(names: &Names, message: &str) -> String {
    let message = message.split_once(") failed: ").filter(|(step, _)| step.starts_with("Step ")).map_or(message, |(_, reason)| reason);
    let message = message.trim().trim_end_matches('.');
    let clauses: Vec<&str> = message.split("; ").collect();
    let kept: Vec<String> = clauses.iter().filter(|clause| !clause.split_whitespace().any(is_engine_name)).map(|clause| not_yet(&with_names(names, clause))).collect();
    if kept.is_empty() {
        return "Kelvin cannot do this yet. Use the board tools instead.".to_owned();
    }
    kept.join("; ")
}

fn sentence(text: &str) -> String {
    let text = text.trim();
    let mut chars = text.chars();
    let Some(first) = chars.next() else { return String::new() };
    let mut out: String = first.to_uppercase().chain(chars).collect();
    if !out.ends_with(['.', '?', '!']) {
        out.push('.');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    

    #[test]
    fn a_save_failure_names_the_file_and_the_cause_and_points_to_save_as() {
        let denied = if cfg!(windows) { r"C:\work\amp\amp.kicad_pcb: Access is denied. (os error 5)" } else { "/work/amp/amp.kicad_pcb: Permission denied (os error 13)" };
        let words = save_failure(denied, true);
        assert_eq!(words, "amp.kicad_pcb was not saved: the file or its folder is read-only, or another program holds the file. Save it to another folder with Save As\u{2026}");
        assert_eq!(save_failure("D:/x/lib.pretty/R.kicad_mod: There is not enough space on the disk. (os error 112)", false), "R.kicad_mod was not saved: the disk is full.");
        let backup = "/work/amp/amp.kicad_pro: Kelvin could not write its backup into /work/amp/amp-backups (permission denied). Save again to save without a backup";
        assert_eq!(save_failure(backup, false), "amp.kicad_pro was not saved: Kelvin could not write its backup into /work/amp/amp-backups (permission denied). Save again to save without a backup.", "the way out is not replaced by the plain permission words");
    }

}
