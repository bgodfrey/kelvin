// Port of KiCad 10.0.8 eeschema/tools/sch_selection_tool.cpp (SCH_SELECTION_TOOL::Main: the Pin Helpers menu, ID_POPUP_SCH_PIN_TRICKS_*).

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::field::FieldId;
use crate::sch::items::{LineLayer, NoConnect};
use crate::sch::label::{Label, LabelKind, LabelShape, SpinStyle, set_spin_style};
use crate::sch::lib_symbol::PinType;
use crate::sch::screen::SchItem;
use crate::sch::sheet::SheetSide;
use crate::sch::wires::symbol_pins;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::sch_drag::drag_end_points;
use super::design::{DocId, Item};
use super::sch_create::{lib_pin_of, pin_outward, polyline, shown_reference, spin_for, to_iu};
use super::CommandError;

pub(super) const PIN_HELPER: CommandDef = CommandDef {
    name: "pin.helper",
    effects: &[],
    title: "Put a wire stub, a no-connect flag or a label on pins",
    description: "Does what the Pin Helpers submenu of KiCad's context menu does for symbol pins and sheet pins: a wire of the length of the wire grid \
                  that leaves the pin away from the symbol body, a no-connect flag at the pin, or a net, hierarchical or global label at the pin. \
                  A label takes the name of the pin, or REFERENCE_NUMBER when the name is empty, the spin style that matches the pin and the \
                  shape that matches the electrical type of the pin. The output lists the ids of the new items.",
    args: &[
        ArgDef::new("kind", ArgKind::Text, "What to put on each pin.").required().values(&["wire", "no_connect", "label", "hierarchical_label", "global_label"]),
        ArgDef::new("pins", ArgKind::Ids, "The symbol pins and sheet pins.").required(),
        ArgDef::new("grid", ArgKind::Integer, "The wire grid in nanometres; the length of a wire stub.").default("1270000"),
        ArgDef::new("dx", ArgKind::Integer, "Wire only: the offset to the right in nanometres by which the new wire ends are dragged, as Pin Wire does when its drag ends.").default("0"),
        ArgDef::new("dy", ArgKind::Integer, "Wire only: the offset down in nanometres by which the new wire ends are dragged.").default("0"),
    ],
    kicad_actions: &[],
    run: pin_helper,
};

struct Target {
    doc: DocId,
    position: V2,
    outward: V2,
    text: String,
    shape: LabelShape,
}

fn outward_of_side(side: SheetSide) -> V2 {
    match side {
        SheetSide::Left => V2::new(-1, 0),
        SheetSide::Right => V2::new(1, 0),
        SheetSide::Top => V2::new(0, -1),
        SheetSide::Bottom => V2::new(0, 1),
    }
}

fn shape_of_type(kind: PinType) -> LabelShape {
    match kind {
        PinType::Bidi => LabelShape::Bidi,
        PinType::Output => LabelShape::Output,
        PinType::TriState => LabelShape::TriState,
        PinType::Unspecified => LabelShape::Unspecified,
        _ => LabelShape::Input,
    }
}

fn target_of(commit: &Commit, id: Kiid) -> Result<Target, CommandError> {
    let design = commit.design();
    for doc in design.documents().into_iter().filter(|doc| matches!(doc, DocId::Screen(_))) {
        let screen = design.screen(doc);
        for item in &screen.items {
            match item {
                SchItem::Symbol(symbol) if symbol.pins.iter().any(|pin| pin.uuid == id) => {
                    let lib = screen.lib_symbols.get(&symbol.sch_symbol_library_name());
                    let placed = symbol_pins(symbol, lib).into_iter().find(|pin| pin.uuid == id).ok_or_else(|| CommandError::argument("pins", format!("{id} is not a pin of the current unit")))?;
                    let shown = symbol.pins.iter().find(|pin| pin.uuid == id).map(|pin| pin.alt.as_str()).filter(|alt| !alt.is_empty()).map(str::to_string);
                    let name = shown.or_else(|| lib_pin_of(symbol, lib, id).map(|lib_pin| lib_pin.name.clone())).unwrap_or_default();
                    let text = if name.is_empty() { format!("{}_{}", shown_reference(design, doc, symbol), placed.number) } else { name };
                    return Ok(Target { doc, position: placed.position, outward: pin_outward(symbol, lib, id), text, shape: shape_of_type(placed.kind) });
                }
                SchItem::Sheet(sheet) => {
                    if let Some(pin) = sheet.pins.iter().find(|pin| pin.uuid == id) {
                        let shape = match pin.shape {
                            LabelShape::Bidi | LabelShape::Output | LabelShape::TriState | LabelShape::Unspecified => pin.shape,
                            _ => LabelShape::Input,
                        };
                        return Ok(Target { doc, position: pin.text.pos, outward: outward_of_side(pin.side), text: pin.text.text.clone(), shape });
                    }
                }
                _ => {}
            }
        }
    }
    Err(CommandError::UnknownItem(id))
}

fn pin_helper(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let kind = args.text("kind");
    let grid = to_iu("grid", args.opt_int("grid").unwrap_or(1_270_000))?;
    let targets = args.ids("pins").iter().map(|&id| target_of(commit, id)).collect::<Result<Vec<_>, _>>()?;
    let mut added = Vec::new();
    for target in targets {
        let Target { doc, position, outward, text, shape } = target;
        match kind {
            "no_connect" => {
                let uuid = Kiid::random();
                commit.add(doc, Item::Sch(SchItem::NoConnect(NoConnect { position, uuid })))?;
                added.push(uuid);
            }
            "wire" => {
                let end = position + V2::new(outward.x * grid, outward.y * grid);
                for line in polyline(commit.design(), doc, LineLayer::Wire, &[position, end], None) {
                    added.push(line.uuid);
                    commit.add(doc, Item::Sch(SchItem::Line(line)))?;
                }
            }
            _ => {
                let label_kind = match kind {
                    "global_label" => LabelKind::Global,
                    "hierarchical_label" => LabelKind::Hierarchical,
                    _ => LabelKind::Local,
                };
                let mut label = Label::new(label_kind);
                label.uuid = Kiid::random();
                label.text.pos = position;
                let size = commit.design().drawing.default_text_size;
                label.text.size = V2::new(size, size);
                label.text.text = text;
                if label_kind != LabelKind::Local {
                    label.shape = shape;
                }
                if label_kind == LabelKind::Global {
                    let show = commit.design().drawing.intersheets_ref_show;
                    for field in label.fields.iter_mut().filter(|field| field.id == FieldId::IntersheetRefs) {
                        field.text.visible = show;
                    }
                }
                let spin: SpinStyle = spin_for(outward);
                let centers = label.centers_vertically();
                set_spin_style(&mut label.text, spin, centers);
                added.push(label.uuid);
                commit.add(doc, Item::Sch(SchItem::Label(label)))?;
            }
        }
    }
    let (dx, dy) = (args.opt_int("dx").unwrap_or(0), args.opt_int("dy").unwrap_or(0));
    if kind == "wire" && (dx, dy) != (0, 0) {
        drag_end_points(commit, &added, dx, dy)?;
    }
    commit.output(serde_json::json!({ "added": added }));
    Ok(())
}
