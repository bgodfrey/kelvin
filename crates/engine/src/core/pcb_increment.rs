// Port of KiCad 10.0.8 pcbnew/tools/edit_tool.cpp (EDIT_TOOL::Increment) for the board editor, where only texts step.

use serde_json::json;

use crate::drawing_sheet::increment_string;
use crate::kiid::Kiid;
use crate::pcb::item::Drawing;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::Design;
use super::pcb_item::BoardRef;
use super::pcb_property::{get_property, set_property};
use super::pcb_transform::FlipContext;
use super::CommandError;

pub(super) const TEXT_INCREMENT: CommandDef = CommandDef {
    name: "board_text.increment",
    effects: &[],
    title: "Increment board texts",
    description: "Steps a number or a letter run in the text of the board texts and footprint texts among the items, \
                  as KiCad's Increment commands do in the board editor: the rightmost such part (primary) or the \
                  one left of it (secondary) changes by `delta`, carrying within its kind (9 to 10, Z to AA) and \
                  keeping leading zeros. A text whose part is missing or would go below 0 or A keeps its text. \
                  Other items are ignored, and so are pad numbers: only the footprint editor steps those.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The texts.").required(),
        ArgDef::new("delta", ArgKind::Integer, "The step, negative to decrement.").default("1"),
        ArgDef::new("part", ArgKind::Text, "Which part steps.").values(&["primary", "secondary"]).default("\"primary\""),
    ],
    kicad_actions: &[],
    run: text_increment,
};

fn is_plain_text(design: &Design, id: Kiid) -> bool {
    let text = |drawing: &Drawing| matches!(drawing, Drawing::Text(_)) && drawing.uuid() == id;
    design.board_items().any(|(_, item)| match item {
        BoardRef::Drawing(drawing) => text(drawing),
        BoardRef::Footprint(footprint) => footprint.drawings.iter().any(text),
        _ => false,
    })
}

fn text_increment(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let delta = i32::try_from(args.int("delta")).map_err(|_| CommandError::bad_argument("delta", "the step is too large"))?;
    let index = usize::from(args.text("part") == "secondary");
    let context = FlipContext::new(commit.design().pcb());
    for &id in args.ids("ids") {
        if !is_plain_text(commit.design(), id) {
            continue;
        }
        let current = get_property(commit.design(), id, "Text")?;
        let Some(next) = current.as_str().and_then(|text| increment_string(text, delta, index)) else { continue };
        set_property(commit, &context, id, "Text", &json!(next))?;
    }
    Ok(())
}
