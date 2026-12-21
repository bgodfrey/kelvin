// Port of KiCad 10.0.8 pcbnew/footprint.cpp, common/lib_id.cpp and the footprint parts of pcbnew/pcb_io/kicad_sexpr.

mod model;
pub use model::Model3d;

use std::collections::{BTreeSet, HashSet};

use crate::geom::V2;
use crate::kiid::Kiid;

use super::board::SEXPR_BOARD_FILE_VERSION;
use super::embedded::{EmbeddedFile, EmbeddedFileType, EmbeddedFiles, drawing_text, fonts_to_embed};
use super::footprint_variant::FootprintVariant;
use super::item::*;
use super::layer::*;
use super::lexer::{Result, Tok};
use super::out::{iu, quote, xy, Out, CTL_FOR_BOARD, CTL_OMIT_AT, CTL_OMIT_FOOTPRINT_VERSION, CTL_OMIT_INITIAL_COMMENTS, CTL_OMIT_LIBNAME, CTL_OMIT_PATH, CTL_OMIT_UUIDS};
use super::group::{resolve_groups, Group};
use super::pad::Pad;
use super::point::{cmp_points, Point};
use super::zone::{cmp_footprint_zones, Zone};
use super::padstack::ZONE_CONNECTION_INHERITED;
use super::parser::{FpFrame, Parser};
use super::shape::{poly_set_total_vertices, poly_set_vertices, ShapeType};
use super::sort::{stable_sort_by_less, str_num_cmp};
use super::text::{Field, FieldId, FpText, Text};
use super::trigo::{EdaAngle, ANGLE_0};
use super::units::{format_angle, format_double2str};

pub const FP_THROUGH_HOLE: i32 = 0x0001;
pub const FP_SMD: i32 = 0x0002;
pub const FP_EXCLUDE_FROM_POS_FILES: i32 = 0x0004;
pub const FP_EXCLUDE_FROM_BOM: i32 = 0x0008;
pub const FP_BOARD_ONLY: i32 = 0x0010;
pub const FP_DNP: i32 = 0x0040;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LibId {
    pub library: String,
    pub item: String,
}

impl LibId {
    pub fn parse(id: &str) -> LibId {
        let (library, item) = match id.find(':') {
            Some(at) => (&id[..at], &id[at + 1..]),
            None => ("", id),
        };
        let item = item.chars().map(|c| if matches!(c, ':' | '\t' | '\n' | '\r' | '\\' | '<' | '>' | '"') { '_' } else { c }).collect();
        LibId { library: library.to_string(), item }
    }

    pub fn format(&self) -> String {
        if self.library.is_empty() {
            self.item.clone()
        } else {
            format!("{}:{}", self.library, self.item)
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct UnitInfo {
    pub name: String,
    pub pins: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackupMode {
    ExpandInnerLayers,
    CustomLayers,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Footprint {
    pub fpid: LibId,
    pub initial_comments: Vec<String>,
    pub file_format_version_at_load: i32,
    pub locked: bool,
    pub placed: bool,
    pub layer: PcbLayerId,
    pub uuid: Kiid,
    pub pos: V2,
    pub orient: EdaAngle,
    pub lib_description: String,
    pub keywords: String,
    pub fields: Vec<Field>,
    pub generated_field_ids: Vec<(Kiid, Kiid)>,
    pub filters: String,
    pub path: String,
    pub sheetname: String,
    pub sheetfile: String,
    pub units: Vec<UnitInfo>,
    pub private_layers: Lset,
    pub net_tie_pad_groups: Vec<String>,
    pub duplicate_pad_numbers_are_jumpers: bool,
    pub jumper_pad_groups: Vec<BTreeSet<String>>,
    pub solder_mask_margin: Option<i32>,
    pub solder_paste_margin: Option<i32>,
    pub solder_paste_margin_ratio: Option<f64>,
    pub clearance: Option<i32>,
    pub zone_connection: i32,
    pub attributes: i32,
    pub allow_missing_courtyard: bool,
    pub allow_solder_mask_bridges: bool,
    pub stackup_mode: StackupMode,
    pub stackup_layers: Lset,
    pub drawings: Vec<Drawing>,
    pub pads: Vec<Pad>,
    pub models: Vec<Model3d>,
    pub embedded_fonts: bool,
    pub embedded_files: EmbeddedFiles,
    pub component_classes: Vec<String>,
    pub points: Vec<Point>,
    pub zones: Vec<Zone>,
    pub groups: Vec<Group>,
    pub variants: Vec<FootprintVariant>,
}

impl Footprint {
    pub fn new() -> Footprint {
        let field = |id, layer, visible| {
            let mut text = Text::new_in_footprint(V2::default(), F_CU);
            text.layer = layer;
            text.base.visible = visible;
            Field { text, id, ordinal: 0, name: String::new() }
        };
        Footprint {
            fpid: LibId::default(),
            initial_comments: Vec::new(),
            file_format_version_at_load: 0,
            locked: false,
            placed: false,
            layer: F_CU,
            uuid: Kiid::random(),
            pos: V2::default(),
            orient: ANGLE_0,
            lib_description: String::new(),
            keywords: String::new(),
            generated_field_ids: Vec::new(),
            fields: vec![
                field(FieldId::Reference, F_SILKS, true),
                field(FieldId::Value, F_FAB, true),
                field(FieldId::Datasheet, F_FAB, false),
                field(FieldId::Description, F_FAB, false),
            ],
            filters: String::new(),
            path: String::new(),
            sheetname: String::new(),
            sheetfile: String::new(),
            units: Vec::new(),
            private_layers: Lset::EMPTY,
            net_tie_pad_groups: Vec::new(),
            duplicate_pad_numbers_are_jumpers: false,
            jumper_pad_groups: Vec::new(),
            solder_mask_margin: None,
            solder_paste_margin: None,
            solder_paste_margin_ratio: None,
            clearance: None,
            zone_connection: ZONE_CONNECTION_INHERITED,
            attributes: 0,
            allow_missing_courtyard: false,
            allow_solder_mask_bridges: false,
            stackup_mode: StackupMode::ExpandInnerLayers,
            stackup_layers: Lset::of(&[F_CU, IN1_CU, B_CU]),
            drawings: Vec::new(),
            pads: Vec::new(),
            models: Vec::new(),
            embedded_fonts: false,
            embedded_files: EmbeddedFiles::new(),
            component_classes: Vec::new(),
            points: Vec::new(),
            zones: Vec::new(),
            groups: Vec::new(),
            variants: Vec::new(),
        }
    }

    fn child_items(&self) -> impl Iterator<Item = (Kiid, Lset)> + '_ {
        let fields = self.fields.iter().map(|f| (f.text.uuid, Lset::of(&[f.text.layer])));
        let pads = self.pads.iter().map(|p| (p.uuid, p.padstack.layer_set));
        let drawings = self.drawings.iter().map(|d| (d.uuid(), d.layer_set()));
        let zones = self.zones.iter().map(|z| (z.uuid, z.layers));
        let points = self.points.iter().map(|p| (p.uuid, Lset::of(&[p.layer])));
        fields.chain(pads).chain(drawings).chain(zones).chain(points)
    }

    pub fn frame(&self) -> FpFrame {
        FpFrame { pos: self.pos, orient: self.orient }
    }

    fn field_index(&self, id: FieldId) -> usize {
        self.fields.iter().position(|f| f.id == id).expect("mandatory fields exist")
    }

    pub fn field(&self, id: FieldId) -> &Field {
        &self.fields[self.field_index(id)]
    }

    pub fn reference(&self) -> &str {
        &self.fields[self.field_index(FieldId::Reference)].text.base.text
    }

    pub fn value(&self) -> &str {
        &self.fields[self.field_index(FieldId::Value)].text.base.text
    }

    pub fn field_by_name(&self, name: &str) -> Option<usize> {
        self.fields.iter().position(|f| f.name() == name)
    }

    pub fn next_field_ordinal(&self) -> i32 {
        self.fields.iter().fold(42, |ordinal, f| ordinal.max(f.ordinal + 1))
    }

    pub fn set_position(&mut self, pos: V2) {
        let delta = pos - self.pos;
        self.pos = self.pos + delta;
        for field in &mut self.fields {
            field.text.base.pos = field.text.base.pos + delta;
        }
    }

    pub fn set_orientation(&mut self, angle: EdaAngle) {
        let change = angle - self.orient;
        self.orient = angle;
        self.orient.normalize180();
        for field in &mut self.fields {
            field.text.rotate(self.pos, change);
        }
    }

    pub fn is_net_tie(&self) -> bool {
        self.net_tie_pad_groups.iter().any(|group| !group.is_empty())
    }
}

impl Default for Footprint {
    fn default() -> Footprint {
        Footprint::new()
    }
}

impl Parser<'_> {
    fn parse_local_margin(&mut self, what: &str) -> Result<Option<i32>> {
        let value = self.parse_board_units(what)?;
        self.need_right()?;
        Ok(Some(value).filter(|v| !(self.required_version <= 20240201 && *v == 0)))
    }

    pub fn parse_footprint_body(&mut self, initial_comments: Vec<String>) -> Result<Footprint> {
        let mut fp = Footprint::new();
        let defaults = [FieldId::Reference, FieldId::Value, FieldId::Datasheet, FieldId::Description]
            .map(|id| (id, fp.field(id).text.uuid));
        fp.initial_comments = initial_comments;
        let mut attributes = 0;
        let tok = self.next()?;
        if !super::lexer::Lexer::is_symbol(tok) && tok != Tok::Number {
            return Err(self.lx.expecting("symbol|number"));
        }
        let name = self.text();
        let fpid = LibId::parse(&name);

        while self.next()? != Tok::Right {
            if self.lx.cur_tok() == Tok::Left {
                self.next()?;
            }
            let token = self.keyword();
            match token.as_str() {
                "version" => {
                    let version = self.parse_int("version")?;
                    self.need_right()?;
                    self.required_version = self.required_version.max(version);
                    self.too_recent = self.required_version > crate::backplane::board_file_version();
                    self.lx.set_knows_bar(self.required_version >= 20240706);
                    fp.file_format_version_at_load = version;
                }
                "generator" => {
                    self.lx.need_symbol()?;
                    self.need_right()?;
                }
                "generator_version" => {
                    self.lx.need_symbol()?;
                    self.need_right()?;
                    if self.required_version > crate::backplane::board_file_version() {
                        return Err(self.lx.error(format!("future format version {}", self.required_version)));
                    }
                }
                "locked" => fp.locked = self.parse_maybe_absent_bool(true)?,
                "placed" => fp.placed = self.parse_maybe_absent_bool(true)?,
                "layer" => {
                    let layer = self.parse_board_item_layer()?;
                    fp.layer = if layer == B_CU { B_CU } else { F_CU };
                    self.need_right()?;
                }
                "stackup" => self.parse_footprint_stackup(&mut fp)?,
                "tedit" => {
                    self.lx.parse_hex()?;
                    self.need_right()?;
                }
                "tstamp" | "uuid" => fp.uuid = self.parse_uuid()?,
                "at" => {
                    let pos = self.parse_xy_values()?;
                    fp.set_position(pos);
                    self.next()?;
                    if self.lx.cur_tok() == Tok::Number {
                        let angle = EdaAngle(self.lx.parse_double_cur()?);
                        fp.set_orientation(angle);
                        self.need_right()?;
                    } else if self.lx.cur_tok() != Tok::Right {
                        return Err(self.lx.expecting(")"));
                    }
                }
                "transform" if crate::backplane::compatible() => self.parse_footprint_transform(&mut fp)?,
                "descr" => {
                    self.lx.need_symbol_or_number()?;
                    fp.lib_description = self.text();
                    self.need_right()?;
                }
                "tags" => {
                    self.lx.need_symbol_or_number()?;
                    fp.keywords = self.text();
                    self.need_right()?;
                }
                "property" => self.parse_footprint_property(&mut fp)?,
                "path" => {
                    self.lx.need_symbol_or_number()?;
                    fp.path = self
                        .text()
                        .split('/')
                        .filter(|step| !step.is_empty())
                        .map(|step| format!("/{}", Kiid::parse(step).unwrap_or_else(Kiid::random)))
                        .collect();
                    self.need_right()?;
                }
                "sheetname" => {
                    self.lx.need_symbol()?;
                    fp.sheetname = self.text();
                    self.need_right()?;
                }
                "sheetfile" => {
                    self.lx.need_symbol()?;
                    fp.sheetfile = self.text();
                    self.need_right()?;
                }
                "units" => self.parse_footprint_units(&mut fp)?,
                "autoplace_cost90" | "autoplace_cost180" => {
                    self.parse_int("legacy auto-place cost")?;
                    self.need_right()?;
                }
                "private_layers" => {
                    let mut layers = Lset::EMPTY;
                    while self.next()? != Tok::Right {
                        match self.layer_indices.get(self.lx.text()) {
                            Some(layer) => layers.set(*layer),
                            None => return Err(self.lx.expecting("layer name")),
                        };
                    }
                    if self.required_version < 20220427 {
                        layers.reset(EDGE_CUTS);
                        layers.reset(MARGIN);
                    }
                    fp.private_layers = layers;
                }
                "net_tie_pad_groups" => {
                    while self.next()? != Tok::Right {
                        fp.net_tie_pad_groups.push(self.text());
                    }
                }
                "duplicate_pad_numbers_are_jumpers" => {
                    fp.duplicate_pad_numbers_are_jumpers = self.parse_bool()?;
                    self.need_right()?;
                }
                "jumper_pad_groups" => {
                    let mut current: Option<usize> = None;
                    loop {
                        let tok = self.next()?;
                        if current.is_none() && tok == Tok::Right {
                            break;
                        }
                        match tok {
                            Tok::Left => {
                                fp.jumper_pad_groups.push(BTreeSet::new());
                                current = Some(fp.jumper_pad_groups.len() - 1);
                            }
                            Tok::String => {
                                if let Some(group) = current {
                                    fp.jumper_pad_groups[group].insert(self.text());
                                }
                            }
                            Tok::Right => current = None,
                            _ => return Err(self.lx.expecting("list of pad names")),
                        }
                    }
                }
                "solder_mask_margin" => fp.solder_mask_margin = self.parse_local_margin("local solder mask margin value")?,
                "solder_paste_margin" => fp.solder_paste_margin = self.parse_local_margin("local solder paste margin value")?,
                "solder_paste_ratio" | "solder_paste_margin_ratio" => {
                    let value = self.parse_double("local solder paste margin ratio value")?;
                    self.need_right()?;
                    fp.solder_paste_margin_ratio = Some(value).filter(|v| !(self.required_version <= 20240201 && *v == 0.0));
                }
                "clearance" => fp.clearance = self.parse_local_margin("local clearance value")?,
                "zone_connect" => {
                    fp.zone_connection = self.parse_int("zone connection value")?;
                    self.need_right()?;
                }
                "thermal_width" | "thermal_gap" => {
                    self.parse_board_units(&token)?;
                    self.need_right()?;
                }
                "attr" => {
                    while self.next()? != Tok::Right {
                        match self.lx.text() {
                            "virtual" => attributes |= FP_EXCLUDE_FROM_POS_FILES | FP_EXCLUDE_FROM_BOM,
                            "through_hole" => attributes |= FP_THROUGH_HOLE,
                            "smd" => attributes |= FP_SMD,
                            "board_only" => attributes |= FP_BOARD_ONLY,
                            "exclude_from_pos_files" => attributes |= FP_EXCLUDE_FROM_POS_FILES,
                            "exclude_from_bom" => attributes |= FP_EXCLUDE_FROM_BOM,
                            "allow_missing_courtyard" => fp.allow_missing_courtyard = true,
                            "dnp" => attributes |= FP_DNP,
                            "allow_soldermask_bridges" => fp.allow_solder_mask_bridges = true,
                            _ => return Err(self.lx.expecting("through_hole, smd, virtual, board_only, exclude_from_pos_files, exclude_from_bom or allow_solder_mask_bridges")),
                        }
                    }
                    fp.attributes = attributes;
                }
                "fp_text" => {
                    let frame = fp.frame();
                    match self.parse_footprint_text(&frame, fp.layer, fp.fields.len())? {
                        FpText::Field(field) if field.id == FieldId::Reference || field.id == FieldId::Value => {
                            let index = fp.field_index(field.id);
                            let ordinal = field.id as i32;
                            fp.fields[index] = Field { text: field.text, id: field.id, ordinal, name: String::new() };
                        }
                        FpText::Field(field) => fp.fields.push(field),
                        FpText::Hidden(field, source) => {
                            fp.generated_field_ids.push((field.text.uuid, source));
                            fp.fields.push(field);
                        }
                        FpText::Text(text) => fp.drawings.push(Drawing::Text(Box::new(text))),
                    }
                }
                "fp_arc" | "fp_circle" | "fp_curve" | "fp_rect" | "fp_line" | "fp_poly" => {
                    let frame = fp.frame();
                    let shape = self.parse_pcb_shape(Some(&frame))?;
                    fp.drawings.push(Drawing::Shape(shape));
                }
                "dimension" => {
                    let frame = fp.frame();
                    let dimension = self.parse_dimension(Some(&frame))?;
                    fp.drawings.push(Drawing::Dimension(Box::new(dimension)));
                }
                "fp_text_box" => {
                    let frame = fp.frame();
                    let textbox = self.parse_text_box(Some(&frame))?;
                    fp.drawings.push(Drawing::TextBox(Box::new(textbox)));
                }
                "table" => {
                    let frame = fp.frame();
                    let table = self.parse_table(Some(&frame))?;
                    fp.drawings.push(Drawing::Table(Box::new(table)));
                }
                "pad" => {
                    let frame = fp.frame();
                    let pad = self.parse_pad(&frame)?;
                    fp.pads.push(pad);
                }
                "model" => {
                    let model = self.parse_3d_model()?;
                    fp.models.push(model);
                }
                "embedded_fonts" => {
                    fp.embedded_fonts = self.parse_bool()?;
                    self.need_right()?;
                }
                "embedded_files" => self.parse_embedded_files(&mut fp.embedded_files)?,
                "point" => {
                    let point = self.parse_point()?;
                    let lib_frame = self.required_version >= crate::backplane::FIRST_FP_AFFINE_TRANSFORM;
                    fp.points.push(if lib_frame { super::footprint_transform::point_in_board_frame(&fp, point) } else { point });
                }
                "image" => fp.drawings.push(Drawing::ReferenceImage(self.parse_reference_image()?)),
                "barcode" => fp.drawings.push(Drawing::Barcode(self.parse_barcode()?)),
                "zone" => {
                    let zone = self.parse_zone()?;
                    if zone.total_vertices() > 0 {
                        fp.zones.push(zone);
                    }
                }
                "component_classes" => {
                    let mut names = BTreeSet::new();
                    while self.next()? != Tok::Right {
                        if self.lx.cur_tok() != Tok::Left {
                            return Err(self.lx.expecting("("));
                        }
                        self.next()?;
                        if !self.is("class") {
                            return Err(self.lx.expecting("class"));
                        }
                        self.lx.need_symbol_or_number()?;
                        names.insert(self.text());
                        self.need_right()?;
                    }
                    if self.board.is_some() {
                        fp.component_classes = names.into_iter().collect();
                    }
                }
                "group" => fp.groups.push(self.parse_group()?),
                "variant" => self.parse_footprint_variant(&mut fp)?,
                _ => return Err(self.lx.error(format!("not yet supported in a footprint: '{token}'"))),
            }
        }

        let scope: HashSet<Kiid> = fp.child_items().map(|(uuid, _)| uuid).collect();
        resolve_groups(&mut fp.groups, &mut [], &scope);

        if let Some(board) = self.board.as_ref() {
            if fp.stackup_mode == StackupMode::ExpandInnerLayers {
                let copper = Lset::all_cu_mask(board.copper_layer_count);
                for pad in &mut fp.pads {
                    if pad.attribute == super::pad::PadAttrib::Pth {
                        pad.padstack.layer_set = pad.padstack.layer_set.or(copper);
                    }
                }
            }
        }
        if self.required_version < 20200826 && attributes == 0 {
            attributes |= FP_THROUGH_HOLE;
        }
        if self.required_version <= super::LEGACY_NET_TIES && fp.keywords.starts_with("net tie") {
            let group = fp.pads.iter().map(|p| p.number.as_str()).collect::<Vec<_>>().join(", ");
            if !group.is_empty() {
                fp.net_tie_pad_groups.push(group);
            }
        }
        fp.attributes = attributes;
        fp.fpid = fpid;
        fp.drawings.shrink_to_fit();
        fp.pads.shrink_to_fit();
        for (id, uuid) in defaults {
            if fp.field(id).text.uuid == uuid {
                fp.generated_field_ids.push((uuid, Kiid::NIL));
            }
        }
        fp.fields.shrink_to_fit();
        Ok(fp)
    }

    fn parse_footprint_property(&mut self, fp: &mut Footprint) -> Result<()> {
        self.lx.need_symbol()?;
        let name = self.text();
        self.lx.need_symbol()?;
        let value = self.text();
        if self.required_version < 20230620 {
            match name.as_str() {
                "ki_keywords" | "ki_locked" => return self.need_right(),
                "ki_description" => {
                    let index = fp.field_index(FieldId::Description);
                    fp.fields[index].text.base.text = value;
                    return self.need_right();
                }
                "Sheetfile" | "Sheet file" => {
                    fp.sheetfile = value;
                    return self.need_right();
                }
                "Sheetname" | "Sheet name" => {
                    fp.sheetname = value;
                    return self.need_right();
                }
                _ => {}
            }
        }
        let frame = fp.frame();
        let legacy = self.required_version < 20230620;
        let detached = |p: &mut Parser, id| -> Result<()> {
            let mut text = Text::new_in_footprint(frame.pos, fp.layer);
            text.base.visible = !legacy;
            let mut field = Field { text, id, ordinal: 0, name: String::new() };
            p.parse_pcb_text_effects(&mut field.text, Some(&frame), false)
        };
        if name == "ki_fp_filters" {
            fp.filters = value;
            return detached(self, FieldId::User);
        }
        if name == "Footprint" {
            return detached(self, FieldId::Footprint);
        }
        let index = match fp.field_by_name(&name) {
            Some(index) => {
                fp.fields[index].text.base.text = value;
                index
            }
            None => {
                let ordinal = fp.next_field_ordinal();
                let mut text = Text::new_in_footprint(frame.pos, fp.layer);
                text.base.text = value;
                text.layer = if fp.layer == F_CU { F_FAB } else { B_FAB };
                if let Some(board) = self.board.as_ref() {
                    let defaults = board.design.fab_text;
                    text.base.set_text_size(defaults.size);
                    text.base.stroke_width = defaults.thickness;
                    text.base.italic = defaults.italic;
                    text.base.keep_upright = defaults.upright;
                    text.base.mirrored = text.layer.is_back();
                }
                fp.fields.push(Field { text, id: FieldId::User, ordinal, name });
                fp.fields.len() - 1
            }
        };
        fp.fields[index].text.base.visible = !legacy;
        let mut text = std::mem::replace(&mut fp.fields[index].text, Text::new_on_board());
        let result = self.parse_pcb_text_effects(&mut text, Some(&frame), false);
        fp.fields[index].text = text;
        result
    }

    fn parse_footprint_units(&mut self, fp: &mut Footprint) -> Result<()> {
        let mut units = Vec::new();
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() == Tok::Left {
                self.next()?;
            }
            if !self.is("unit") {
                self.skip_current()?;
                continue;
            }
            let mut info = UnitInfo { name: String::new(), pins: Vec::new() };
            while self.next()? != Tok::Right {
                if self.lx.cur_tok() == Tok::Left {
                    self.next()?;
                }
                if self.is("name") {
                    self.lx.need_symbol_or_number()?;
                    info.name = self.text();
                    self.need_right()?;
                } else if self.is("pins") {
                    loop {
                        let tok = self.next()?;
                        if tok == Tok::Right {
                            break;
                        }
                        if tok == Tok::String || tok == Tok::Number {
                            info.pins.push(self.text());
                        } else {
                            return Err(self.lx.expecting("pin number"));
                        }
                    }
                } else {
                    self.skip_current()?;
                }
            }
            units.push(info);
        }
        if !units.is_empty() {
            fp.units = units;
        }
        Ok(())
    }

    fn parse_footprint_stackup(&mut self, fp: &mut Footprint) -> Result<()> {
        let mut layers = Lset::EMPTY;
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() != Tok::Left {
                return Err(self.lx.expecting("("));
            }
            self.next()?;
            if !self.is("layer") {
                return Err(self.lx.expecting("layer"));
            }
            self.lx.need_symbol()?;
            match self.layer_indices.get(self.lx.text()) {
                Some(layer) => layers.set(*layer),
                None => return Err(self.lx.expecting("layer name")),
            };
            self.need_right()?;
        }
        fp.stackup_mode = StackupMode::CustomLayers;
        fp.stackup_layers = layers;
        Ok(())
    }
}

pub(crate) fn cmp_drawings(a: &Drawing, b: &Drawing) -> bool {
    if a.kicad_type() != b.kicad_type() {
        return a.kicad_type() < b.kicad_type();
    }
    if a.layer() != b.layer() {
        return a.layer() < b.layer();
    }
    let pt = |p: V2, q: V2| if p.x != q.x { Some(p.x < q.x) } else if p.y != q.y { Some(p.y < q.y) } else { None };
    match (a, b) {
        (Drawing::Shape(sa), Drawing::Shape(sb)) => {
            let (ea, eb) = (&sa.base, &sb.base);
            if ea.shape != eb.shape {
                return ea.shape < eb.shape;
            }
            if ea.shape != ShapeType::Poly {
                if let Some(r) = pt(ea.start, eb.start).or_else(|| pt(ea.end, eb.end)) {
                    return r;
                }
            }
            match ea.shape {
                ShapeType::Arc => {
                    if let Some(r) = pt(ea.arc_center, eb.arc_center) {
                        return r;
                    }
                }
                ShapeType::Bezier => {
                    if let Some(r) = pt(ea.bezier_c1, eb.bezier_c1).or_else(|| pt(ea.bezier_c2, eb.bezier_c2)) {
                        return r;
                    }
                }
                ShapeType::Poly => {
                    let (na, nb) = (poly_set_total_vertices(&ea.poly), poly_set_total_vertices(&eb.poly));
                    if na != nb {
                        return na < nb;
                    }
                    for (p, q) in poly_set_vertices(&ea.poly).zip(poly_set_vertices(&eb.poly)) {
                        if let Some(r) = pt(p, q) {
                            return r;
                        }
                    }
                }
                _ => {}
            }
            if ea.stroke.width != eb.stroke.width {
                return ea.stroke.width < eb.stroke.width;
            }
        }
        (Drawing::Text(ta), Drawing::Text(tb)) => {
            let (ea, eb) = (&ta.base, &tb.base);
            if let Some(r) = pt(ea.pos, eb.pos) {
                return r;
            }
            if ea.angle != eb.angle {
                return ea.angle < eb.angle;
            }
            if let Some(r) = pt(ea.size, eb.size) {
                return r;
            }
            if ea.stroke_width != eb.stroke_width {
                return ea.stroke_width < eb.stroke_width;
            }
            if ea.bold != eb.bold {
                return !ea.bold;
            }
            if ea.italic != eb.italic {
                return !ea.italic;
            }
            if ea.mirrored != eb.mirrored {
                return !ea.mirrored;
            }
            if ea.line_spacing != eb.line_spacing {
                return ea.line_spacing < eb.line_spacing;
            }
            if ea.text != eb.text {
                return ea.text < eb.text;
            }
        }
        _ => {}
    }
    a.uuid() < b.uuid()
}

pub(crate) fn cmp_pads(a: &Pad, b: &Pad, frame: &FpFrame) -> bool {
    if a.number != b.number {
        return str_num_cmp(&a.number, &b.number) < 0;
    }
    let (pa, pb) = (a.fp_relative_position(Some(frame)), b.fp_relative_position(Some(frame)));
    if pa.x != pb.x {
        return pa.x < pb.x;
    }
    if pa.y != pb.y {
        return pa.y < pb.y;
    }
    use super::padstack::PadstackMode::*;
    let check = if b.padstack.mode == Custom || (b.padstack.mode == FrontInnerBack && a.padstack.mode == Normal) { b } else { a };
    let mut matches: Option<bool> = None;
    for layer in check.padstack.unique_layers() {
        let (sa, sb) = (a.size(layer), b.size(layer));
        if sa.x != sb.x {
            matches = Some(sa.x < sb.x);
        } else if sa.y != sb.y {
            matches = Some(sa.y < sb.y);
        } else if a.shape(layer) != b.shape(layer) {
            matches = Some(a.shape(layer) < b.shape(layer));
        }
    }
    if let Some(r) = matches {
        return r;
    }
    if a.padstack.layer_set != b.padstack.layer_set {
        return a.padstack.layer_set.seq() < b.padstack.layer_set.seq();
    }
    a.uuid < b.uuid
}

impl Out<'_> {
    pub fn format_footprint(&mut self, fp: &Footprint, board_cu_stack: Option<&[PcbLayerId]>) {
        if self.ctl & CTL_OMIT_INITIAL_COMMENTS == 0 {
            for comment in &fp.initial_comments {
                self.print(&format!("{comment}\n"));
            }
        }
        if self.ctl & CTL_OMIT_LIBNAME != 0 {
            self.print(&format!("(footprint {}", quote(&fp.fpid.item)));
        } else {
            self.print(&format!("(footprint {}", quote(&fp.fpid.format())));
        }
        if self.ctl & CTL_OMIT_FOOTPRINT_VERSION == 0 {
            self.print(&format!(
                "(version {SEXPR_BOARD_FILE_VERSION}) (generator \"pcbnew\") (generator_version {})",
                quote(super::board::MAJOR_MINOR_VERSION)
            ));
        }
        if fp.locked {
            self.format_bool("locked", true);
        }
        if fp.placed {
            self.format_bool("placed", true);
        }
        self.format_layer(fp.layer, false);
        if self.ctl & CTL_OMIT_UUIDS == 0 {
            self.format_uuid(&fp.uuid);
        }
        if self.ctl & CTL_OMIT_AT == 0 {
            let angle = if fp.orient.is_zero() { String::new() } else { format_angle(fp.orient.0) };
            self.print(&format!("(at {} {angle})", xy(fp.pos)));
        }
        if !fp.lib_description.is_empty() {
            self.print(&format!("(descr {})", quote(&fp.lib_description)));
        }
        if !fp.keywords.is_empty() {
            self.print(&format!("(tags {})", quote(&fp.keywords)));
        }
        let frame = fp.frame();
        for field in &fp.fields {
            self.print(&format!("(property {} {}", quote(&field.name()), quote(&field.text.base.text)));
            self.format_text(&field.text, Some(&frame), Some(fp), true);
            self.print(")");
        }
        if !fp.component_classes.is_empty() {
            self.print("(component_classes");
            for name in &fp.component_classes {
                self.print(&format!("(class {})", quote(name)));
            }
            self.print(")");
        }
        if !fp.filters.is_empty() {
            self.print(&format!("(property ki_fp_filters {})", quote(&fp.filters)));
        }
        if self.ctl & CTL_OMIT_PATH == 0 && !fp.path.is_empty() {
            self.print(&format!("(path {})", quote(&fp.path)));
        }
        if !fp.sheetname.is_empty() {
            self.print(&format!("(sheetname {})", quote(&fp.sheetname)));
        }
        if !fp.sheetfile.is_empty() {
            self.print(&format!("(sheetfile {})", quote(&fp.sheetfile)));
        }
        if !fp.units.is_empty() {
            self.print("(units");
            for unit in &fp.units {
                self.print(&format!("(unit (name {})", quote(&unit.name)));
                self.print("(pins");
                for pin in &unit.pins {
                    self.print(&format!(" {}", quote(pin)));
                }
                self.print(")");
                self.print(")");
            }
            self.print(")");
        }
        if let Some(v) = fp.solder_mask_margin {
            self.print(&format!("(solder_mask_margin {})", iu(v)));
        }
        if let Some(v) = fp.solder_paste_margin {
            self.print(&format!("(solder_paste_margin {})", iu(v)));
        }
        if let Some(v) = fp.solder_paste_margin_ratio {
            self.print(&format!("(solder_paste_margin_ratio {})", format_double2str(v)));
        }
        if let Some(v) = fp.clearance {
            self.print(&format!("(clearance {})", iu(v)));
        }
        if fp.zone_connection != ZONE_CONNECTION_INHERITED {
            self.print(&format!("(zone_connect {})", fp.zone_connection));
        }
        if fp.attributes != 0 || fp.allow_missing_courtyard || fp.allow_solder_mask_bridges {
            self.print("(attr");
            let a = fp.attributes;
            for (flag, name) in [(FP_SMD, " smd"), (FP_THROUGH_HOLE, " through_hole"), (FP_BOARD_ONLY, " board_only"), (FP_EXCLUDE_FROM_POS_FILES, " exclude_from_pos_files"), (FP_EXCLUDE_FROM_BOM, " exclude_from_bom")] {
                if a & flag != 0 {
                    self.print(name);
                }
            }
            if fp.allow_missing_courtyard {
                self.print(" allow_missing_courtyard");
            }
            if a & FP_DNP != 0 {
                self.print(" dnp");
            }
            if fp.allow_solder_mask_bridges {
                self.print(" allow_soldermask_bridges");
            }
            self.print(")");
        }
        if fp.stackup_mode != StackupMode::ExpandInnerLayers {
            self.print("(stackup");
            for layer in fp.stackup_layers.seq() {
                self.print(&format!("(layer {})", quote(&layer.name())));
            }
            self.print(")");
        }
        if fp.private_layers.any() {
            self.print("(private_layers");
            for layer in fp.private_layers.seq() {
                self.print(&format!(" {}", quote(&layer.name())));
            }
            self.print(")");
        }
        if fp.is_net_tie() {
            self.print("(net_tie_pad_groups");
            for group in &fp.net_tie_pad_groups {
                self.print(&format!(" {}", quote(group)));
            }
            self.print(")");
        }
        self.format_bool("duplicate_pad_numbers_are_jumpers", fp.duplicate_pad_numbers_are_jumpers);
        if !fp.jumper_pad_groups.is_empty() {
            self.print("(jumper_pad_groups");
            for group in &fp.jumper_pad_groups {
                self.print("(");
                for name in group {
                    self.print(&format!("{} ", quote(name)));
                }
                self.print(")");
            }
            self.print(")");
        }

        let mut drawings: Vec<&Drawing> = fp.drawings.iter().collect();
        stable_sort_by_less(&mut drawings, &|a: &&Drawing, b: &&Drawing| cmp_drawings(a, b));
        let mut pads: Vec<&Pad> = fp.pads.iter().collect();
        stable_sort_by_less(&mut pads, &|a: &&Pad, b: &&Pad| cmp_pads(a, b, &frame));
        for drawing in drawings {
            match drawing {
                Drawing::Shape(shape) => self.format_shape(shape, Some(&frame)),
                Drawing::Text(text) => self.format_text(text, Some(&frame), Some(fp), false),
                Drawing::Dimension(dimension) => self.format_dimension(dimension),
                Drawing::Target(target) => self.format_target(target),
                Drawing::TextBox(textbox) => self.format_text_box(textbox, Some(&frame)),
                Drawing::ReferenceImage(image) => self.format_reference_image(image),
                Drawing::Table(table) => self.format_table(table, Some(&frame)),
                Drawing::Barcode(barcode) => self.format_barcode(barcode),
            }
        }
        let mut points: Vec<&Point> = fp.points.iter().collect();
        stable_sort_by_less(&mut points, &cmp_points);
        for point in points {
            self.format_point(point);
        }
        for pad in pads {
            self.format_pad(pad, Some(&frame), board_cu_stack);
        }
        let mut zones: Vec<&Zone> = fp.zones.iter().collect();
        stable_sort_by_less(&mut zones, &cmp_footprint_zones);
        for zone in zones {
            self.format_zone(zone);
        }
        self.format_groups(&fp.groups, &fp.child_items().collect());
        self.format_footprint_variants(fp);
        self.format_bool("embedded_fonts", fp.embedded_fonts);
        let for_board = self.ctl & CTL_FOR_BOARD != 0;
        let library_drops_fonts = !for_board && !fp.embedded_fonts;
        let fonts = if !for_board && fp.embedded_fonts {
            let texts = fp.drawings.iter().filter_map(drawing_text).chain(fp.fields.iter().map(|field| &field.text.base));
            fonts_to_embed(&fp.embedded_files, texts)
        } else {
            EmbeddedFiles::new()
        };
        let mut files: Vec<&EmbeddedFile> = fp
            .embedded_files
            .values()
            .chain(fonts.values())
            .filter(|file| !(library_drops_fonts && file.file_type == EmbeddedFileType::Font))
            .collect();
        files.sort_by(|a, b| a.name.cmp(&b.name));
        if !files.is_empty() {
            self.format_embedded_files(files.into_iter(), !for_board);
        }
        for model in &fp.models {
            self.format_3d_model(model);
        }
        self.print(")");
    }
}
