// Port of KiCad 10.0.8 plugins/3d/oce/loadmodel.cpp (the colours that STEPCAFControl_Reader reads for processFace and
// processSolidOrShell), read from the STYLED_ITEM entities of the file because truck-stepio reads no colour.

use std::collections::{BTreeMap, HashMap, HashSet};

use truck_stepio::r#in::ruststep::ast::{EntityInstance, Name, Parameter, Record};

use super::records::{arguments, entity, number, simple_records};

pub type Rgb = [f64; 3];

pub struct Colours {
    face: HashMap<u64, Rgb>,
    shell: HashMap<u64, Rgb>,
    solid_shells: HashSet<u64>,
}

const STYLE_CHAIN: [&str; 6] = [
    "PRESENTATION_STYLE_ASSIGNMENT",
    "SURFACE_STYLE_USAGE",
    "SURFACE_SIDE_STYLE",
    "SURFACE_STYLE_FILL_AREA",
    "FILL_AREA_STYLE",
    "FILL_AREA_STYLE_COLOUR",
];

fn colour_of(records: &HashMap<u64, &Record>, parameter: &Parameter, depth: usize) -> Option<Rgb> {
    if depth > 12 {
        return None;
    }
    match parameter {
        Parameter::Ref(Name::Entity(id)) => {
            let record = records.get(id)?;
            if record.name == "COLOUR_RGB" {
                let [_, r, g, b] = arguments(record) else { return None };
                return Some([number(r)?, number(g)?, number(b)?]);
            }
            if STYLE_CHAIN.contains(&record.name.as_str()) {
                return arguments(record).iter().find_map(|argument| colour_of(records, argument, depth + 1));
            }
            None
        }
        Parameter::List(items) => items.iter().find_map(|item| colour_of(records, item, depth + 1)),
        _ => None,
    }
}

impl Colours {
    pub fn read(entities: &[EntityInstance]) -> Colours {
        let records = simple_records(entities);
        let mut solid_shells = HashSet::new();
        let mut targets: BTreeMap<u64, Rgb> = BTreeMap::new();
        let mut ids: Vec<&u64> = records.keys().collect();
        ids.sort();
        for id in ids {
            let record = records[id];
            match record.name.as_str() {
                "MANIFOLD_SOLID_BREP" => solid_shells.extend(arguments(record).get(1).and_then(entity)),
                "STYLED_ITEM" => {
                    let [_, styles, item] = arguments(record) else { continue };
                    if let (Some(item), Some(colour)) = (entity(item), colour_of(&records, styles, 0)) {
                        targets.entry(item).or_insert(colour);
                    }
                }
                _ => {}
            }
        }
        let mut face = HashMap::new();
        let mut shell = HashMap::new();
        for (item, colour) in targets {
            if solid_shells.contains(&item) {
                shell.insert(item, colour);
            } else if let Some(solid) = records.get(&item).filter(|record| record.name == "MANIFOLD_SOLID_BREP") {
                if let Some(shell_id) = arguments(solid).get(1).and_then(entity) {
                    shell.insert(shell_id, colour);
                }
            } else {
                face.insert(item, colour);
            }
        }
        Colours { face, shell, solid_shells }
    }

    pub fn of_face(&self, face: u64, shell: u64) -> Option<Rgb> {
        self.face.get(&face).or_else(|| self.shell.get(&shell)).copied()
    }

    pub fn is_solid(&self, shell: u64) -> bool {
        self.solid_shells.contains(&shell)
    }
}
