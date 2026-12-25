// Port of KiCad 10.0.8 pcbnew/tools/drawing_tool.cpp (PlaceImportedGraphics) and pcbnew/import_gfx/dialog_import_graphics.cpp
// (TransferDataFromWindow).

use crate::core::FileArg;
use std::path::Path;

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::vector2d::V2D;
use crate::import_gfx::dxf::{DXF_IMPORT_UNIT_CHOICES, DxfImportUnits};
use crate::import_gfx::import_mgr::{self, GfxFileT};
use crate::import_gfx::{self, pcb::PcbImporter};
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::fix_board_shape::connect_board_shapes;
use crate::pcb::footprint_editor::holder_board;
use crate::pcb::group::Group;
use crate::pcb::item::Drawing;
use crate::pcb::item_bbox::drawing_bbox;
use crate::pcb::shape::EdaShape;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::footprint_edit::{footprint_document, modify_footprint};
use super::pcb_draw::{DOCUMENT, checked_point, drawing_layer_of};
use super::pcb_item::{BoardItem, position};
use super::CommandError;

pub(super) const IMPORT_GRAPHICS: CommandDef = CommandDef {
    name: "board.import_graphics",
    effects: &[],
    title: "Import Graphics",
    description: "Imports the graphic shapes of an SVG or DXF file as board graphics on a layer, as KiCad's Import \
                  Graphics does: an SVG file is read in millimetres at 96 dpi, a DXF file in the units of its header \
                  (or the `units` argument when it has none); the result is multiplied by the scale; open shapes that meet \
                  are joined within the tolerance; two items or more go in one group. With `at` the top left item \
                  lands on that point, as the interactive placement does; with `origin` the import offset is set, as \
                  the dialog's Place at does; with neither the file's own coordinates stay. Example: {\"file\":\"outline.dxf\",\"layer\":\"Edge.Cuts\",\"units\":\"Millimeters\",\"at\":[50000000,50000000]}.",
    args: &[
        ArgDef::new("file", ArgKind::Text, "The SVG or DXF file path; a relative name is relative to the project folder.").file(FileArg::Path).required(),
        ArgDef::new("layer", ArgKind::Text, "The layer for the graphics: a layer name of the board (or footprint), such as Dwgs.User.").required(),
        ArgDef::new("source_layer", ArgKind::Text, "DXF only: import the shapes of this layer of the file alone. Omit for all layers."),
        ArgDef::new("scale", ArgKind::Number, "The import scale, positive.").default("1.0"),
        ArgDef::new("units", ArgKind::Text, "DXF only, for a file whose header gives no unit: Inches, Feet, Millimeters, Centimeter or Mils, matched without regard to case.").default("\"Inches\""),
        ArgDef::new("line_width", ArgKind::Number, "DXF only: the line width in millimetres for items that have none.").default("0.2"),
        ArgDef::new("at", ArgKind::Point, "A point [x, y] in nanometres where the top left item lands (applied after origin). Omit to keep the coordinates from the file and origin."),
        ArgDef::new("origin", ArgKind::Point, "The import offset, [x, y] in nanometres: the file's origin is placed here. Omit for no offset."),
        ArgDef::new("group", ArgKind::Bool, "Put the items in one group.").default("true"),
        ArgDef::new("fix_discontinuities", ArgKind::Bool, "Trim and extend open shapes so that their ends meet.").default("true"),
        ArgDef::new("tolerance", ArgKind::Integer, "With fix_discontinuities: the distance in nanometres within which open shape ends are joined.").default("1000000"),
        DOCUMENT,
    ],
    kicad_actions: &["pcbnew.InteractiveDrawing.placeImportedGraphics", "pcbnew.InteractiveDrawing.ddImportGraphics"],
    run: import_graphics,
};

pub struct Imported {
    pub items: Vec<Drawing>,
    pub group: bool,
    pub anchor: V2,
    pub bounds: Box2I,
}

pub fn import_preview(design: &Design, json: &serde_json::Value) -> Result<Imported, CommandError> {
    build(design, &Args::parse(IMPORT_GRAPHICS.args, json)?)
}

fn holder_of(design: &Design, args: &Args) -> Result<Option<Board>, CommandError> {
    let Some(name) = args.opt_text("document") else { return Ok(None) };
    let doc = footprint_document(design, name)?;
    Ok(Some(holder_board(design.footprint(doc), None, &design.footprint_editor.settings)))
}

pub(super) struct Source {
    pub data: Vec<u8>,
    pub dxf: bool,
}

pub(super) fn read_source(design: &Design, args: &Args) -> Result<Source, CommandError> {
    let name = args.text("file");
    if name.is_empty() {
        return Err(CommandError::bad_argument("file", "Select a file to import."));
    }
    let path = Path::new(name);
    let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or("");
    let Some(plugin) = import_mgr::get_plugin_by_ext(extension) else {
        return Err(CommandError::bad_argument("file", "There is no plugin to handle this file type: Kelvin imports SVG and DXF files."));
    };
    let path = if path.is_absolute() { path.to_path_buf() } else { design.dir.join(path) };
    let data = std::fs::read(&path).map_err(|_| CommandError::argument("file", format!("Could not read '{name}'.")))?;
    Ok(Source { data, dxf: plugin.file_type == GfxFileT::Dxf })
}

pub(super) fn dxf_units(args: &Args) -> Result<DxfImportUnits, CommandError> {
    let wanted = args.text("units");
    DXF_IMPORT_UNIT_CHOICES
        .iter()
        .find(|(_, name)| name.eq_ignore_ascii_case(wanted))
        .map(|choice| choice.0)
        .ok_or_else(|| CommandError::argument("units", format!("'{wanted}' is not a unit: Inches, Feet, Millimeters, Centimeter or Mils.")))
}

pub(super) fn nothing_found(messages: &[String]) -> CommandError {
    let warnings: String = messages.iter().map(|warning| format!("{warning}\n")).collect();
    CommandError::argument("file", format!("{warnings}No graphic items found in file."))
}

fn build(design: &Design, args: &Args) -> Result<Imported, CommandError> {
    let layer = drawing_layer_of(design, args)?;
    let holder = holder_of(design, args)?;
    let board = holder.as_ref().unwrap_or_else(|| design.pcb());
    let scale = args.number("scale");
    if scale <= 0.0 {
        return Err(CommandError::bad_argument("scale", "Import scale must be a positive number."));
    }
    let source = read_source(design, args)?;
    let dxf = source.dxf;
    let mut importer = PcbImporter::new(layer);
    importer.line_width_mm = 0.0;
    let mut unit = DxfImportUnits::Default;
    if dxf {
        unit = dxf_units(args)?;
        importer.line_width_mm = (args.number("line_width") * 1.0e6).round() / 1.0e6;
    }
    let data = source.data;
    if let Some([x, y]) = args.opt_point("origin") {
        let iu_to_mm = 1.0 / importer.millimeter_to_iu;
        importer.import_offset_mm = V2D::new(x as f64 / scale * iu_to_mm, y as f64 / scale * iu_to_mm);
    }
    if dxf {
        import_gfx::import_dxf(&data, scale, &mut importer, unit, args.opt_text("source_layer"))?;
    } else {
        import_gfx::import_svg(&data, scale, &mut importer);
    }
    if importer.items.is_empty() {
        return Err(nothing_found(&importer.messages));
    }
    let mut items = importer.items;

    if args.bool("fix_discontinuities") {
        let tolerance = i32::try_from(args.int("tolerance")).unwrap_or(i32::MAX);
        let mut bases: Vec<EdaShape> = items.iter().filter_map(|item| if let Drawing::Shape(shape) = item { Some(shape.base.clone()) } else { None }).collect();
        connect_board_shapes(&mut bases, tolerance);
        let mut bases = bases.into_iter();
        for item in &mut items {
            if let (Drawing::Shape(shape), Some(base)) = (item, bases.next()) {
                shape.base = base;
            }
        }
    }

    let group = args.bool("group") && items.len() >= 2;
    let anchor = top_left_position(board, &items, group);
    let mut bounds = Box2I::default();
    for item in &items {
        if let Some(bbox) = drawing_bbox(board, None, item) {
            bounds.merge(&bbox);
        }
    }
    Ok(Imported { items, group, anchor, bounds })
}

fn import_graphics(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let Imported { mut items, group, anchor, .. } = build(commit.design(), args)?;
    if let Some(at) = args.opt_point("at") {
        let delta = checked_point("at", at)? - anchor;
        for item in &mut items {
            match item {
                Drawing::Shape(shape) => shape.base.move_by(delta),
                Drawing::Text(text) => text.base.pos += delta,
                _ => {}
            }
        }
    }

    let members: Vec<Kiid> = items.iter().map(Drawing::uuid).collect();
    let group = group.then(|| Group { name: String::new(), uuid: Kiid::random(), locked: false, lib_id: None, members });
    if let Some(name) = args.opt_text("document") {
        let doc = footprint_document(commit.design(), name)?;
        return modify_footprint(commit, doc, |footprint| {
            footprint.drawings.extend(items);
            footprint.groups.extend(group);
            Ok(())
        });
    }
    for item in items {
        commit.add(DocId::Board, Item::Board(BoardItem::Drawing(item)))?;
    }
    if let Some(group) = group {
        commit.add(DocId::Board, Item::Board(BoardItem::Group(group)))?;
    }
    Ok(())
}

fn top_left_position(board: &Board, items: &[Drawing], group: bool) -> V2 {
    let mut candidates: Vec<V2> = Vec::new();
    if group {
        let mut bounds = Box2I::default();
        for item in items {
            if let Some(bbox) = drawing_bbox(board, None, item) {
                bounds.merge(&bbox);
            }
        }
        candidates.push(bounds.centre());
    }
    for item in items {
        if let Some(at) = position(BoardItem::Drawing(item.clone()).as_ref()) {
            candidates.push(at);
        }
    }
    let mut top_left = candidates[0];
    for &candidate in &candidates[1..] {
        if candidate.x < top_left.x || (candidate.x == top_left.x && candidate.y < top_left.y) {
            top_left = candidate;
        }
    }
    top_left
}
