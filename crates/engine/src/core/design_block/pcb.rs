// Port of KiCad 10.0.8 pcbnew/pcb_design_block_utils.cpp and the design block placement of
// pcbnew/tools/pcb_control.cpp (AppendDesignBlock, AppendBoard, placeBoardItems), with the uuid reset of an appending
// read (PCB_IO_KICAD_SEXPR_PARSER::CurStrToKIID with m_appendToExisting).

use crate::kicad11::unplaceable;
use crate::core::Effect;
use std::collections::{BTreeSet, HashMap};

use crate::design_block::DesignBlock;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::group::Group;
use crate::pcb::item::Drawing;
use crate::sch::common::LibId;

use super::super::args::Args;
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::design::{Design, DocId, Item};
use super::super::pcb_item::{self, BoardItem, BoardRef};
use super::super::{CommandError, pcb_edit, pcb_property, pcb_select};
use super::{
    BLOCK, DESCRIPTION, FIELDS, KEYWORDS, LIBRARY, NAME, OVERWRITE, Placement, apply_properties, libraries_of, parse_block_id,
    stage_block_update, stage_new_block,
};

pub(super) const SAVE_BOARD: CommandDef = CommandDef {
    name: "design_block.save_board",
    effects: &[Effect::StagesFiles],
    title: "Save board as design block",
    description: "Saves the whole board as a new design block, as Save Board as Design Block does: the board file as a \
                  save writes it, under the block's name, which defaults to the board's file name.",
    args: &[LIBRARY, NAME, DESCRIPTION, KEYWORDS, FIELDS, OVERWRITE],
    kicad_actions: &["pcbnew.PcbDesignBlockControl.saveBoardAsDesignBlock"],
    run: save_board,
};

pub(super) const UPDATE_FROM_BOARD: CommandDef = CommandDef {
    name: "design_block.update_from_board",
    effects: &[Effect::StagesFiles],
    title: "Update design block from board",
    description: "Replaces the layout of a design block with the whole board, as Update Design Block from Board does.",
    args: &[BLOCK, OVERWRITE],
    kicad_actions: &["pcbnew.PcbDesignBlockControl.updateDesignBlockFromBoard"],
    run: update_from_board,
};

const NO_LIBRARY: &str = "Select a library to save the design block to.";

fn board_stem(design: &Design) -> String {
    design.file(DocId::Board).file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
}

fn has_board(design: &Design) -> Result<(), CommandError> {
    if !design.documents().contains(&DocId::Board) {
        return Err(CommandError::Refused("the project has no board".to_string()));
    }
    Ok(())
}

fn save_board(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let library = args.text("library");
    if library.is_empty() {
        return Err(CommandError::Refused(NO_LIBRARY.to_string()));
    }
    let design = commit.design();
    has_board(design)?;
    let mut block =
        DesignBlock { lib_id: LibId { lib_nickname: library.to_string(), item_name: board_stem(design) }, ..DesignBlock::default() };
    apply_properties(&mut block, args)?;
    let text = design.render(DocId::Board);
    stage_new_block(commit, &block, None, Some(text), args.bool("overwrite"))
}

fn existing_block(commit: &Commit, id: &LibId) -> Result<DesignBlock, CommandError> {
    libraries_of(commit)
        .load(&id.lib_nickname, &id.item_name)
        .map_err(|_| CommandError::Refused(format!("Design block '{}' does not exist.", id.item_name)))
}

fn check_layout_overwrite(block: &DesignBlock, overwrite: bool) -> Result<(), CommandError> {
    if block.board_file.is_some() && !overwrite {
        return Err(CommandError::Refused(format!("Design block '{}' already has a layout.", block.name())));
    }
    Ok(())
}

fn update_from_board(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = parse_block_id(args, "block")?;
    has_board(commit.design())?;
    let block = existing_block(commit, &id)?;
    check_layout_overwrite(&block, args.bool("overwrite"))?;
    let text = commit.design().render(DocId::Board);
    stage_block_update(commit, &block, None, Some(text))
}

fn board_item(design: &Design, id: Kiid) -> Result<BoardItem, CommandError> {
    let slot = design.locate(DocId::Board, id).ok_or_else(|| CommandError::argument("ids", format!("{id} is not a top-level board item")))?;
    match design.get(DocId::Board, slot) {
        Item::Board(item) => Ok(item),
        Item::Sch(_) => Err(CommandError::argument("ids", format!("{id} is not a board item"))),
    }
}

fn group_like(item: &BoardItem) -> Option<(Kiid, Option<&String>, &Vec<Kiid>)> {
    match item {
        BoardItem::Group(group) => Some((group.uuid, group.lib_id.as_ref(), &group.members)),
        BoardItem::Generator(generator) => Some((generator.uuid, None, &generator.members)),
        _ => None,
    }
}

fn block_board_text(design: &Design, ids: &[Kiid]) -> Result<String, CommandError> {
    let source = design.pcb();
    let mut board = Board { design: source.design.clone(), enabled_layers: source.enabled_layers, copper_layer_count: source.copper_layer_count, ..Board::default() };
    for layer in source.enabled_layers.seq() {
        let at = layer.0 as usize;
        board.layers[at].user_name = source.layers[at].user_name.clone();
    }
    board.properties = design.text_vars.clone();
    let mut seen = BTreeSet::new();
    let mut pending: Vec<Kiid> = ids.iter().rev().copied().collect();
    let mut text = String::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let item = board_item(design, id)?;
        if let Some(members) = item.members() {
            pending.extend(members.iter().rev().copied());
        }
        text.push_str(&pcb_item::write_item(source, item.as_ref()));
    }
    let (items, nets) = pcb_item::parse_text(&board, &text).map_err(CommandError::Text)?;
    board.nets = nets;
    for item in items {
        match item {
            BoardItem::Footprint(footprint) => board.footprints.push(cloned_footprint(footprint).into()),
            item => push_item(&mut board, item),
        }
    }
    Ok(crate::pcb::write_board(&board))
}

fn cloned_footprint(mut footprint: Footprint) -> Footprint {
    footprint.units.clear();
    for field in footprint.fields.iter_mut().filter(|field| field.is_mandatory()) {
        field.text.uuid = Kiid::random();
    }
    footprint
}

pub(super) fn push_item(board: &mut Board, item: BoardItem) {
    match item {
        BoardItem::Footprint(footprint) => board.footprints.push(footprint.into()),
        BoardItem::Drawing(drawing) => board.drawings.push(drawing),
        BoardItem::Track(track) => board.tracks.push(track),
        BoardItem::Zone(zone) => board.zones.push(zone.into()),
        BoardItem::Point(point) => board.points.push(point),
        BoardItem::Group(group) => board.groups.push(group),
        BoardItem::Generator(generator) => board.generators.push(generator),
    }
}

fn groupable(item: &BoardItem) -> bool {
    !matches!(item, BoardItem::Drawing(Drawing::Target(_)))
}

fn leave_group(commit: &mut Commit, id: Kiid) -> Result<(), CommandError> {
    if let Some(existing) = commit.design().parent_group(DocId::Board, id) {
        commit.modify(DocId::Board, existing, |item| {
            if let Some(members) = item.members_mut() {
                members.retain(|member| *member != id);
            }
        })?;
    }
    Ok(())
}

fn group_items(commit: &mut Commit, ids: &[Kiid], id: &LibId) -> Result<(), CommandError> {
    let mut members = Vec::new();
    for &member in ids {
        if members.contains(&member) || !groupable(&board_item(commit.design(), member)?) {
            continue;
        }
        leave_group(commit, member)?;
        members.push(member);
    }
    if members.is_empty() {
        return Ok(());
    }
    let group = Group { name: id.item_name.clone(), uuid: Kiid::random(), locked: false, lib_id: Some(id.format()), members };
    commit.add(DocId::Board, Item::Board(BoardItem::Group(group)))
}

fn set_link(commit: &mut Commit, group: Kiid, id: &LibId) -> Result<(), CommandError> {
    commit.modify(DocId::Board, group, |item| {
        if let Item::Board(BoardItem::Group(group)) = item {
            group.lib_id = Some(id.format());
        }
    })
}

pub(super) fn save_selection(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let ids = args.ids("ids").to_vec();
    let design = commit.design();
    let single_group = match ids.as_slice() {
        [only] => match board_item(design, *only)? {
            BoardItem::Group(group) => Some(group),
            _ => None,
        },
        _ => None,
    };
    let name = match &single_group {
        Some(group) if !group.name.is_empty() => group.name.clone(),
        _ => board_stem(design),
    };
    let mut block = DesignBlock { lib_id: LibId { lib_nickname: args.text("library").to_string(), item_name: name }, ..DesignBlock::default() };
    apply_properties(&mut block, args)?;
    let selection = match &single_group {
        Some(group) => group.members.clone(),
        None => ids,
    };
    let text = block_board_text(design, &selection)?;
    stage_new_block(commit, &block, None, Some(text), args.bool("overwrite"))?;
    match single_group {
        None => group_items(commit, &selection, &block.lib_id),
        Some(group) if group.lib_id.is_none() => set_link(commit, group.uuid, &block.lib_id),
        Some(_) => Ok(()),
    }
}

pub(super) fn update_from_selection(commit: &mut Commit, id: &LibId, ids: &[Kiid], overwrite: bool) -> Result<(), CommandError> {
    if ids.is_empty() {
        return Err(CommandError::Refused("Select some items to save as a design block.".to_string()));
    }
    let design = commit.design();
    let link = id.format();
    let mut group: Option<(Kiid, Option<String>, Vec<Kiid>)> = None;
    if let [only] = ids {
        let item = board_item(design, *only)?;
        if let Some((uuid, lib_id, members)) = group_like(&item) {
            group = Some((uuid, lib_id.cloned(), members.clone()));
        }
    } else {
        let mut linked = Vec::new();
        for &member in ids {
            if let BoardItem::Group(candidate) = board_item(design, member)?
                && candidate.lib_id.as_deref() == Some(link.as_str())
            {
                linked.push(candidate);
            }
        }
        if linked.len() > 1 {
            return Err(CommandError::Refused("The selection contains more than one group linked to this design block.".to_string()));
        }
        group = linked.pop().map(|candidate| (candidate.uuid, candidate.lib_id, candidate.members));
    }
    let (selection, extra): (Vec<Kiid>, Vec<Kiid>) = match &group {
        Some((uuid, _, members)) => {
            let extra: Vec<Kiid> = ids.iter().copied().filter(|member| member != uuid).collect();
            (extra.iter().chain(members).copied().collect(), extra)
        }
        None => (ids.to_vec(), Vec::new()),
    };
    let block = existing_block(commit, id)?;
    check_layout_overwrite(&block, overwrite)?;
    let text = block_board_text(commit.design(), &selection)?;
    stage_block_update(commit, &block, None, Some(text))?;
    let Some((uuid, lib_id, members)) = group else {
        return group_items(commit, &selection, id);
    };
    for member in extra {
        if members.contains(&member) || !groupable(&board_item(commit.design(), member)?) {
            continue;
        }
        leave_group(commit, member)?;
        commit.modify(DocId::Board, uuid, |item| {
            if let Some(members) = item.members_mut() {
                members.push(member);
            }
        })?;
    }
    if lib_id.is_none() && matches!(board_item(commit.design(), uuid)?, BoardItem::Group(_)) {
        set_link(commit, uuid, id)?;
    }
    Ok(())
}

pub(in crate::core) fn appended_items(commit: &mut Commit, block: &Board) -> Result<Vec<BoardItem>, CommandError> {
    let (items, nets) = parsed_appended(commit.design().pcb(), block)?;
    if let Some(nets) = nets {
        commit.set_nets(nets);
    }
    Ok(items)
}

pub(super) fn parsed_appended(board: &Board, block: &Board) -> Result<(Vec<BoardItem>, Option<Vec<String>>), CommandError> {
    let mut text = String::new();
    let refs = block
        .footprints
        .iter()
        .map(|footprint| BoardRef::Footprint(footprint))
        .chain(block.drawings.iter().map(BoardRef::Drawing))
        .chain(block.tracks.iter().map(BoardRef::Track))
        .chain(block.zones.iter().map(|zone| BoardRef::Zone(zone)))
        .chain(block.points.iter().map(BoardRef::Point))
        .chain(block.groups.iter().map(BoardRef::Group))
        .chain(block.generators.iter().map(BoardRef::Generator));
    for item in refs {
        text.push_str(&pcb_item::write_item(block, item));
    }
    if text.is_empty() {
        return Ok((Vec::new(), None));
    }
    let (mut items, nets) = pcb_item::parse_text(board, &text).map_err(CommandError::Text)?;
    let mut renamed: HashMap<Kiid, Kiid> = HashMap::new();
    for item in &mut items {
        let old = item.as_ref().uuid();
        pcb_edit::reset_uuids(item);
        renamed.insert(old, item.as_ref().uuid());
    }
    for item in &mut items {
        if let Some(members) = item.members_mut() {
            members.retain(|member| renamed.contains_key(member));
            for member in members.iter_mut() {
                *member = renamed[member];
            }
        }
    }
    Ok((items, Some(nets)))
}

fn reference_position(design: &Design, id: Kiid) -> Option<V2> {
    let board = design.pcb();
    let lookup = |member: Kiid| design.board_items().find(|(_, item)| item.uuid() == member).map(|(_, item)| item);
    let item = lookup(id)?;
    match item {
        BoardRef::Group(group) => pcb_select::group_bbox(board, &lookup, &group.members).map(|bbox| bbox.position()),
        other => pcb_item::position(other),
    }
}

pub(super) fn layout(block: &DesignBlock) -> Result<serde_json::Value, CommandError> {
    let Some(file) = block.board_file.clone().filter(|file| file.is_file()) else {
        return Err(CommandError::Refused("Design block has no layout to place.".to_string()));
    };
    let text = crate::richio::read_utf8_text(&file).map_err(|error| CommandError::Refused(format!("The board could not be loaded: {error}.")))?;
    let loaded = crate::pcb::parse_board(&text)
        .map_err(|error| CommandError::Refused(format!("The board could not be loaded: {error}.")))?;
    let all: Vec<BoardRef> = loaded
        .footprints
        .iter()
        .map(|footprint| BoardRef::Footprint(footprint))
        .chain(loaded.drawings.iter().map(BoardRef::Drawing))
        .chain(loaded.tracks.iter().map(BoardRef::Track))
        .chain(loaded.zones.iter().map(|zone| BoardRef::Zone(zone)))
        .chain(loaded.points.iter().map(BoardRef::Point))
        .chain(loaded.groups.iter().map(BoardRef::Group))
        .chain(loaded.generators.iter().map(BoardRef::Generator))
        .collect();
    let lookup = |member: Kiid| all.iter().copied().find(|item| item.uuid() == member);
    let grouped: BTreeSet<Kiid> = loaded.groups.iter().flat_map(|group| group.members.iter().copied()).collect();
    let mut reference: Option<V2> = None;
    let mut boxes = Vec::new();
    for item in all.iter().copied().filter(|item| !grouped.contains(&item.uuid())) {
        let position = match item {
            BoardRef::Group(group) => pcb_select::group_bbox(&loaded, &lookup, &group.members).map(|bbox| bbox.position()),
            other => pcb_item::position(other),
        };
        if let Some(position) = position
            && reference.is_none_or(|best| position.x < best.x || (position.x == best.x && position.y < best.y))
        {
            reference = Some(position);
        }
        if let Some(bbox) = pcb_select::item_bbox(&loaded, &lookup, item) {
            let origin = bbox.position();
            boxes.push(serde_json::json!([origin.x, origin.y, bbox.width(), bbox.height()]));
        }
    }
    Ok(serde_json::json!({ "reference": reference.map(|point| [point.x, point.y]), "boxes": boxes }))
}

pub(super) fn place(commit: &mut Commit, block: &DesignBlock, placement: &Placement) -> Result<(), CommandError> {
    let Some(file) = block.board_file.clone().filter(|file| file.is_file()) else {
        return Err(CommandError::Refused("Design block has no layout to place.".to_string()));
    };
    has_board(commit.design())?;
    let text = crate::richio::read_utf8_text(&file).map_err(|error| CommandError::Refused(format!("The board could not be loaded: {error}.")))?;
    let loaded = crate::pcb::parse_board(&text)
        .map_err(|error| CommandError::Refused(format!("The board could not be loaded: {error}.")))?;
    if let Some(message) = unplaceable(&loaded.unread(), "this design block") {
        return Err(CommandError::Refused(message));
    }
    let items = appended_items(commit, &loaded)?;
    let grouped: BTreeSet<Kiid> = items.iter().filter_map(BoardItem::members).flatten().copied().collect();
    let selection: Vec<Kiid> = items.iter().map(|item| item.as_ref().uuid()).filter(|id| !grouped.contains(id)).collect();
    let movable: Vec<Kiid> = items.iter().filter(|item| !matches!(item, BoardItem::Group(_))).map(|item| item.as_ref().uuid()).collect();
    for item in items {
        commit.add(DocId::Board, Item::Board(item))?;
    }
    if let Some(at) = placement.at {
        let target = V2::new(super::super::pcb_create::coordinate(at[0])?, super::super::pcb_create::coordinate(at[1])?);
        let mut reference: Option<V2> = None;
        for &id in &selection {
            if let Some(position) = reference_position(commit.design(), id)
                && reference.is_none_or(|best| position.x < best.x || (position.x == best.x && position.y < best.y))
            {
                reference = Some(position);
            }
        }
        if let Some(reference) = reference {
            let delta = V2::new(target.x - reference.x, target.y - reference.y);
            for id in movable {
                commit.modify(DocId::Board, id, |item| item.move_by(delta))?;
            }
        }
    }
    if placement.place_as_group && selection.len() >= 2 {
        let mut locked = false;
        for &id in &selection {
            locked |= pcb_property::is_locked(commit.design(), id)?;
        }
        let group = Group {
            name: block.lib_id.item_name.clone(),
            uuid: Kiid::random(),
            locked,
            lib_id: Some(block.lib_id.format()),
            members: selection,
        };
        commit.add(DocId::Board, Item::Board(BoardItem::Group(group)))?;
    }
    Ok(())
}
