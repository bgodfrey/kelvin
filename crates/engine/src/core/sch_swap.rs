// Port of KiCad 10.0.8 eeschema/tools/sch_edit_tool.cpp (SCH_EDIT_TOOL::Swap, swapFieldPositionsWithMatching,
// SwappableItems), with SPIN_STYLE::CCWRotationsTo (eeschema/sch_label.cpp) and the SetPosition of each swappable
// item, which is its Move by the offset from GetPosition.

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::common::EdaText;
use crate::sch::field::FieldParent;
use crate::sch::label::{Label, LabelKind, SpinStyle, set_spin_style, spin_style};
use crate::sch::screen::SchItem;
use crate::sch::transform::{field_rotate, symbol_set_orientation};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::sch_edit::{Target, Work, apply, selection};
use super::{CommandError, sch_item};

pub(super) const ITEM_SWAP: CommandDef = CommandDef {
    name: "item.swap",
    effects: &[],
    title: "Swap item positions",
    description: "Swaps the positions of schematic items as KiCad's swap does, pair by pair in the given order, so \
                  that each item takes the position of the next one and the last takes the first one's. Two labels \
                  of one kind also swap orientation and field placement, texts and text boxes swap justification, \
                  symbols of one library symbol swap orientation, and sheet pins swap sides. Sheet pins swap only \
                  with pins of the same sheet. Wires, bus entries, tables, and groups are refused.",
    args: &[ArgDef::new("ids", ArgKind::Ids, "Two or more items, or two or more pins of one sheet, in swap order.").required()],
    kicad_actions: &["eeschema.InteractiveEdit.swap"],
    run: item_swap,
};

fn swappable(item: &SchItem) -> bool {
    matches!(
        item,
        SchItem::Shape(_)
            | SchItem::RuleArea(_)
            | SchItem::Text(_)
            | SchItem::TextBox(_)
            | SchItem::Label(_)
            | SchItem::Symbol(_)
            | SchItem::Sheet(_)
            | SchItem::Bitmap(_)
            | SchItem::Junction(_)
            | SchItem::NoConnect(_)
    )
}

fn position(item: &SchItem) -> V2 {
    sch_item::position(item).unwrap_or(V2::ZERO)
}

fn set_position(item: &mut SchItem, position_to: V2) {
    let delta = position_to - position(item);
    sch_item::move_item(item, delta);
}

fn ccw_rotations_to(from: SpinStyle, to: SpinStyle) -> u32 {
    let number = |spin: SpinStyle| match spin {
        SpinStyle::Left => 0,
        SpinStyle::Up => 1,
        SpinStyle::Right => 2,
        SpinStyle::Bottom => 3,
    };
    ((number(from) - number(to)) % 4 + 4) as u32 % 4
}

fn swap_justify(a: &mut EdaText, b: &mut EdaText) {
    std::mem::swap(&mut a.h_align, &mut b.h_align);
    std::mem::swap(&mut a.v_align, &mut b.v_align);
}

fn field_parent(label: &Label) -> FieldParent {
    if label.kind == LabelKind::Global { FieldParent::GlobalLabel } else { FieldParent::Label }
}

fn swap_field_positions_with_matching(a: &mut Label, b: &mut Label, fallback_rotations_ccw: u32) {
    let (a_parent, b_parent) = (field_parent(a), field_parent(b));
    let (a_position, b_position) = (a.text.pos, b.text.pos);
    let mut handled: Vec<String> = Vec::new();
    for a_field in &mut a.fields {
        let name = a_field.canonical_name(a_parent).to_owned();
        match b.fields.iter_mut().find(|b_field| b_field.canonical_name(b_parent) == name) {
            Some(b_field) => {
                let a_rel = a_field.text.pos - a_position;
                let b_rel = b_field.text.pos - b_position;
                let (a_h, a_v, a_angle) = (a_field.text.h_align, a_field.text.v_align, a_field.text.angle);
                a_field.text.pos = a_position + b_rel;
                a_field.text.h_align = b_field.text.h_align;
                a_field.text.v_align = b_field.text.v_align;
                a_field.text.angle = b_field.text.angle;
                b_field.text.pos = b_position + a_rel;
                b_field.text.h_align = a_h;
                b_field.text.v_align = a_v;
                b_field.text.angle = a_angle;
            }
            None => {
                for _ in 0..fallback_rotations_ccw {
                    field_rotate(a_field, a_position, true);
                }
            }
        }
        handled.push(name);
    }
    for b_field in &mut b.fields {
        if !handled.iter().any(|name| name == b_field.canonical_name(b_parent)) {
            for _ in 0..fallback_rotations_ccw {
                field_rotate(b_field, b_position, false);
            }
        }
    }
}

fn swap_labels(a: &mut Label, b: &mut Label) {
    let (a_spin, b_spin) = (spin_style(&a.text), spin_style(&b.text));
    let (a_v, b_v) = (a.text.v_align, b.text.v_align);
    let centers = a.centers_vertically();
    set_spin_style(&mut a.text, b_spin, centers);
    set_spin_style(&mut b.text, a_spin, centers);
    a.text.v_align = b_v;
    b.text.v_align = a_v;
    swap_field_positions_with_matching(a, b, ccw_rotations_to(a_spin, b_spin));
}

fn swap_items(work: &mut Work, a_id: Kiid, b_id: Kiid) {
    let (Some(mut a), Some(mut b)) = (work.get(a_id), work.get(b_id)) else { return };
    let (a_position, b_position) = (position(&a), position(&b));
    set_position(&mut a, b_position);
    set_position(&mut b, a_position);
    match (&mut a, &mut b) {
        (SchItem::Label(a), SchItem::Label(b)) if a.kind == b.kind => swap_labels(a, b),
        (SchItem::Text(a), SchItem::Text(b)) => swap_justify(&mut a.text, &mut b.text),
        (SchItem::TextBox(a), SchItem::TextBox(b)) => swap_justify(&mut a.text, &mut b.text),
        (SchItem::Symbol(a), SchItem::Symbol(b)) if a.lib_id == b.lib_id => {
            let (a_orient, b_orient) = (a.transform.orientation(), b.transform.orientation());
            symbol_set_orientation(a, b_orient);
            symbol_set_orientation(b, a_orient);
        }
        _ => {}
    }
    work.put(a);
    work.put(b);
}

fn swap_sheet_pins(work: &mut Work, sheet_id: Kiid, a_id: Kiid, b_id: Kiid) {
    let Some(SchItem::Sheet(mut sheet)) = work.get(sheet_id) else { return };
    let (Some(a), Some(b)) = (sheet.pins.iter().position(|pin| pin.uuid == a_id), sheet.pins.iter().position(|pin| pin.uuid == b_id)) else {
        return;
    };
    let (mut a_pin, mut b_pin) = (sheet.pins[a].clone(), sheet.pins[b].clone());
    let (a_position, b_position) = (a_pin.text.pos, b_pin.text.pos);
    let (a_side, b_side) = (a_pin.side, b_pin.side);
    sheet.set_side(&mut a_pin, b_side);
    sheet.set_side(&mut b_pin, a_side);
    sheet.constrain_on_edge(&mut a_pin, b_position);
    sheet.constrain_on_edge(&mut b_pin, a_position);
    sheet.pins[a] = a_pin;
    sheet.pins[b] = b_pin;
    work.put(SchItem::Sheet(sheet));
}

fn item_swap(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let (doc, targets) = selection(commit, args.ids("ids"))?;
    if targets.len() < 2 {
        return Err(CommandError::bad_argument("ids", "a swap needs two or more items"));
    }
    let mut work = Work::new(commit.design(), doc);
    let first_sheet = match targets[0] {
        Target::SheetPin { sheet, .. } => Some(sheet),
        Target::Item(_) => None,
    };
    for &target in &targets {
        match (target, first_sheet) {
            (Target::SheetPin { sheet, .. }, Some(first)) if sheet == first => {}
            (Target::Item(id), None) => {
                let item = work.get(id).ok_or(CommandError::UnknownItem(id))?;
                if !swappable(&item) {
                    return Err(CommandError::argument("ids", format!("{id} is a {}, which a swap does not move", sch_item::kind(&item))));
                }
            }
            _ => return Err(CommandError::bad_argument("ids", "sheet pins swap only with other pins of the same sheet")),
        }
    }
    for pair in targets.windows(2) {
        match (pair[0], pair[1]) {
            (Target::SheetPin { sheet, pin: a }, Target::SheetPin { pin: b, .. }) => swap_sheet_pins(&mut work, sheet, a, b),
            (Target::Item(a), Target::Item(b)) => swap_items(&mut work, a, b),
            _ => unreachable!("the targets are all items or all pins of one sheet"),
        }
    }
    let edited = std::mem::take(&mut work.edited);
    apply(commit, doc, edited)
}
