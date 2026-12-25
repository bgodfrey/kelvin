// Port of KiCad 10.0.8 eeschema/tools/sch_tool_base.h (SCH_TOOL_BASE::Increment) in the schematic editor, for labels
// and texts.

use crate::drawing_sheet::increment_string;
use crate::sch::label::LabelKind;
use crate::sch::screen::SchItem;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::Item;
use super::CommandError;

pub(super) const TEXT_INCREMENT: CommandDef = CommandDef {
    name: "text.increment",
    effects: &[],
    title: "Increment labels and texts",
    description: "Steps a number or a letter run in the text of labels and texts, as KiCad's Increment commands do: \
                  the rightmost such part (primary) or the one left of it (secondary) changes by `delta`, carrying \
                  within its kind (9 to 10, Z to AA) and keeping leading zeros. An item whose part is missing or \
                  would go below 0 or A keeps its text. Items other than local, global, and hierarchical labels and \
                  texts are ignored; the others must all be of one kind.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The labels or texts.").required(),
        ArgDef::new("delta", ArgKind::Integer, "The step, negative to decrement.").default("1"),
        ArgDef::new("part", ArgKind::Text, "Which part steps.").values(&["primary", "secondary"]).default("\"primary\""),
    ],
    kicad_actions: &[
        "eeschema.Interactive.increment",
        "eeschema.Interactive.incrementPrimary",
        "eeschema.Interactive.decrementPrimary",
        "eeschema.Interactive.incrementSecondary",
        "eeschema.Interactive.decrementSecondary",
    ],
    run: text_increment,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Incrementable {
    Label(LabelKind),
    Text,
}

fn incrementable(item: &SchItem) -> Option<Incrementable> {
    match item {
        SchItem::Label(label) if label.kind != LabelKind::Directive => Some(Incrementable::Label(label.kind)),
        SchItem::Text(_) => Some(Incrementable::Text),
        _ => None,
    }
}

fn text_increment(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let delta = i32::try_from(args.int("delta")).map_err(|_| CommandError::argument("delta", "the step is too large".to_string()))?;
    let index = usize::from(args.text("part") == "secondary");
    let mut selection = Vec::new();
    for &id in args.ids("ids") {
        let doc = commit.find(id)?;
        let found = commit.design().sch_item(doc, id);
        let Some(item) = found else { continue };
        let Some(kind) = incrementable(item) else { continue };
        let text = match item {
            SchItem::Label(label) => &label.text.text,
            SchItem::Text(text) => &text.text.text,
            _ => unreachable!("incrementable admits labels and texts only"),
        };
        selection.push((doc, id, kind, increment_string(text, delta, index)));
    }
    if selection.windows(2).any(|pair| pair[0].2 != pair[1].2) {
        return Err(CommandError::Refused("the labels and texts are not all of one kind".to_string()));
    }
    for (doc, id, _, next) in selection {
        let Some(next) = next else { continue };
        commit.modify(doc, id, |item| match item {
            Item::Sch(SchItem::Label(label)) => label.text.text = next,
            Item::Sch(SchItem::Text(text)) => text.text.text = next,
            _ => {}
        })?;
    }
    Ok(())
}
