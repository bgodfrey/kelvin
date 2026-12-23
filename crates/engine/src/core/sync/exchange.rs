// Port of KiCad 10.0.8 pcbnew/pcb_edit_frame.cpp (ExchangeFootprint with the default flags that
// BOARD_NETLIST_UPDATER passes, processTextItem, matchItemsBySimilarity), pcbnew/load_select_footprint.cpp
// (PlaceFootprint with a position), pcbnew/footprint.cpp (FixUpPadsForBoard) and pcbnew/dialogs/dialog_exchange_footprints.cpp
// (the flags of the dialog).

use std::collections::HashMap;

use crate::geom::shape::FlipDirection;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::footprint::{Footprint, LibId, StackupMode};
use crate::pcb::item::Drawing;
use crate::pcb::layer::Lset;
use crate::pcb::pad::PadAttrib;
use crate::pcb::text::{FieldId, Text};
use crate::pcb::embedded::EmbeddedFileType;

use crate::kicad11::unplaceable;
use super::super::design::Design;
use super::super::pcb_create::load_footprint;
use super::super::pcb_edit::{drawing_uuid, reset_uuids};
use super::super::CommandError;
use super::super::pcb_item::{BoardItem, move_item};
use super::super::pcb_transform::{FlipContext, flip_item, keep_upright, set_footprint_orientation};
use super::similarity::{drawing_similarity, field_similarity, group_similarity, match_by_similarity, pad_similarity, point_similarity, zone_similarity};

pub(in crate::core) fn load_library_footprint(design: &Design, id: &LibId) -> Result<Footprint, CommandError> {
    let footprint = load_footprint(design, id)?;
    if let Some(message) = unplaceable(&footprint.unread(), &id.format()) {
        return Err(CommandError::Refused(message));
    }
    let mut item = BoardItem::Footprint(footprint);
    reset_uuids(&mut item);
    let BoardItem::Footprint(mut footprint) = item else { unreachable!("the item is a footprint") };
    for pad in &mut footprint.pads {
        pad.net = 0;
    }
    Ok(footprint)
}

pub(in crate::core) fn fix_up_pads_for_board(footprint: &mut Footprint, board: &Board) {
    if footprint.stackup_mode != StackupMode::ExpandInnerLayers {
        return;
    }
    let board_copper = Lset::all_cu_mask(board.copper_layer_count);
    for pad in &mut footprint.pads {
        if pad.attribute == PadAttrib::Pth {
            pad.padstack.layer_set = pad.padstack.layer_set.or(board_copper);
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(in crate::core) struct ExchangeFlags {
    pub delete_extra_texts: bool,
    pub reset_text_layers: bool,
    pub reset_text_effects: bool,
    pub reset_text_positions: bool,
    pub reset_text_content: bool,
    pub reset_fabrication_attrs: bool,
    pub reset_clearance_overrides: bool,
    pub reset_3d_models: bool,
}

impl ExchangeFlags {
    pub(in crate::core) const ALL: ExchangeFlags = ExchangeFlags {
        delete_extra_texts: true,
        reset_text_layers: true,
        reset_text_effects: true,
        reset_text_positions: true,
        reset_text_content: true,
        reset_fabrication_attrs: true,
        reset_clearance_overrides: true,
        reset_3d_models: true,
    };
}

fn process_text_item(source: &Text, dest: &mut Text, reset_text: bool, flags: &ExchangeFlags, updated: &mut bool) {
    if reset_text {
        *updated |= source.base.text != dest.base.text;
    } else {
        dest.base.text = source.base.text.clone();
    }
    if flags.reset_text_layers {
        *updated |= source.layer != dest.layer;
        *updated |= source.base.visible != dest.base.visible;
    } else {
        dest.layer = source.layer;
        dest.base.visible = source.base.visible;
    }
    let original_pos = dest.base.pos;
    if flags.reset_text_effects {
        let (src, dst) = (&source.base, &dest.base);
        *updated |= src.h_align != dst.h_align || src.v_align != dst.v_align || src.size != dst.size || src.stroke_width != dst.stroke_width || src.angle != dst.angle || source.knockout != dest.knockout;
        keep_upright(dest);
    } else {
        let (src, dst) = (&source.base, &mut dest.base);
        dst.font_name.clone_from(&src.font_name);
        dst.size = src.size;
        dst.stroke_width = src.stroke_width;
        dst.angle = src.angle;
        dst.line_spacing = src.line_spacing;
        dst.h_align = src.h_align;
        dst.v_align = src.v_align;
        dst.italic = src.italic;
        dst.bold = src.bold;
        dst.mirrored = src.mirrored;
        dst.multiline = src.multiline;
        dst.keep_upright = src.keep_upright;
        dst.visible = src.visible;
        dst.color = src.color;
        dest.knockout = source.knockout;
    }
    if flags.reset_text_positions {
        *updated |= source.base.pos != original_pos;
        dest.base.pos = original_pos;
    } else {
        dest.base.pos = source.base.pos;
    }
    dest.locked = source.locked;
    dest.uuid = source.uuid;
}

pub(in crate::core) fn exchange_footprint(board: &Board, existing: &Footprint, new: Footprint, flags: &ExchangeFlags, updated: &mut bool) -> Footprint {
    let context = FlipContext::new(board);
    let mut item = BoardItem::Footprint(new);
    let BoardItem::Footprint(new) = &item else { unreachable!("the item is a footprint") };
    let delta = existing.pos - new.pos;
    move_item(&mut item, delta);
    let BoardItem::Footprint(new) = &item else { unreachable!("the item is a footprint") };
    if new.layer != existing.layer {
        let position = new.pos;
        flip_item(&mut item, position, FlipDirection::LeftRight, &context);
    }
    let BoardItem::Footprint(mut new) = item else { unreachable!("the item is a footprint") };
    if new.orient != existing.orient {
        set_footprint_orientation(&mut new, existing.orient, context.max_error);
    }
    new.locked = existing.locked;
    new.uuid = existing.uuid;
    let mut renamed: HashMap<Kiid, Kiid> = HashMap::new();
    let mut rename = |id: &mut Kiid, to: Kiid| {
        renamed.insert(*id, to);
        *id = to;
    };

    for (old, matched) in match_by_similarity(existing.pads.len(), new.pads.len(), |e, n| {
        let (old, pad) = (&existing.pads[e], &new.pads[n]);
        pad_similarity(old, pad) + if old.number == pad.number { 2.0 } else { 0.0 }
    }) {
        let old = &existing.pads[old];
        let pad = &mut new.pads[matched];
        rename(&mut pad.uuid, old.uuid);
        pad.pin_function = old.pin_function.clone();
        pad.pin_type = old.pin_type.clone();
        pad.net = if pad.is_on_copper_layer() { old.net } else { 0 };
    }

    let max_error = board.design.max_error;
    let drawing_matches = match_by_similarity(existing.drawings.len(), new.drawings.len(), |e, n| {
        let (old, drawing) = (&existing.drawings[e], &new.drawings[n]);
        if old.kicad_type() != drawing.kicad_type() { 0.0 } else { drawing_similarity(old, drawing, max_error) }
    });
    for &(old, matched) in &drawing_matches {
        let id = existing.drawings[old].uuid();
        rename(drawing_uuid(&mut new.drawings[matched]), id);
    }
    for (old, matched) in match_by_similarity(existing.zones.len(), new.zones.len(), |e, n| zone_similarity(&existing.zones[e], &new.zones[n])) {
        rename(&mut new.zones[matched].uuid, existing.zones[old].uuid);
    }
    for (old, matched) in match_by_similarity(existing.points.len(), new.points.len(), |e, n| point_similarity(&existing.points[e], &new.points[n])) {
        rename(&mut new.points[matched].uuid, existing.points[old].uuid);
    }
    let group_matches = match_by_similarity(existing.groups.len(), new.groups.len(), |e, n| {
        group_similarity(&existing.groups[e], existing, &new.groups[n], &new, max_error)
    });
    for (old, matched) in group_matches {
        rename(&mut new.groups[matched].uuid, existing.groups[old].uuid);
    }
    let other_fields = |footprint: &Footprint| -> Vec<usize> {
        (0..footprint.fields.len()).filter(|&i| !matches!(footprint.fields[i].id, FieldId::Reference | FieldId::Value)).collect()
    };
    let (old_fields, new_fields) = (other_fields(existing), other_fields(&new));
    let field_matches = match_by_similarity(old_fields.len(), new_fields.len(), |e, n| {
        field_similarity(&existing.fields[old_fields[e]], &new.fields[new_fields[n]])
    });
    for &(old, matched) in &field_matches {
        let id = existing.fields[old_fields[old]].text.uuid;
        rename(&mut new.fields[new_fields[matched]].text.uuid, id);
    }
    for group in &mut new.groups {
        for member in &mut group.members {
            if let Some(&to) = renamed.get(member) {
                *member = to;
            }
        }
    }

    let mut handled_drawings = Vec::new();
    for (old, source) in existing.drawings.iter().enumerate() {
        let Drawing::Text(source) = source else { continue };
        match drawing_matches.iter().find(|(from, _)| *from == old) {
            Some(&(_, matched)) => {
                handled_drawings.push(matched);
                if let Drawing::Text(dest) = &mut new.drawings[matched] {
                    process_text_item(source, dest, flags.reset_text_content, flags, updated);
                }
            }
            None if flags.delete_extra_texts => *updated = true,
            None => {
                handled_drawings.push(new.drawings.len());
                new.drawings.push(Drawing::Text(source.clone()));
            }
        }
    }
    *updated |= new.drawings.iter().enumerate().any(|(at, drawing)| matches!(drawing, Drawing::Text(_)) && !handled_drawings.contains(&at));
    let field = |footprint: &Footprint, id: FieldId| footprint.fields.iter().position(|field| field.id == id).expect("mandatory fields exist");
    let (old_reference, new_reference) = (field(existing, FieldId::Reference), field(&new, FieldId::Reference));
    process_text_item(&existing.fields[old_reference].text, &mut new.fields[new_reference].text, false, flags, updated);
    let (old_value, new_value) = (field(existing, FieldId::Value), field(&new, FieldId::Value));
    let reset_value = existing.value() == existing.fpid.item;
    process_text_item(&existing.fields[old_value].text, &mut new.fields[new_value].text, reset_value, flags, updated);
    let mut handled_fields = Vec::new();
    for (position, old) in existing.fields.iter().enumerate() {
        if matches!(old.id, FieldId::Reference | FieldId::Value) {
            continue;
        }
        let matched = old_fields.iter().position(|&at| at == position).and_then(|at| field_matches.iter().find(|(from, _)| *from == at));
        match matched {
            Some(&(_, matched)) => {
                handled_fields.push(new_fields[matched]);
                process_text_item(&old.text, &mut new.fields[new_fields[matched]].text, flags.reset_text_content, flags, updated);
            }
            None if flags.delete_extra_texts => *updated = true,
            None => {
                handled_fields.push(new.fields.len());
                new.fields.push(old.clone());
            }
        }
    }
    *updated |= (0..new.fields.len()).any(|at| !matches!(new.fields[at].id, FieldId::Reference | FieldId::Value) && !handled_fields.contains(&at));

    if flags.reset_fabrication_attrs {
        *updated |= new.attributes != existing.attributes;
    } else {
        new.attributes = existing.attributes;
    }
    if flags.reset_clearance_overrides {
        *updated |= existing.allow_solder_mask_bridges != new.allow_solder_mask_bridges
            || existing.clearance != new.clearance
            || existing.solder_mask_margin != new.solder_mask_margin
            || existing.solder_paste_margin != new.solder_paste_margin
            || existing.solder_paste_margin_ratio != new.solder_paste_margin_ratio
            || existing.zone_connection != new.zone_connection;
    } else {
        new.clearance = existing.clearance;
        new.solder_mask_margin = existing.solder_mask_margin;
        new.solder_paste_margin = existing.solder_paste_margin;
        new.solder_paste_margin_ratio = existing.solder_paste_margin_ratio;
        new.zone_connection = existing.zone_connection;
        new.allow_solder_mask_bridges = existing.allow_solder_mask_bridges;
    }
    if flags.reset_3d_models {
        *updated |= new.models != existing.models;
    } else {
        new.models.clone_from(&existing.models);
        for (name, file) in &existing.embedded_files {
            if file.file_type == EmbeddedFileType::Model {
                new.embedded_files.insert(name.clone(), file.clone());
            }
        }
    }

    new.path = existing.path.clone();
    new.sheetfile = existing.sheetfile.clone();
    new.sheetname = existing.sheetname.clone();
    new.filters = existing.filters.clone();
    new.component_classes = existing.component_classes.clone();
    new
}
