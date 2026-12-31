use std::collections::HashMap;

use crate::geom::V2;
use crate::import::common::wx_log::WxLog;
use crate::pcb::board::Board;
use crate::pcb::layer::*;

use super::files::Package;
use super::records::{blocks, features, Block, Eda, Features, Form};
use super::symbols::{surface, Symbols};

const NEAR: i32 = 10_000;
const CELL: i32 = 20_000;
const USER_LAYERS: usize = 45;
const MOST_COPPER: usize = 32;

pub type Spot = (usize, usize);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Role {
    Copper(PcbLayerId),
    Graphic(PcbLayerId),
    Drill { first: PcbLayerId, last: PcbLayerId, plated: bool },
}

pub struct Row {
    pub role: Role,
    pub features: Features,
    pub nets: Vec<i32>,
    pub used: Vec<bool>,
}

pub struct Layers<'a> {
    pub symbols: Symbols<'a>,
    pub rows: Vec<Row>,
    by_name: HashMap<String, usize>,
    near: HashMap<(i32, i32), Vec<(Spot, V2)>>,
}

fn copper_layer(index: usize, count: usize) -> PcbLayerId {
    match index {
        0 => F_CU,
        index if index + 1 == count => B_CU,
        index => PcbLayerId(IN1_CU.0 + 2 * (index as i32 - 1)),
    }
}

fn is_copper(block: &Block) -> bool {
    matches!(block.get("TYPE").to_uppercase().as_str(), "SIGNAL" | "POWER_GROUND" | "MIXED") && !block.get("CONTEXT").eq_ignore_ascii_case("MISC")
}

fn is_back(name: &str) -> Option<bool> {
    let words: Vec<&str> = name.split(|letter: char| !letter.is_ascii_alphanumeric()).collect();
    let says = |all: &[&str], parts: &[&str]| words.iter().any(|word| all.contains(word)) || parts.iter().any(|part| name.contains(part));
    if says(&["b", "bot", "bs"], &["bottom", "back"]) {
        Some(true)
    } else if says(&["f", "t", "ts"], &["top", "front"]) {
        Some(false)
    } else {
        None
    }
}

fn kicad_layer(name: &str) -> Option<PcbLayerId> {
    let named = |layer: &PcbLayerId| layer.name().eq_ignore_ascii_case(name) || layer.standard_name().eq_ignore_ascii_case(name);
    (0..USER_1.0 + 2 * USER_LAYERS as i32).map(PcbLayerId).filter(|layer| !layer.is_copper() && *layer != RESCUE).find(named)
}

fn document_layer(name: &str, back: bool) -> Option<PcbLayerId> {
    let side = |front: PcbLayerId, other: PcbLayerId| Some(if back { other } else { front });
    let has = |parts: &[&str]| parts.iter().any(|part| name.contains(part));
    if has(&["courtyard", "crtyd", "place_bound"]) {
        side(F_CRTYD, B_CRTYD)
    } else if has(&["adhes", "glue"]) {
        side(F_ADHES, B_ADHES)
    } else if has(&["assembly", "assy"]) || name.split(|letter: char| !letter.is_ascii_alphanumeric()).any(|word| word == "fab") {
        side(F_FAB, B_FAB)
    } else {
        None
    }
}

impl<'a> Layers<'a> {
    pub fn read(package: &'a Package, step: &str, matrix: &[Block], origin: V2, eda: &Eda, nets: &[i32], board: &mut Board, log: &mut WxLog) -> Layers<'a> {
        let mut wanted: Vec<&Block> = matrix.iter().filter(|block| block.kind == "LAYER" && !block.get("NAME").is_empty()).collect();
        wanted.sort_by_key(|block| block.get("ROW").parse::<usize>().unwrap_or(usize::MAX));
        let copper: Vec<usize> = (0..wanted.len()).filter(|&at| is_copper(wanted[at])).collect();
        if copper.len() > MOST_COPPER {
            log.warning(&format!("The package has {} copper layers. A board holds {MOST_COPPER}, so the others are left out.", copper.len()));
        }
        let count = copper.len().min(MOST_COPPER).next_multiple_of(2).max(2);
        board.set_copper_layer_count(count as i32);
        let places: HashMap<String, PcbLayerId> = copper
            .iter()
            .take(MOST_COPPER)
            .enumerate()
            .map(|(at, &row)| (wanted[row].get("NAME").to_lowercase(), if copper.len() % 2 == 1 && at > 0 && at + 1 == copper.len() { B_CU } else { copper_layer(at, count) }))
            .collect();
        let mut layers = Layers { symbols: Symbols::new(package), rows: Vec::new(), by_name: HashMap::new(), near: HashMap::new() };
        let mut names: Vec<(PcbLayerId, String)> = places.iter().map(|(name, &layer)| (layer, name.clone())).collect();
        let mut enabled = board.enabled_layers;
        let mut free = USER_1.0;
        for (at, block) in wanted.iter().enumerate() {
            let name = block.get("NAME").to_lowercase();
            let below = copper.last().is_some_and(|&last| at > last);
            let role = match block.get("TYPE").to_uppercase().as_str() {
                _ if places.contains_key(&name) => Role::Copper(places[&name]),
                "SILK_SCREEN" => Role::Graphic(if below { B_SILKS } else { F_SILKS }),
                "SOLDER_MASK" => Role::Graphic(if below { B_MASK } else { F_MASK }),
                "SOLDER_PASTE" => Role::Graphic(if below { B_PASTE } else { F_PASTE }),
                "DRILL" => {
                    if block.get("ADD_TYPE").eq_ignore_ascii_case("BACKDRILL") {
                        log.warning(&format!("The back drills of layer {name} are not imported."));
                        continue;
                    }
                    let place = |key: &str, otherwise| places.get(&block.get(key).to_lowercase()).copied().unwrap_or(otherwise);
                    let plated = !["non-plated", "non_plated", "nonplated", "npth", "unplated"].iter().any(|word| name.contains(word));
                    Role::Drill { first: place("START_NAME", F_CU), last: place("END_NAME", B_CU), plated }
                }
                "DOCUMENT" | "ROUT" => {
                    let layer = kicad_layer(&name).or_else(|| document_layer(&name, is_back(&name).unwrap_or(below)));
                    Role::Graphic(layer.unwrap_or(UNDEFINED_LAYER))
                }
                _ => continue,
            };
            let Some(text) = package.text(&format!("steps/{step}/layers/{name}/features")) else { continue };
            let features = features(&text, origin);
            if features.items.is_empty() {
                continue;
            }
            let role = if role == Role::Graphic(UNDEFINED_LAYER) {
                if free >= USER_1.0 + 2 * USER_LAYERS as i32 {
                    Role::Graphic(DWGS_USER)
                } else {
                    let layer = PcbLayerId(free);
                    free += 2;
                    names.push((layer, name.clone()));
                    Role::Graphic(layer)
                }
            } else {
                role
            };
            if block.get("POLARITY").eq_ignore_ascii_case("NEGATIVE") {
                log.warning(&format!("Layer {name} is a negative layer. Its shapes are imported as drawn, so check it before use."));
            }
            if let Role::Graphic(layer) = role {
                enabled.set(layer);
            }
            let items = features.items.len();
            layers.by_name.insert(name, layers.rows.len());
            layers.rows.push(Row { role, features, nets: vec![0; items], used: vec![false; items] });
        }
        for layer in [F_CU, B_CU, F_SILKS, B_SILKS, F_MASK, B_MASK, F_PASTE, B_PASTE, F_FAB, B_FAB, EDGE_CUTS] {
            enabled.set(layer);
        }
        board.set_enabled_layers(enabled);
        for (layer, name) in names {
            if name.eq_ignore_ascii_case(&layer.name()) {
                continue;
            }
            if let Some(descr) = board.layers.iter_mut().find(|descr| descr.name == layer.name()) {
                descr.user_name = name;
            }
        }
        for (&spot, &net) in &eda.feature_nets {
            if let Some((row, item)) = layers.spot(eda, spot) {
                layers.rows[row].nets[item] = nets[net];
            }
        }
        layers.index();
        layers
    }

    pub fn spot(&self, eda: &Eda, (layer, item): Spot) -> Option<Spot> {
        let row = *self.by_name.get(eda.layers.get(layer)?)?;
        (item < self.rows[row].used.len()).then_some((row, item))
    }

    pub fn form(&self, (row, item): Spot) -> &Form {
        &self.rows[row].features.items[item].form
    }

    pub fn centre(&self, spot: Spot) -> Option<V2> {
        match self.form(spot) {
            Form::Pad { at, .. } => Some(*at),
            Form::Line { start, end, .. } => Some(V2::new(start.x + (end.x - start.x) / 2, start.y + (end.y - start.y) / 2)),
            Form::Surface(contours) => Some(surface(contours)).filter(|set| set.outline_count() > 0).map(|set| set.bbox(0).center()),
            Form::Arc { .. } | Form::Text { .. } | Form::Unread => None,
        }
    }

    fn index(&mut self) {
        for row in 0..self.rows.len() {
            for item in 0..self.rows[row].used.len() {
                if self.rows[row].features.items[item].negative {
                    continue;
                }
                if let Some(at) = self.centre((row, item)) {
                    self.near.entry((at.x.div_euclid(CELL), at.y.div_euclid(CELL))).or_default().push(((row, item), at));
                }
            }
        }
    }

    pub fn near(&self, at: V2) -> Vec<Spot> {
        let (x, y) = (at.x.div_euclid(CELL), at.y.div_euclid(CELL));
        let mut found: Vec<(i64, Spot)> = Vec::new();
        for cell in (x - 1..=x + 1).flat_map(|x| (y - 1..=y + 1).map(move |y| (x, y))) {
            for &(spot, centre) in self.near.get(&cell).into_iter().flatten() {
                let apart = centre - at;
                let square = i64::from(apart.x).pow(2) + i64::from(apart.y).pow(2);
                if square <= i64::from(NEAR).pow(2) && !self.rows[spot.0].used[spot.1] {
                    found.push((square, spot));
                }
            }
        }
        found.sort_unstable();
        found.into_iter().map(|(_, spot)| spot).collect()
    }

    pub fn take(&mut self, spots: &[Spot]) {
        for &(row, item) in spots {
            self.rows[row].used[item] = true;
        }
    }
}

pub fn read_matrix(package: &Package) -> Option<Vec<Block>> {
    Some(blocks(&package.text("matrix/matrix")?))
}
