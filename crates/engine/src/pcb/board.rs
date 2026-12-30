// Port of KiCad 10.0.8 pcbnew/board.cpp (the fields the board file holds), parseBOARD_unchecked and the board-level parsers of pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr_parser.cpp, and format( const BOARD* ) of pcb_io_kicad_sexpr.cpp.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::drawing_sheet::{PageInfo, TitleBlock};
use crate::kiid::Kiid;

use super::board_pieces::is_piece_item;
use super::embedded::{EmbeddedFile, EmbeddedFileType, EmbeddedFiles, drawing_text, fonts_to_embed};
use super::footprint::Footprint;
use super::shared::Shared;
use super::generator::Generator;
use super::group::{groups_sanity_check, resolve_groups, Group};
use super::item::Drawing;
use super::layer::{LayerType, Lset, PcbLayerId, *};
use super::lexer::{Lexer, PcbError, Result, Tok};
use super::out::{iu, quote, Out};
use super::parser::{Keyword, Parser};
use super::plot::PlotParams;
use super::point::{cmp_points, Point};
use super::zone::{ptr_cmp_zones, Zone};
use super::setup::DesignSettings;
use super::legacy_settings::{LegacyNetClass, LegacySettings};
use super::sort::{ordered_set_by_less, stable_sort_by_less};
use super::track::{cmp_tracks, BoardTrack};

pub const SEXPR_BOARD_FILE_VERSION: i32 = 20260206;
pub const MAJOR_MINOR_VERSION: &str = "10.0";
const BOARD_FILE_HOST_VERSION: i32 = 20200825;
const DEFAULT_VARIANT_NAME: &str = "< Default >";
const DEFAULT_COPPER_LAYER_COUNT: i32 = 2;
const DEFAULT_USER_DEFINED_LAYER_COUNT: i32 = 4;
const PIECE_TRIES: u32 = 4;

#[derive(Debug, Clone)]
pub struct Board {
    pub file_format_version_at_load: i32,
    pub generator: String,
    pub legacy_teardrops: bool,
    pub page: PageInfo,
    pub title_block: TitleBlock,
    pub layers: Vec<LayerDescr>,
    pub enabled_layers: Lset,
    pub copper_layer_count: i32,
    pub design: DesignSettings,
    pub plot_params: PlotParams,
    pub properties: BTreeMap<String, String>,
    pub variants: Vec<BoardVariant>,
    pub current_variant: String,
    pub nets: Vec<String>,
    pub footprints: Vec<Shared<Footprint>>,
    pub drawings: Shared<Vec<Drawing>>,
    pub tracks: Shared<Vec<BoardTrack>>,
    pub embedded_fonts: bool,
    pub embedded_files: EmbeddedFiles,
    pub points: Vec<Point>,
    pub zones: Vec<Shared<Zone>>,
    pub groups: Vec<Group>,
    pub generators: Vec<Generator>,
    pub markers: Vec<super::marker::PcbMarker>,
    pub plan: std::sync::Arc<super::plan::BoardPlan>,
    pub legacy: Box<LegacySettings>,
    pub file_name: String,
    pub project: Option<super::text_vars::BoardProject>,
    pub zone_triangulations: super::connectivity::algo::ZoneTriangulations,
    pub kicad11: Option<std::sync::Arc<crate::kicad11::Origin>>,
}

impl Default for Board {
    fn default() -> Board {
        let layers = (0..PCB_LAYER_ID_COUNT)
            .map(|id| {
                let layer = PcbLayerId(id);
                let layer_type = if layer.is_copper() {
                    LayerType::Signal
                } else if id >= USER_1.0 && id & 1 == 1 {
                    LayerType::Aux
                } else {
                    LayerType::Undefined
                };
                LayerDescr { name: layer.name(), user_name: String::new(), layer_type, visible: true }
            })
            .collect();
        Board {
            file_format_version_at_load: crate::backplane::board_file_version(),
            generator: String::new(),
            legacy_teardrops: false,
            page: PageInfo::default(),
            title_block: TitleBlock::default(),
            layers,
            enabled_layers: Lset::all_cu_mask(DEFAULT_COPPER_LAYER_COUNT).or(Lset::of(
                &(0..USER_1.0 + 2 * DEFAULT_USER_DEFINED_LAYER_COUNT)
                    .map(PcbLayerId)
                    .filter(|layer| !layer.is_copper())
                    .collect::<Vec<_>>(),
            )),
            copper_layer_count: DEFAULT_COPPER_LAYER_COUNT,
            design: DesignSettings::default(),
            plot_params: PlotParams::default(),
            properties: BTreeMap::new(),
            variants: Vec::new(),
            current_variant: String::new(),
            nets: vec![String::new()],
            footprints: Vec::new(),
            drawings: Shared::default(),
            tracks: Shared::default(),
            embedded_fonts: false,
            embedded_files: EmbeddedFiles::new(),
            points: Vec::new(),
            zones: Vec::new(),
            groups: Vec::new(),
            generators: Vec::new(),
            markers: Vec::new(),
            plan: Default::default(),
            legacy: Box::default(),
            file_name: String::new(),
            project: None,
            zone_triangulations: Default::default(),
            kicad11: None,
        }
    }
}

pub(crate) fn indices<T>(items: &[T]) -> std::ops::Range<u32> {
    0..items.len() as u32
}

impl Board {
    pub fn track(&self, index: u32) -> &BoardTrack {
        &self.tracks[index as usize]
    }

    pub fn drawing(&self, index: u32) -> &Drawing {
        &self.drawings[index as usize]
    }

    pub fn zone(&self, index: u32) -> &Shared<Zone> {
        &self.zones[index as usize]
    }

    pub fn footprint(&self, index: u32) -> &Shared<Footprint> {
        &self.footprints[index as usize]
    }

    pub fn pad(&self, footprint: u32, pad: u32) -> &super::pad::Pad {
        &self.footprint(footprint).pads[pad as usize]
    }

    pub fn is_layer_enabled(&self, layer: PcbLayerId) -> bool {
        self.enabled_layers.contains(layer)
    }

    pub fn set_enabled_layers(&mut self, mask: Lset) {
        let mut enabled = mask;
        for layer in [B_CU, F_CU, B_CRTYD, F_CRTYD, EDGE_CUTS, MARGIN] {
            enabled.set(layer);
        }
        self.enabled_layers = enabled;
        self.copper_layer_count = mask.clear_non_copper_layers().count() as i32;
    }

    pub fn set_copper_layer_count(&mut self, count: i32) {
        self.copper_layer_count = count;
        self.enabled_layers = self.enabled_layers.without(Lset::all_cu());
        if count > 0 {
            self.enabled_layers = self.enabled_layers.or(Lset::all_cu_mask(count));
        }
    }

    pub fn layer_name(&self, layer: PcbLayerId) -> String {
        if self.is_layer_enabled(layer) {
            let descr = &self.layers[layer.0 as usize];
            if !descr.user_name.is_empty() {
                return descr.user_name.clone();
            }
        }
        layer.standard_name()
    }

    pub fn power_layers(&self) -> Vec<PcbLayerId> {
        self.enabled_layers.cu_stack().into_iter().filter(|&layer| self.layer_type(layer) == LayerType::Power).collect()
    }

    pub fn layer_type(&self, layer: PcbLayerId) -> LayerType {
        if self.is_layer_enabled(layer) {
            return self.layers[layer.0 as usize].layer_type;
        }
        if layer.0 >= USER_1.0 && !layer.is_copper() {
            LayerType::Aux
        } else if layer.is_copper() {
            LayerType::Signal
        } else {
            LayerType::Undefined
        }
    }

    pub fn net_name(&self, code: i32) -> &str {
        usize::try_from(code).ok().and_then(|c| self.nets.get(c)).map(String::as_str).unwrap_or("")
    }

    fn child_items(&self) -> impl Iterator<Item = (Kiid, Lset)> + '_ {
        let (count, front, back) = (self.copper_layer_count, self.design.tent_vias_front, self.design.tent_vias_back);
        let footprints = self.footprints.iter().map(|f| (f.uuid, Lset::of(&[f.layer])));
        let drawings = self.drawings.iter().map(|d| (d.uuid(), d.layer_set()));
        let tracks = self.tracks.iter().map(move |t| (t.uuid(), t.layer_set(count, front, back)));
        let zones = self.zones.iter().map(|z| (z.uuid, z.layers));
        let points = self.points.iter().map(|p| (p.uuid, Lset::of(&[p.layer])));
        footprints.chain(drawings).chain(tracks).chain(zones).chain(points)
    }

    fn fixup_embedded_data(&mut self) {
        for footprint in &mut self.footprints {
            for (name, file) in &mut footprint.embedded_files {
                if let Some(source) = self.embedded_files.get(name) {
                    file.compressed_encoded_data = source.compressed_encoded_data.clone();
                    file.data_hash = source.data_hash.clone();
                }
            }
        }
    }

    fn read_variant(&mut self, name: String, description: String) {
        if name.is_empty() || name.to_lowercase() == DEFAULT_VARIANT_NAME.to_lowercase() {
            return;
        }
        match self.variants.iter_mut().find(|v| v.name.to_lowercase() == name.to_lowercase()) {
            Some(existing) => {
                if !description.is_empty() {
                    existing.description = description;
                }
            }
            None => self.variants.push(BoardVariant { name, description }),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LayerDescr {
    pub name: String,
    pub user_name: String,
    pub layer_type: LayerType,
    pub visible: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoardVariant {
    pub name: String,
    pub description: String,
}

const V3_LAYER_NAMES: [(&str, &str); 36] = [
    ("Adesivo.Retro", "B.Adhes"),
    ("Adesivo.Fronte", "F.Adhes"),
    ("Pasta.Retro", "B.Paste"),
    ("Pasta.Fronte", "F.Paste"),
    ("Serigrafia.Retro", "B.SilkS"),
    ("Serigrafia.Fronte", "F.SilkS"),
    ("Maschera.Retro", "B.Mask"),
    ("Maschera.Fronte", "F.Mask"),
    ("Grafica", "Dwgs.User"),
    ("Commenti", "Cmts.User"),
    ("Eco1", "Eco1.User"),
    ("Eco2", "Eco2.User"),
    ("Contorno.scheda", "Edge.Cuts"),
    ("Kleju_Dolna", "B.Adhes"),
    ("Kleju_Gorna", "F.Adhes"),
    ("Pasty_Dolna", "B.Paste"),
    ("Pasty_Gorna", "F.Paste"),
    ("Opisowa_Dolna", "B.SilkS"),
    ("Opisowa_Gorna", "F.SilkS"),
    ("Maski_Dolna", "B.Mask"),
    ("Maski_Gorna", "F.Mask"),
    ("Rysunkowa", "Dwgs.User"),
    ("Komentarzy", "Cmts.User"),
    ("ECO1", "Eco1.User"),
    ("ECO2", "Eco2.User"),
    ("Krawedziowa", "Edge.Cuts"),
    ("Dessous.Adhes", "B.Adhes"),
    ("Dessus.Adhes", "F.Adhes"),
    ("Dessous.Pate", "B.Paste"),
    ("Dessus.Pate", "F.Paste"),
    ("Dessous.SilkS", "B.SilkS"),
    ("Dessus.SilkS", "F.SilkS"),
    ("Dessous.Masque", "B.Mask"),
    ("Dessus.Masque", "F.Mask"),
    ("Dessin.User", "Dwgs.User"),
    ("Contours.Ci", "Edge.Cuts"),
];

struct ParsedLayer {
    number: i32,
    descr: LayerDescr,
}

impl Parser<'_> {
    pub fn parse_board_file(&mut self, board: Board, piece_bytes: usize) -> Result<Board> {
        self.net_index = (0..).zip(board.nets.iter()).map(|(code, name)| (name.clone(), code)).collect();
        self.board = Some(board);
        let result = self.parse_board_unchecked(piece_bytes);
        if self.too_recent {
            if let Err(error) = result {
                return Err(PcbError {
                    message: format!("this file was written by a newer KiCad (format {}): {}", self.required_version, error.message),
                    ..error
                });
            }
        }
        result
    }

    fn check_version(&self) -> Result<()> {
        if self.required_version > crate::backplane::board_file_version() {
            return Err(self.lx.error(format!("this file was written by a newer KiCad (format {})", self.required_version)));
        }
        Ok(())
    }

    fn parse_board_unchecked(&mut self, piece_bytes: usize) -> Result<Board> {
        self.parse_board_header()?;
        let mut properties = BTreeMap::new();
        let mut net_classes = BTreeSet::new();
        let mut piece_tries = if piece_bytes > 0 { PIECE_TRIES } else { 0 };
        loop {
            let before = self.lx.clone();
            if self.next()? == Tok::Right {
                break;
            }
            if self.lx.cur_tok() != Tok::Left {
                return Err(self.lx.expecting("("));
            }
            let (open, at_open) = (self.lx.cur_start(), (piece_tries > 0).then(|| self.lx.clone()));
            self.next()?;
            let key = if self.is("page") && self.required_version <= 20200119 { Keyword::new("paper") } else { self.keyword() };
            if self.lx.cur_tok() != Tok::Symbol {
                return Err(self.lx.error(format!("Unknown token '{key}'")));
            }
            if let Some(at_open) = at_open.filter(|_| is_piece_item(&key)) {
                piece_tries -= 1;
                match self.parse_pieces(&before, &at_open, open, piece_bytes) {
                    Some(resume) => {
                        self.lx = resume.lexer;
                        if !resume.retry {
                            piece_tries = 0;
                        }
                        continue;
                    }
                    None => piece_tries = 0,
                }
            }
            self.parse_board_item(&key, &mut properties, &mut net_classes)?;
        }
        self.board_mut().properties = properties;
        if !self.undefined_layers.is_empty() {
            let names: Vec<&str> = self.undefined_layers.iter().map(String::as_str).collect();
            return Err(self.lx.error(format!(
                "One or more items were found on undefined layers ({}). Open the board in the PCB Editor to resolve.",
                names.join(", ")
            )));
        }
        let mut board = self.board.take().expect("a board is being parsed");
        board.footprints.shrink_to_fit();
        board.tracks.shrink_to_fit();
        board.drawings.shrink_to_fit();
        board.zones.shrink_to_fit();
        for zone in &mut board.zones {
            let layers = zone.layers.and(board.enabled_layers);
            if layers.any() {
                zone.layers = layers;
            }
        }
        let scope: HashSet<Kiid> = board.child_items().map(|(uuid, _)| uuid).collect();
        resolve_groups(&mut board.groups, &mut board.generators, &scope);
        groups_sanity_check(&mut board.groups, &mut board.generators);
        let track_layers: HashMap<Kiid, PcbLayerId> = board.tracks.iter().map(|t| (t.uuid(), t.layer())).collect();
        for generator in &mut board.generators {
            if let Some(layer) = generator.members.iter().find_map(|member| track_layers.get(member)) {
                generator.layer = *layer;
            }
        }
        board.fixup_embedded_data();
        Ok(board)
    }

    pub(super) fn parse_board_item(&mut self, key: &str, properties: &mut BTreeMap<String, String>, net_classes: &mut BTreeSet<String>) -> Result<()> {
        match key {
            "host" => {
                self.lx.need_symbol()?;
                self.board_mut().generator = self.text();
                if self.required_version < BOARD_FILE_HOST_VERSION {
                    self.lx.need_symbol()?;
                }
                self.need_right()?;
            }
            "generator" => {
                self.lx.need_symbol()?;
                self.board_mut().generator = self.text();
                self.need_right()?;
            }
            "generator_version" => {
                self.lx.need_symbol()?;
                self.need_right()?;
                self.check_version()?;
            }
            "general" => {
                self.check_version()?;
                self.parse_general_section()?;
            }
            "paper" => {
                let page = self.parse_page_info()?;
                self.board_mut().page = page;
            }
            "title_block" => {
                let block = self.parse_title_block()?;
                self.board_mut().title_block = block;
            }
            "layers" => self.parse_layers()?,
            "setup" => self.parse_setup()?,
            "property" => {
                self.lx.need_symbol()?;
                let name = self.text();
                self.lx.need_symbol()?;
                let value = self.text();
                self.need_right()?;
                properties.entry(name).or_insert(value);
            }
            "variants" => self.parse_variants()?,
            "net" => self.parse_netinfo_item()?,
            "net_class" => self.parse_net_class(net_classes)?,
            "gr_arc" | "gr_curve" | "gr_ellipse" | "gr_ellipse_arc" | "gr_line" | "gr_poly" | "gr_circle" | "gr_rect" => {
                let shape = self.parse_pcb_shape(None)?;
                self.board_mut().drawings.push(Drawing::Shape(shape));
            }
            "gr_text" => {
                let text = self.parse_board_text()?;
                self.board_mut().drawings.push(Drawing::Text(Box::new(text)));
            }
            "dimension" => {
                let dimension = self.parse_dimension(None)?;
                self.board_mut().drawings.push(Drawing::Dimension(Box::new(dimension)));
            }
            "target" => {
                let target = self.parse_target()?;
                self.board_mut().drawings.push(Drawing::Target(target));
            }
            "gr_text_box" => {
                let textbox = self.parse_text_box(None)?;
                self.board_mut().drawings.push(Drawing::TextBox(Box::new(textbox)));
            }
            "image" => {
                let image = self.parse_reference_image()?;
                self.board_mut().drawings.push(Drawing::ReferenceImage(image));
            }
            "table" => {
                let table = self.parse_table(None)?;
                self.board_mut().drawings.push(Drawing::Table(Box::new(table)));
            }
            "barcode" => {
                let barcode = self.parse_barcode()?;
                self.board_mut().drawings.push(Drawing::Barcode(barcode));
            }
            "module" | "footprint" => {
                let footprint = self.parse_footprint_body(Vec::new())?;
                self.board_mut().footprints.push(footprint.into());
            }
            "segment" | "arc" => {
                if let Some(track) = self.parse_track(key == "arc")? {
                    self.board_mut().tracks.push(BoardTrack::Track(track));
                }
            }
            "via" => {
                let via = self.parse_via()?;
                self.board_mut().tracks.push(BoardTrack::Via(via));
            }
            "embedded_fonts" => {
                let embedded = self.parse_bool()?;
                self.board_mut().embedded_fonts = embedded;
                self.need_right()?;
            }
            "embedded_files" => {
                let mut files = std::mem::take(&mut self.board_mut().embedded_files);
                self.parse_embedded_files(&mut files)?;
                self.board_mut().embedded_files = files;
            }
            "point" => {
                let point = self.parse_point()?;
                self.board_mut().points.push(point);
            }
            "zone" => {
                let zone = self.parse_zone()?;
                if zone.total_vertices() > 0 {
                    self.board_mut().zones.push(Shared::new(zone));
                }
            }
            "group" => {
                let group = self.parse_group()?;
                self.board_mut().groups.push(group);
            }
            "generated" => {
                if let Some(generator) = self.parse_generator()? {
                    self.board_mut().generators.push(generator);
                }
            }
            _ => return Err(self.lx.error(format!("Unknown token '{key}'"))),
        }
        Ok(())
    }

    fn parse_board_header(&mut self) -> Result<()> {
        self.need_left()?;
        self.next()?;
        if self.is("version") {
            self.required_version = self.parse_int("version")?;
            self.need_right()?;
        } else {
            self.required_version = 20201115;
        }
        self.too_recent = self.required_version > crate::backplane::board_file_version();
        self.lx.set_knows_bar(self.required_version >= 20240706);
        let version = self.required_version;
        self.board_mut().file_format_version_at_load = version;
        Ok(())
    }

    fn parse_general_section(&mut self) -> Result<()> {
        while self.next_list()? {
            if self.is("thickness") {
                let thickness = self.parse_board_units("thickness")?;
                self.board_mut().design.board_thickness = thickness;
                self.need_right()?;
            } else if self.is("legacy_teardrops") {
                let legacy = self.parse_maybe_absent_bool(true)?;
                self.board_mut().legacy_teardrops = legacy;
            } else {
                loop {
                    let tok = self.next()?;
                    if tok == Tok::Right {
                        break;
                    }
                    if !Lexer::is_symbol(tok) && tok != Tok::Number {
                        return Err(self.lx.expecting("symbol or number"));
                    }
                }
            }
        }
        Ok(())
    }

    fn parse_layer(&mut self) -> Result<ParsedLayer> {
        if self.lx.cur_tok() != Tok::Left {
            return Err(self.lx.expecting("("));
        }
        let number = self.parse_int("layer index")?;
        self.lx.need_symbol_or_number()?;
        let name = self.text();
        self.lx.need_symbol()?;
        let layer_type = LayerType::parse(self.lx.text());
        let (mut visible, mut user_name) = (true, String::new());
        let tok = self.next()?;
        if self.is("hide") {
            visible = false;
            self.need_right()?;
        } else if tok == Tok::String {
            user_name = self.text();
            self.need_right()?;
        } else if tok != Tok::Right {
            return Err(self.lx.expecting("hide, user defined name, or )"));
        }
        if self.required_version < 20200922 {
            user_name = name.clone();
        }
        Ok(ParsedLayer { number, descr: LayerDescr { name, user_name, layer_type, visible } })
    }

    fn parse_layers(&mut self) -> Result<()> {
        let mut copper = Vec::new();
        let mut pending = None;
        while self.next()? != Tok::Right {
            let layer = self.parse_layer()?;
            if layer.descr.layer_type == LayerType::Undefined {
                pending = Some(layer);
                break;
            }
            copper.push(layer);
        }
        let mut enabled = Lset::EMPTY;
        let mut visible = Lset::EMPTY;
        let mut any_hidden = false;
        let count = copper.len();
        for (index, layer) in copper.iter_mut().enumerate() {
            layer.number = if index == 0 {
                F_CU.0
            } else if index == count - 1 {
                B_CU.0
            } else {
                PcbLayerId::numbered_by_name(&layer.descr.name).map_or((index as i32 + 1) * 2, |l| l.0)
            };
        }
        for layer in copper {
            let id = PcbLayerId(layer.number);
            if id.0 >= PCB_LAYER_ID_COUNT {
                return Err(self.lx.error(format!("Layer '{}' is past the {PCB_LAYER_ID_COUNT} layers of a board", layer.descr.name)));
            }
            enabled.set(id);
            if layer.descr.visible {
                visible.set(id);
            } else {
                any_hidden = true;
            }
            self.layer_indices.insert(layer.descr.name.clone(), id);
            self.layer_masks.insert(layer.descr.name.clone(), Lset::of(&[id]));
            self.board_mut().layers[id.0 as usize] = layer.descr;
        }
        let translations: HashMap<&str, &str> = V3_LAYER_NAMES.into_iter().collect();
        while let Some(mut layer) = pending.take() {
            let id = match self.layer_indices.get(&layer.descr.name) {
                Some(id) => *id,
                None => {
                    let standard = translations.get(layer.descr.name.as_str()).copied().unwrap_or("");
                    let Some(&id) = self.layer_indices.get(standard) else {
                        return Err(self.lx.error(format!("Layer '{}' is not in fixed layer hash.", layer.descr.name)));
                    };
                    self.layer_indices.insert(layer.descr.name.clone(), id);
                    self.layer_masks.insert(layer.descr.name.clone(), Lset::of(&[id]));
                    layer.descr.name = standard.to_string();
                    id
                }
            };
            enabled.set(id);
            if layer.descr.visible {
                visible.set(id);
            } else {
                any_hidden = true;
            }
            self.board_mut().layers[id.0 as usize] = layer.descr;
            if self.next()? == Tok::Left {
                pending = Some(self.parse_layer()?);
            }
        }
        if count < 2 || count % 2 != 0 {
            return Err(self.lx.error(format!("{count} is not a valid layer count")));
        }
        self.board_mut().set_enabled_layers(enabled);
        if any_hidden {
            self.board_mut().legacy.visible_layers = Some(visible);
        }
        Ok(())
    }

    fn parse_variants(&mut self) -> Result<()> {
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() == Tok::Left {
                self.next()?;
            }
            if !self.is("variant") {
                return Err(self.lx.expecting("variant"));
            }
            let (mut name, mut description) = (String::new(), String::new());
            while self.next()? != Tok::Right {
                if self.lx.cur_tok() == Tok::Left {
                    self.next()?;
                }
                let slot = if self.is("name") {
                    &mut name
                } else if self.is("description") {
                    &mut description
                } else {
                    return Err(self.lx.expecting("name or description"));
                };
                self.lx.need_symbol()?;
                *slot = self.lx.text().to_string();
                self.need_right()?;
            }
            self.board_mut().read_variant(name, description);
        }
        Ok(())
    }

    fn parse_netinfo_item(&mut self) -> Result<()> {
        let code = self.parse_int("net number")?;
        self.lx.need_symbol_or_number()?;
        let mut name = self.text();
        if self.required_version < 20210606 {
            name = super::overbar::convert_to_new_overbar_notation(&name);
        }
        self.need_right()?;
        if code > 0 {
            let new_code = self.find_or_add_net(&name);
            self.push_value_into_map(code, new_code);
        }
        Ok(())
    }

    fn parse_net_class(&mut self, seen: &mut BTreeSet<String>) -> Result<()> {
        self.lx.need_symbol_or_number()?;
        let name = self.text();
        self.lx.need_symbol()?;
        let mut class = LegacyNetClass { name: name.clone(), ..LegacyNetClass::default() };
        while self.next_list()? {
            let key = self.text();
            if key == "add_net" {
                self.lx.need_symbol_or_number()?;
                let mut net = self.text();
                if self.required_version < 20210606 {
                    net = super::overbar::convert_to_new_overbar_notation(&net);
                }
                class.nets.push(net);
            } else {
                let values = &mut class.values;
                let slot = match key.as_str() {
                    "clearance" => &mut values.clearance,
                    "trace_width" => &mut values.track_width,
                    "via_dia" => &mut values.via_diameter,
                    "via_drill" => &mut values.via_drill,
                    "uvia_dia" => &mut values.uvia_diameter,
                    "uvia_drill" => &mut values.uvia_drill,
                    "diff_pair_width" => &mut values.diff_pair_width,
                    "diff_pair_gap" => &mut values.diff_pair_gap,
                    _ => {
                        return Err(self.lx.expecting(
                            "clearance, trace_width, via_dia, via_drill, uvia_dia, uvia_drill, diff_pair_width, diff_pair_gap or add_net",
                        ))
                    }
                };
                *slot = Some(self.parse_board_units(&key)?);
            }
            self.need_right()?;
        }
        if name != "Default" && !seen.insert(name.clone()) {
            return Err(self.lx.error(format!("Duplicate NETCLASS name '{name}'")));
        }
        self.board_mut().legacy.net_classes.push(class);
        Ok(())
    }
}

fn ptr_cmp_footprints(a: &&Footprint, b: &&Footprint) -> bool {
    if a.layer != b.layer {
        return a.layer < b.layer;
    }
    a.uuid < b.uuid
}

fn cmp_drawings(a: &&Drawing, b: &&Drawing) -> bool {
    if a.kicad_type() != b.kicad_type() {
        return a.kicad_type() < b.kicad_type();
    }
    if a.layer() != b.layer() {
        return a.layer() < b.layer();
    }
    match (a, b) {
        (Drawing::Shape(sa), Drawing::Shape(sb)) => sa.base.compare(&sb.base) < 0,
        (Drawing::Text(ta), Drawing::Text(tb)) => ta.base.compare(&tb.base) < 0,
        (Drawing::TextBox(ta), Drawing::TextBox(tb)) => match ta.shape.compare(&tb.shape) {
            0 => ta.text.compare(&tb.text) < 0,
            shape_cmp => shape_cmp < 0,
        },
        (Drawing::Table(ta), Drawing::Table(tb)) => ta.compare(tb) < 0,
        (Drawing::Barcode(ba), Drawing::Barcode(bb)) => ba.compare(bb) < 0,
        _ => a.uuid() < b.uuid(),
    }
}

impl Out<'_> {
    pub fn format_board(&mut self, board: &Board, by_net_name: bool) {
        let mut footprints: Vec<&Footprint> = board.footprints.iter().map(|footprint| &**footprint).collect();
        stable_sort_by_less(&mut footprints, &ptr_cmp_footprints);
        let drawings = ordered_set_by_less(board.drawings.iter().collect(), cmp_drawings);
        let mut tracks: Vec<&BoardTrack> = board.tracks.iter().collect();
        stable_sort_by_less(&mut tracks, &|a, b| {
            if by_net_name && a.net() != b.net() {
                board.net_name(a.net()) < board.net_name(b.net())
            } else {
                cmp_tracks(a, b)
            }
        });
        let mut points: Vec<&Point> = board.points.iter().collect();
        stable_sort_by_less(&mut points, &cmp_points);
        self.group_locked = board.group_locked_items();
        self.format_board_header(board);
        for (name, value) in &board.properties {
            self.print(&format!("(property {} {})", quote(name), quote(value)));
        }
        self.format_variants(&board.variants);
        let cu_stack = board.enabled_layers.cu_stack();
        self.format_in_parallel(&footprints, 16, |out, footprint| out.format_footprint(footprint, Some(&cu_stack)));
        for drawing in drawings {
            match drawing {
                Drawing::Shape(shape) => self.format_shape(shape, None),
                Drawing::Text(text) => self.format_text(text, None, None, false),
                Drawing::Dimension(dimension) => self.format_dimension(dimension),
                Drawing::Target(target) => self.format_target(target),
                Drawing::TextBox(textbox) => self.format_text_box(textbox, None),
                Drawing::ReferenceImage(image) => self.format_reference_image(image),
                Drawing::Table(table) => self.format_table(table, None),
                Drawing::Barcode(barcode) => self.format_barcode(barcode),
            }
        }
        for point in points {
            self.format_point(point);
        }
        self.format_in_parallel(&tracks, 512, |out, track| out.format_track(track, &cu_stack));
        let mut zones: Vec<&Zone> = board.zones.iter().map(|zone| &**zone).collect();
        if by_net_name {
            zones.sort_by_key(|zone| match zone.teardrop_type {
                super::zone::TeardropType::None => (false, zone.uuid, 0),
                _ => (true, Kiid::NIL, zone.priority),
            });
        } else {
            stable_sort_by_less(&mut zones, &ptr_cmp_zones);
        }
        self.format_in_parallel(&zones, 1, |out, zone| out.format_zone(zone));
        let mut items: HashMap<Kiid, Lset> = board.child_items().collect();
        let generator_sets: Vec<(Kiid, Lset)> = board.generators.iter().map(|g| (g.uuid, g.layer_set(&items))).collect();
        items.extend(generator_sets);
        self.format_groups(&board.groups, &items);
        self.format_generators(&board.generators, &items);
        let mut files_to_write: BTreeMap<&str, &EmbeddedFile> = BTreeMap::new();
        let board_files = board.embedded_files.values().filter(|file| board.embedded_fonts || file.file_type != EmbeddedFileType::Font);
        let fonts = if board.embedded_fonts { fonts_to_embed(&board.embedded_files, board.drawings.iter().filter_map(drawing_text)) } else { EmbeddedFiles::new() };
        for file in board_files.chain(fonts.values()).chain(footprints.iter().flat_map(|fp| fp.embedded_files.values())) {
            files_to_write.entry(&file.name).or_insert(file);
        }
        self.print(&format!("(embedded_fonts {})", super::out::yes_no(board.embedded_fonts)));
        if !files_to_write.is_empty() {
            self.format_embedded_files(files_to_write.into_values(), true);
        }
        self.print(")");
    }

    pub fn format_board_header(&mut self, board: &Board) {
        let board_file_version = crate::backplane::board_file_version();
        self.print(&format!(
            "(kicad_pcb (version {board_file_version}) (generator \"pcbnew\") (generator_version {})",
            quote(crate::backplane::generator_version())
        ));
        self.format_general(board);
        self.format_board_layers(board);
        self.format_setup(&board.design, &board.plot_params);
    }

    pub fn format_clipboard_header(&mut self, board: &Board) {
        let board_file_version = crate::backplane::board_file_version();
        self.print(&format!(
            "(kicad_pcb (version {board_file_version}) (generator \"pcbnew\") (generator_version {})",
            quote(crate::backplane::generator_version())
        ));
        self.format_board_layers(board);
    }

    fn format_general(&mut self, board: &Board) {
        self.print("(general");
        self.print(&format!("(thickness {})", iu(board.design.board_thickness)));
        self.format_bool("legacy_teardrops", board.legacy_teardrops);
        self.print(")");
        self.format_page_info(&board.page);
        self.format_title_block(&board.title_block);
    }

    fn format_board_layers(&mut self, board: &Board) {
        self.print("(layers");
        let user_name = |layer: PcbLayerId| {
            let name = board.layer_name(layer);
            if name == layer.name() { String::new() } else { quote(&name) }
        };
        for layer in board.enabled_layers.cu_stack() {
            self.print(&format!("({} {} {} {})", layer.0, quote(&layer.name()), board.layer_type(layer).show(), user_name(layer)));
        }
        for layer in board.enabled_layers.tech_and_user_ui_order() {
            let layer_type = board.layer_type(layer);
            let print_type = layer.0 >= USER_1.0 && (layer.is_copper() || matches!(layer_type, LayerType::Front | LayerType::Back));
            let shown = if print_type { layer_type.show() } else { "user" };
            self.print(&format!("({} {} {shown} {})", layer.0, quote(&layer.name()), user_name(layer)));
        }
        self.print(")");
    }

    fn format_variants(&mut self, variants: &[BoardVariant]) {
        if variants.is_empty() {
            return;
        }
        self.print("(variants");
        for variant in variants {
            self.print(&format!("(variant (name {})", quote(&variant.name)));
            if !variant.description.is_empty() {
                self.print(&format!("(description {})", quote(&variant.description)));
            }
            self.print(")");
        }
        self.print(")");
    }
}
