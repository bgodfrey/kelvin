use kelvin_engine::core::Engine;
use kelvin_engine::core::design::DocId;
use kelvin_engine::core::listing::symbol_path;
use kelvin_engine::sch::field::FieldId;
use kelvin_engine::sch::screen::SchItem;
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::project::project_file::NetSettings;
use kelvin_engine::libeval::numeric::NumericEvaluator;
use kelvin_engine::libeval::units::{EdaDataType, EdaUnits, PCB_IU_SCALE, from_user_unit};
use kelvin_engine::properties::units::{message_text_from_value, string_from_value};
use kelvin_engine::sch::connectivity::netclass::NetClasses;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use super::State;
use rune::{Key, KeyEvent};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LayerId(pub u8);

impl LayerId {
    pub const F_CU: LayerId = LayerId(0);
    pub const F_MASK: LayerId = LayerId(1);
    pub const B_CU: LayerId = LayerId(2);
    pub const B_MASK: LayerId = LayerId(3);
    pub const F_SILKS: LayerId = LayerId(5);
    pub const B_SILKS: LayerId = LayerId(7);
    pub const EDGE_CUTS: LayerId = LayerId(25);

    pub fn is_copper(self) -> bool {
        self.0 % 2 == 0
    }
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct LayerRow {
    pub id: LayerId,
    pub name: String,
    pub visible: bool,
    pub opacity: u8,
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub enum PropValue {
    Text(String),
    Distance { iu: i64, schematic: bool, area: bool },
    Time { iu: i64 },
    Flag(bool),
    Color { css: String, hex: String },
    Mixed,
    Unavailable,
    Layer { id: i32, name: String },
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct Property {
    pub name: String,
    pub label: Option<String>,
    pub value: PropValue,
    pub edit: super::props::Edit,
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct PropertyGroup {
    pub title: String,
    pub props: Vec<Property>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ItemAction {
    UpdateFromLibrary,
    Change,
    EditSymbol,
    EditLibrarySymbol,
    SimulationModel,
    FieldProperties,
    PageNumber,
    SyntaxHelp,
    PinAlternates,
    ZoneProperties,
    FootprintProperties,
    RuleAreaProperties,
    PadProperties,
    TableProperties,
    ImageProperties,
    TrackViaProperties,
}

impl ItemAction {
    pub fn is_properties_dialog(self) -> bool {
        matches!(
            self,
            ItemAction::ZoneProperties
                | ItemAction::FootprintProperties
                | ItemAction::RuleAreaProperties
                | ItemAction::PadProperties
                | ItemAction::TableProperties
                | ItemAction::ImageProperties
                | ItemAction::TrackViaProperties
        )
    }

    pub fn label(self) -> &'static str {
        match self {
            ItemAction::UpdateFromLibrary => "Update from library",
            ItemAction::Change => "Change symbol\u{2026}",
            ItemAction::EditSymbol => "Edit symbol\u{2026}",
            ItemAction::EditLibrarySymbol => "Edit library symbol\u{2026}",
            ItemAction::SimulationModel => "Simulation model\u{2026}",
            ItemAction::FieldProperties => "Edit fields\u{2026}",
            ItemAction::PageNumber => "Page number\u{2026}",
            ItemAction::SyntaxHelp => "Syntax help\u{2026}",
            ItemAction::PinAlternates => "Pin alternates\u{2026}",
            ItemAction::ZoneProperties => "Zone properties\u{2026}",
            ItemAction::RuleAreaProperties => "Rule area properties\u{2026}",
            ItemAction::FootprintProperties => "Footprint properties\u{2026}",
            ItemAction::PadProperties => "Pad properties\u{2026}",
            ItemAction::TableProperties => "Table properties\u{2026}",
            ItemAction::ImageProperties => "Image properties\u{2026}",
            ItemAction::TrackViaProperties => "Track & via properties\u{2026}",
        }
    }

    pub fn help(self, reference: &str) -> String {
        match self {
            ItemAction::UpdateFromLibrary => format!("Update {reference} from its library symbol, as Update Symbol from Library does."),
            ItemAction::Change => format!("Change {reference} to another library symbol, as Change Symbol does."),
            ItemAction::EditSymbol => format!("Open the copy of the library symbol that the schematic holds for {reference} in the symbol editor, as Edit Symbol does; Save writes it back into the schematic."),
            ItemAction::EditLibrarySymbol => format!("Open the library symbol of {reference} in the symbol editor, as Edit Library Symbol does."),
            ItemAction::SimulationModel => format!("Edit the simulation model of {reference}: its device, type, parameters and pin assignments, or a model of a library file."),
            ItemAction::FieldProperties => format!("Edit one field of {reference}: its text, font, size, color, justification, orientation, position and visibility, as Text Item Properties does."),
            ItemAction::PageNumber => format!("Set the page number of {reference} under the sheet that is open, as Sheet Properties does."),
            ItemAction::SyntaxHelp => format!("Show the markup of {reference}: super and subscripts, overbars, text variables and cross-references."),
            ItemAction::PinAlternates => format!("Choose the alternate function of a pin of {reference}, as the Alternate column of the pin table does."),
            ItemAction::ZoneProperties => format!("Edit the layers, outline, corners, fill and connection of {reference} in one form."),
            ItemAction::RuleAreaProperties => format!("Edit the layers, keepouts, placement and outline of {reference} in one form."),
            ItemAction::FootprintProperties => format!("Edit the position, side, attributes, clearances and zone connection of {reference} in one form."),
            ItemAction::TableProperties => format!("Edit the cell texts, layer, border and separators of {reference} in one form."),
            ItemAction::ImageProperties => format!("Set the scale of {reference} and turn its pixels grey, as the image editor does."),
            ItemAction::TrackViaProperties => format!("Edit the position, size, layers, net and teardrops of {reference} in one form."),
            ItemAction::PadProperties => format!("Edit the type, shape, hole, layers, clearances, zone connection and teardrops of {reference} in one form."),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct SelectionMember {
    pub id: Kiid,
    pub kind: String,
    pub reference: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct Selection {
    pub members: Vec<SelectionMember>,
    pub remaining: usize,
    pub kind: String,
    pub reference: String,
    pub value: String,
    pub groups: Vec<PropertyGroup>,
    pub actions: Vec<ItemAction>,
    pub stand_in: Option<StandInNote>,
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct StandInNote {
    pub package: &'static str,
    pub height_estimated: bool,
    pub in_view: bool,
    pub tried: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Severity {
    Error,
    Warning,
    Exclusion,
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct Violation {
    pub id: u32,
    pub severity: Severity,
    pub rule: String,
    pub message: String,
    pub items: Vec<String>,
    pub ids: Vec<Kiid>,
    pub place: Place,
    pub at: V2,
    pub sheets: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub enum Place {
    Sheet(String),
    Board { marker: bool },
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct NetEntry {
    pub code: i32,
    pub name: String,
    pub pads: u32,
    pub class: String,
}

impl NetEntry {
    pub fn label(&self) -> String {
        super::net_name::display_net(&self.name)
    }
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct SymbolRef {
    pub id: Kiid,
    pub sheet: usize,
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct ComponentEntry {
    pub reference: String,
    pub value: String,
    pub footprint: String,
    pub footprint_id: Option<Kiid>,
    pub symbols: Vec<SymbolRef>,
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct AgentSession {
    pub name: String,
    pub activity: String,
    pub elapsed_s: u32,
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct Proposal {
    pub title: String,
    pub author: String,
    pub summary: String,
    pub commands: Vec<String>,
    pub files: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentMode {
    #[default]
    Review,
    ApplyThenReview,
    TrustedLive,
}

impl AgentMode {
    pub fn applies_at_once(self) -> bool {
        self != AgentMode::Review
    }

    pub fn saves_unasked(self) -> bool {
        self == AgentMode::TrustedLive
    }
}

#[derive(Clone, Debug, PartialEq, Hash, Default)]
pub struct AgentStatus {
    pub session: Option<AgentSession>,
    pub proposal: Option<Proposal>,
    pub mode: AgentMode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Units {
    Mm,
    Mil,
    Inch,
}

impl Units {
    pub fn eda(self) -> EdaUnits {
        match self {
            Units::Mm => EdaUnits::Mm,
            Units::Mil => EdaUnits::Mils,
            Units::Inch => EdaUnits::Inch,
        }
    }

    pub fn to_nm(self, value: f64) -> i64 {
        from_user_unit(&PCB_IU_SCALE, self.eda(), value).round() as i64
    }

    pub fn short_name(self) -> &'static str {
        match self {
            Units::Mm => "mm",
            Units::Mil => "mil",
            Units::Inch => "in",
        }
    }
}

pub(crate) fn typed_text(ev: &KeyEvent) -> Option<&str> {
    match &ev.key {
        Key::Text(t) if !ev.mods.cmd && !ev.mods.ctrl && !ev.mods.alt => Some(t.as_str()),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Hash)]
pub struct CursorStatus {
    pub grid: i64,
    pub units: Units,
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct Document {
    pub project: String,
    pub layers: Vec<LayerRow>,
    pub stackup: usize,
    pub active_layer: LayerId,
    pub selection: Option<Selection>,
    pub violations: Vec<Violation>,
    pub nets: Vec<NetEntry>,
    pub components: Vec<ComponentEntry>,
    pub agent: AgentStatus,
    pub cursor: CursorStatus,
    pub dirty: bool,
}

impl Default for Document {
    fn default() -> Document {
        Document {
            project: String::new(),
            layers: Vec::new(),
            stackup: 0,
            active_layer: LayerId::F_CU,
            selection: None,
            violations: Vec::new(),
            nets: Vec::new(),
            components: Vec::new(),
            agent: AgentStatus::default(),
            cursor: CursorStatus { grid: 100_000, units: Units::Mm },
            dirty: false,
        }
    }
}

fn query(engine: &Engine, name: &str) -> Value {
    engine.query(name, &json!({})).expect("a query without arguments answers")
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

pub fn kept_components(old: &Board, new: &Board, mut kept: Vec<ComponentEntry>) -> Option<Vec<ComponentEntry>> {
    let same_rows = old.footprints.len() == new.footprints.len() && kept.len() >= new.footprints.len() && old.footprints.iter().zip(&new.footprints).all(|(a, b)| a.uuid == b.uuid && a.path == b.path);
    if !same_rows {
        return None;
    }
    for ((a, b), row) in old.footprints.iter().zip(&new.footprints).zip(&mut kept) {
        if a.reference() != b.reference() || a.value() != b.value() || a.fpid != b.fpid {
            row.reference = b.reference().to_owned();
            row.value = b.value().to_owned();
            row.footprint = b.fpid.format();
        }
    }
    Some(kept)
}

pub fn kept_nets(old: &Board, new: &Board, kept: Vec<NetEntry>) -> Option<Vec<NetEntry>> {
    (old.nets == new.nets && pad_nets(old).eq(pad_nets(new))).then_some(kept)
}

fn pad_nets(board: &Board) -> impl Iterator<Item = i32> + '_ {
    board.footprints.iter().flat_map(|footprint| &footprint.pads).map(|pad| pad.net)
}

pub fn layer_rows(engine: &Engine) -> (Vec<LayerRow>, LayerId) {
    layer_rows_of(&query(engine, "layers"))
}

pub fn layer_rows_of(layer_info: &Value) -> (Vec<LayerRow>, LayerId) {
    let mut layers: Vec<LayerRow> = layer_info["layers"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|l| {
            let user_name = text(&l["user_name"]);
            LayerRow {
                id: LayerId(l["id"].as_u64().unwrap_or(0) as u8),
                name: if user_name.is_empty() { text(&l["name"]) } else { user_name },
                visible: l["visible"].as_bool().unwrap_or(true),
                opacity: 100,
            }
        })
        .collect();
    layers.sort_by_key(|l| stackup_rank(l.id));
    (layers, LayerId(layer_info["active"].as_u64().unwrap_or(0) as u8))
}

impl Document {
    pub fn from_engine(engine: &Engine, hierarchy: &[String]) -> Document {
        Document::from_engine_keeping(engine, hierarchy, None, None, &mut None)
    }

    pub fn from_engine_keeping(engine: &Engine, hierarchy: &[String], kept: Option<Vec<ComponentEntry>>, kept_nets: Option<Vec<NetEntry>>, classes: &mut Option<NetClassCache>) -> Document {
        let design = engine.design();
        let directory = design.dir.to_string_lossy();
        let project = engine.project.as_ref().map(|project| project.name.clone()).unwrap_or_else(|| {
            std::path::Path::new(directory.as_ref()).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
        });
        let (layers, active_layer) = layer_rows(engine);
        let stackup = layers.iter().filter(|l| stackup_rank(l.id).0 == 0).count();
        let nets = nets(engine, classes, kept_nets);
        let components = kept.unwrap_or_else(|| components(engine, hierarchy));
        Document {
            project,
            layers,
            stackup,
            active_layer,
            nets,
            components,
            dirty: design.documents().iter().any(|doc| engine.modified().contains(doc)) || engine.settings_modified(),
            ..Document::default()
        }
    }

    pub fn layer(&self, id: LayerId) -> Option<&LayerRow> {
        self.layers.iter().find(|l| l.id == id)
    }
}

pub struct NetClassCache {
    settings: NetSettings,
    classes: NetClasses,
    names: HashMap<String, String>,
}

fn nets(engine: &Engine, cache: &mut Option<NetClassCache>, kept: Option<Vec<NetEntry>>) -> Vec<NetEntry> {
    let Some((_, board)) = engine.design().board.as_ref() else { return Vec::new() };
    let settings = engine.project.as_ref().map(|project| project.file.net_settings());
    let same_classes = match settings {
        Some(settings) if cache.as_ref().is_some_and(|cache| cache.settings == settings) => true,
        Some(settings) => {
            *cache = Some(NetClassCache { classes: NetClasses::new(&settings, BTreeMap::new()), settings, names: HashMap::new() });
            false
        }
        None => cache.take().is_none(),
    };
    if let (true, Some(kept)) = (same_classes, kept) {
        return kept;
    }
    let mut pads = vec![0u32; board.nets.len()];
    for pad in board.footprints.iter().flat_map(|footprint| &footprint.pads) {
        if let Some(count) = usize::try_from(pad.net).ok().and_then(|code| pads.get_mut(code)) {
            *count += 1;
        }
    }
    let mut cache = cache.as_mut().map(|cache| (&cache.classes, &mut cache.names));
    board
        .nets
        .iter()
        .enumerate()
        .filter(|(code, name)| *code > 0 && !name.is_empty())
        .map(|(code, name)| NetEntry {
            code: code as i32,
            name: name.clone(),
            pads: pads[code],
            class: match cache.as_mut() {
                Some((classes, names)) => names.entry(name.clone()).or_insert_with(|| classes.effective_name(name)).clone(),
                None => "Default".to_string(),
            },
        })
        .collect()
}

fn components(engine: &Engine, hierarchy: &[String]) -> Vec<ComponentEntry> {
    let design = engine.design();
    let mut components: Vec<ComponentEntry> = Vec::new();
    let mut by_path: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for footprint in design.board.iter().flat_map(|(_, board)| &board.footprints) {
        by_path.insert(footprint.path.clone(), components.len());
        components.push(ComponentEntry {
            reference: footprint.reference().to_owned(),
            value: footprint.value().to_owned(),
            footprint: footprint.fpid.format(),
            footprint_id: Some(footprint.uuid),
            symbols: Vec::new(),
        });
    }
    for sheet_path in design.schematic.iter().flat_map(|schematic| &schematic.hierarchy) {
        let sheet_name = sheet_path.path.as_string();
        let sheet = hierarchy.iter().position(|path| *path == sheet_name).unwrap_or(0);
        for item in &design.screen(DocId::Screen(sheet_path.screen)).items {
            let SchItem::Symbol(symbol) = item else { continue };
            let field = |id| symbol.fields.iter().find(|field| field.id == id).map_or("", |field| field.text.text.as_str());
            let reference = symbol.instance(&sheet_path.path).map_or(field(FieldId::Reference), |instance| instance.reference.as_str());
            if reference.starts_with('#') {
                continue;
            }
            let entry = SymbolRef { id: symbol.uuid, sheet };
            let path = symbol_path(&sheet_path.path, symbol.uuid);
            match by_path.get(&path) {
                Some(&k) => components[k].symbols.push(entry),
                None => {
                    by_path.insert(path, components.len());
                    components.push(ComponentEntry { reference: reference.to_owned(), value: field(FieldId::Value).to_owned(), footprint: String::new(), footprint_id: None, symbols: vec![entry] });
                }
            }
        }
    }
    components
}

fn stackup_rank(id: LayerId) -> (u8, u8) {
    const TOP: [LayerId; 2] = [LayerId::F_SILKS, LayerId::F_MASK];
    const BOTTOM: [LayerId; 3] = [LayerId::B_MASK, LayerId::B_SILKS, LayerId::EDGE_CUTS];
    match id {
        id if TOP.contains(&id) => (0, TOP.iter().position(|&l| l == id).unwrap_or(0) as u8),
        LayerId::F_CU => (0, 2),
        LayerId::B_CU => (0, 200),
        id if id.is_copper() => (0, 2 + id.0),
        id if BOTTOM.contains(&id) => (0, 201 + BOTTOM.iter().position(|&l| l == id).unwrap_or(0) as u8),
        id => (1, id.0),
    }
}

pub(crate) fn delay_ps(raw: &str) -> Option<i64> {
    let mut evaluator = NumericEvaluator::new(EdaUnits::Ps);
    if !evaluator.process(raw) {
        return None;
    }
    let value: f64 = evaluator.result().parse().ok()?;
    value.is_finite().then(|| value.round() as i64)
}

pub(crate) fn length_nm(raw: &str, units: Units) -> Option<i64> {
    let (eda, scale) = match units {
        Units::Mm => (EdaUnits::Mm, 1e6),
        Units::Mil => (EdaUnits::Mils, 25_400.0),
        Units::Inch => (EdaUnits::Inch, 25_400_000.0),
    };
    let mut evaluator = NumericEvaluator::new(eda);
    if !evaluator.process(raw) {
        return None;
    }
    let value: f64 = evaluator.result().parse().ok()?;
    value.is_finite().then(|| (value * scale).round() as i64)
}

pub fn length(nm: i64, units: Units) -> (String, &'static str) {
    (message_text_from_value(&PCB_IU_SCALE, units.eda(), nm as f64, false, EdaDataType::Distance), units.short_name())
}

pub fn field_length(nm: i64, units: Units) -> String {
    string_from_value(&PCB_IU_SCALE, units.eda(), nm as f64, false, EdaDataType::Distance)
}

pub fn length_text(nm: i64, units: Units) -> String {
    let (value, unit) = length(nm, units);
    format!("{value} {unit}")
}

impl State {
    pub fn switch_project(&mut self, path: Option<PathBuf>) {
        if self.tour.is_some() {
            return;
        }
        self.kill_plugin_processes();
        let mut fresh = State::blank();
        super::workspace::hand_app_to(self, &mut fresh);
        super::agentbar::chat::hand_over(self, &mut fresh);
        *self = fresh;
        let Some(path) = path else { return };
        match self.waker.clone() {
            Some(waker) => self.open_project(path, waker),
            None => self.pending = Some(path),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum BoardChange {
    None,
    Items(Vec<Kiid>),
    Whole,
}

impl BoardChange {
    pub(super) fn and(self, other: BoardChange) -> BoardChange {
        match (self, other) {
            (BoardChange::None, other) | (other, BoardChange::None) => other,
            (BoardChange::Items(mut ids), BoardChange::Items(more)) => {
                ids.extend(more);
                BoardChange::Items(ids)
            }
            _ => BoardChange::Whole,
        }
    }
}

pub fn area_unit(units: EdaUnits) -> &'static str {
    match units {
        EdaUnits::Inch => "in²",
        EdaUnits::Mils => "mil²",
        _ => "mm²",
    }
}

pub fn angle_text(degrees: f64) -> String {
    message_text_from_value(&PCB_IU_SCALE, EdaUnits::Degrees, degrees, true, EdaDataType::Unitless)
}

pub fn field_angle(degrees: f64) -> String {
    string_from_value(&PCB_IU_SCALE, EdaUnits::Degrees, degrees, false, EdaDataType::Unitless)
}

#[cfg(test)]
mod tests {
    use super::{Units, angle_text, field_angle, field_length, length_text};

    #[test]
    fn field_and_message_lengths_use_kicad_digits() {
        assert_eq!(field_length(1_000_000, Units::Mm), "1");
        assert_eq!(length_text(1_000_000, Units::Mm), "1.0000 mm");
        assert_eq!(field_length(254_000, Units::Mil), "10");
        assert_eq!(length_text(254_000, Units::Mil), "10.00 mil");
        assert_eq!(field_length(0, Units::Mm), "0");
        assert_eq!(length_text(25_400_000, Units::Inch), "1.0000 in");
    }

    #[test]
    fn angle_text_uses_three_digits_and_the_degree_sign() {
        assert_eq!(angle_text(90.0), "90.000\u{b0}");
        assert_eq!(angle_text(45.5), "45.500\u{b0}");
        assert_eq!(angle_text(-12.25), "-12.250\u{b0}");
        assert_eq!(field_angle(90.0), "90");
        assert_eq!(field_angle(45.5), "45.5");
    }
}
