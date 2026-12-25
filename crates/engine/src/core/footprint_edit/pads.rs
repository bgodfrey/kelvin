// Port of KiCad 10.0.8 pcbnew/tools/pad_tool.cpp: PlacePad, EnumeratePads, copyPadSettings, pastePadProperties
// (applyPadSettings) and pushPadSettings with doPushPadProperties, on a library footprint.

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::footprint_editor::pad_numbering::{SequentialPadEnumeration, enumerate_pads};
use crate::pcb::footprint_editor::{holder_board, import_settings_from, next_pad_number};
use crate::pcb::layer::{B_CU, B_MASK, F_CU, F_MASK, F_PASTE, Lset};
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::{DrillShape, PadShape};

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::CommandError;
use super::super::pcb_pad_properties as pad_properties;
use super::{children_document, footprint_document, modify_footprint};

pub(in super::super) const PLACE_PAD: CommandDef = CommandDef {
    name: "footprint.place_pad",
    effects: &[],
    title: "Place pad",
    description: "Places a pad that copies the footprint editor's master pad (pad stack, attribute, layers, \
                  orientation) at a point of a library footprint. A pad that can have a number takes the first free \
                  number from last_pad_number on, as the pad tool does for a new pad. The master pad then copies the \
                  placed pad. number, type, size and drill set the new pad in the same step and do not change the \
                  master pad.",
    args: &[
        ArgDef::new("document", ArgKind::Text, "The footprint document, as Nickname:Name.").required(),
        ArgDef::new("at", ArgKind::Point, "The pad position, [x, y] in nanometres.").required(),
        ArgDef::new("last_pad_number", ArgKind::Text, "The pad tool's last pad number.").default("\"1\""),
        ArgDef::new("number", ArgKind::Text, "The exact pad number, or empty for none. Absent: the next free number."),
        ArgDef::new("type", ArgKind::Text, "The pad type. A new type takes the default layers of that type on the front. Absent: the master pad's.")
            .values(&["through_hole", "smd", "connector", "npth"]),
        ArgDef::new("size", ArgKind::Point, "The pad [width, height] in nanometres. Absent: the master pad's."),
        ArgDef::new("drill", ArgKind::Point, "The hole [width, height] in nanometres, only for through_hole and npth; unequal values make an oblong hole. Absent: the master pad's."),
    ],
    kicad_actions: &["pcbnew.PadTool.placePad"],
    run: place_pad,
};

pub(in super::super) const RENUMBER_PADS: CommandDef = CommandDef {
    name: "footprint.renumber_pads",
    effects: &[],
    title: "Renumber pads",
    description: "Numbers pads in the order given, as clicks of the pad tool's renumber mode: the first pad takes \
                  prefix plus start, each next pad the number step higher. A pad named again gets its old number back \
                  and its number goes to the next pad. Pads that cannot have a number are skipped.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The pads in click order.").required(),
        ArgDef::new("start", ArgKind::Integer, "The first number.").default("1"),
        ArgDef::new("step", ArgKind::Integer, "The increment.").default("1"),
        ArgDef::new("prefix", ArgKind::Text, "The text before each number.").default("\"\""),
    ],
    kicad_actions: &["pcbnew.PadTool.enumeratePads"],
    run: renumber_pads,
};

pub(in super::super) const COPY_PAD_SETTINGS: CommandDef = CommandDef {
    name: "footprint.copy_pad_settings",
    effects: &[],
    title: "Copy pad properties to default",
    description: "Makes the footprint editor's master pad copy the settings of one pad, for place_pad and \
                  apply_pad_settings.",
    args: &[ArgDef::new("id", ArgKind::Id, "The pad to copy.").required()],
    kicad_actions: &["pcbnew.PadTool.CopyPadSettings", "pcbnew.PadTool.defaultPadProperties"],
    run: copy_pad_settings,
};

pub(in super::super) const APPLY_PAD_SETTINGS: CommandDef = CommandDef {
    name: "footprint.apply_pad_settings",
    effects: &[],
    title: "Paste default pad properties to selected",
    description: "Gives pads the settings of the footprint editor's master pad; each pad keeps its position, number \
                  and net.",
    args: &[ArgDef::new("ids", ArgKind::Ids, "The pads to change.").required()],
    kicad_actions: &["pcbnew.PadTool.ApplyPadSettings"],
    run: apply_pad_settings,
};

pub(in super::super) const PUSH_PAD_SETTINGS: CommandDef = CommandDef {
    name: "footprint.push_pad_settings",
    effects: &[],
    title: "Push pad properties to other pads",
    description: "Gives every pad of the footprint the settings of one pad, as Push Pad Properties does. Each filter \
                  limits the change to pads with the source pad's shape, orientation, layers or type (for connector \
                  pads also its aperture state).",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The source pad.").required(),
        ArgDef::new("same_shape", ArgKind::Bool, "Only pads with the same shape.").default("false"),
        ArgDef::new("same_orientation", ArgKind::Bool, "Only pads with the same orientation.").default("false"),
        ArgDef::new("same_layers", ArgKind::Bool, "Only pads with the same layers.").default("false"),
        ArgDef::new("same_type", ArgKind::Bool, "Only pads with the same type.").default("false"),
    ],
    kicad_actions: &["pcbnew.PadTool.PushPadSettings"],
    run: push_pad_settings,
};

pub(in super::super) const SET_PAD_PROPERTIES: CommandDef = CommandDef {
    name: "footprint.set_pad_properties",
    effects: &[],
    title: "Set pad properties of a library footprint",
    description: "Sets the properties of pads of a library footprint in one step, as KiCad's Pad Properties dialog does in the                   footprint editor. The arguments are those of board.set_pad_properties, except that a library pad has no net.",
    args: pad_properties::ARGS,
    kicad_actions: &["pcbnew.InteractiveEdit.properties"],
    run: set_pad_properties,
};

fn set_pad_properties(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let ids = args.ids("selection");
    pad_ids(commit, ids)?;
    let doc = children_document(commit.design(), ids)?;
    pad_properties::one_pad_values(args, ids.len())?;
    let mut footprint = commit.design().footprint(doc).clone();
    for pad in footprint.pads.iter_mut().filter(|pad| ids.contains(&pad.uuid)) {
        pad_properties::edit_pad(args, &[], pad)?;
    }
    if footprint == *commit.design().footprint(doc) {
        return Ok(());
    }
    modify_footprint(commit, doc, |held| {
        *held = footprint;
        Ok(())
    })
}

fn place_pad(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = footprint_document(commit.design(), args.text("document"))?;
    let [x, y] = args.point("at");
    let at = commit.design().offset(doc, x, y).map_err(|_| CommandError::bad_argument("at", "the point is out of range"))?;
    let (kind, size, drill) = (args.opt_text("type"), extent(args, "size")?, extent(args, "drill")?);
    let state = commit.design().footprint_editor.clone();
    let original = commit.design().library_footprint(doc).on_disk.as_ref().map(|(_, saved)| saved.clone());
    let placed = modify_footprint(commit, doc, |footprint| {
        let copper_layers = holder_board(footprint, original.as_ref(), &state.settings).copper_layer_count;
        let mut pad = Pad::new(footprint.pos, copper_layers);
        import_settings_from(&mut pad, &state.pad_master);
        pad.pos = at;
        let template = pad.clone();
        set_new_pad(&mut pad, kind, size, drill)?;
        match args.opt_text("number") {
            Some(number) if !number.is_empty() && !pad.can_have_number() => {
                return Err(CommandError::bad_argument("number", "a pad of this type has no number"));
            }
            Some(number) => pad.number = number.to_string(),
            None if pad.can_have_number() => pad.number = next_pad_number(footprint, args.text("last_pad_number")),
            None => {}
        }
        footprint.pads.push(pad);
        Ok(template)
    })?;
    let mut master = state.pad_master;
    import_settings_from(&mut master, &placed);
    commit.set_pad_master(doc, master);
    Ok(())
}

fn extent(args: &Args, name: &str) -> Result<Option<V2>, CommandError> {
    args.opt_point(name)
        .map(|[x, y]| match (i32::try_from(x), i32::try_from(y)) {
            (Ok(x), Ok(y)) if x > 0 && y > 0 => Ok(V2::new(x, y)),
            _ => Err(CommandError::bad_argument(name, "expected [width, height] above zero")),
        })
        .transpose()
}

fn set_new_pad(pad: &mut Pad, kind: Option<&str>, size: Option<V2>, drill: Option<V2>) -> Result<(), CommandError> {
    if let Some(kind) = kind {
        let (attribute, layers) = match kind {
            "through_hole" => (PadAttrib::Pth, Pad::pth_mask()),
            "smd" => (PadAttrib::Smd, Lset::of(&[F_CU, F_PASTE, F_MASK])),
            "connector" => (PadAttrib::Conn, Lset::of(&[F_CU, F_MASK])),
            _ => (PadAttrib::Npth, Lset::of(&[F_CU, B_CU, F_MASK, B_MASK])),
        };
        if pad.attribute != attribute || pad.is_aperture_pad() {
            pad.set_attribute(attribute);
            pad.padstack.layer_set = layers;
        }
    }
    let has_hole = matches!(pad.attribute, PadAttrib::Pth | PadAttrib::Npth);
    if let Some(drill) = drill {
        if !has_hole {
            return Err(CommandError::bad_argument("drill", "only through_hole and npth pads have a hole"));
        }
        pad.padstack.drill.size = drill;
        pad.padstack.drill.shape = if drill.x == drill.y { DrillShape::Circle } else { DrillShape::Oblong };
    }
    if kind.is_some() && has_hole && pad.padstack.drill.size.x <= 0 {
        return Err(CommandError::bad_argument("drill", "a pad of this type needs a hole"));
    }
    if let Some(size) = size {
        for layer in pad.padstack.unique_layers() {
            if pad.shape(layer) == PadShape::Circle && size.x != size.y {
                return Err(CommandError::bad_argument("size", "a circular pad takes equal width and height"));
            }
            pad.padstack.set_size(size, layer);
        }
    }
    Ok(())
}

fn pad_ids(commit: &Commit, ids: &[Kiid]) -> Result<(), CommandError> {
    let doc = children_document(commit.design(), ids)?;
    let footprint = commit.design().footprint(doc);
    match ids.iter().find(|id| !footprint.pads.iter().any(|pad| pad.uuid == **id)) {
        Some(id) => Err(CommandError::Refused(format!("{id} is not a pad"))),
        None => Ok(()),
    }
}

fn renumber_pads(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let ids = args.ids("ids");
    pad_ids(commit, ids)?;
    let doc = children_document(commit.design(), ids)?;
    let number = |name: &str| i32::try_from(args.int(name)).map_err(|_| CommandError::bad_argument(name, "the number is out of range"));
    let params = SequentialPadEnumeration { start: number("start")?, step: number("step")?, prefix: args.text("prefix").to_string() };
    modify_footprint(commit, doc, |footprint| {
        enumerate_pads(footprint, ids, &params);
        Ok(())
    })
}

fn copy_pad_settings(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    pad_ids(commit, &[id])?;
    let doc = children_document(commit.design(), &[id])?;
    let pad = commit.design().footprint(doc).pads.iter().find(|pad| pad.uuid == id).expect("checked").clone();
    let mut master = commit.design().footprint_editor.pad_master.clone();
    import_settings_from(&mut master, &pad);
    commit.set_pad_master(doc, master);
    Ok(())
}

fn apply_pad_settings(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let ids = args.ids("ids");
    pad_ids(commit, ids)?;
    let doc = children_document(commit.design(), ids)?;
    let master = commit.design().footprint_editor.pad_master.clone();
    modify_footprint(commit, doc, |footprint| {
        for pad in footprint.pads.iter_mut().filter(|pad| ids.contains(&pad.uuid)) {
            import_settings_from(pad, &master);
        }
        Ok(())
    })
}

fn push_pad_settings(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    pad_ids(commit, &[id])?;
    let doc = children_document(commit.design(), &[id])?;
    modify_footprint(commit, doc, |footprint| {
        let source = footprint.pads.iter().find(|pad| pad.uuid == id).expect("checked").clone();
        let source_angle = source.padstack.orientation - footprint.orient;
        for pad in &mut footprint.pads {
            if args.bool("same_shape") && pad.shape(F_CU) != source.shape(F_CU) {
                continue;
            }
            if args.bool("same_orientation") && pad.padstack.orientation - footprint.orient != source_angle {
                continue;
            }
            if args.bool("same_layers") && pad.padstack.layer_set != source.padstack.layer_set {
                continue;
            }
            if args.bool("same_type") && pad.attribute != source.attribute {
                continue;
            }
            if args.bool("same_type") && pad.attribute == PadAttrib::Conn && pad.is_aperture_pad() != source.is_aperture_pad() {
                continue;
            }
            import_settings_from(pad, &source);
        }
        Ok(())
    })
}
